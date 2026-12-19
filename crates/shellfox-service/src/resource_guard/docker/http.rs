//! Minimal HTTP/1.1 over the engine's local socket or pipe: one request per connection.

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use super::Endpoint;

/// Cap on the raw response, head and chunk framing included.
pub(super) const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Response {
    pub(super) status: u16,
    pub(super) body: Vec<u8>,
}

impl Response {
    pub(super) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Method {
    Get,
    Post,
}

impl Method {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

pub(super) async fn exchange(endpoint: &Endpoint, method: Method, path: &str) -> Result<Response> {
    let mut stream = connect(endpoint).await?;
    stream.write_all(request(method, path).as_bytes()).await?;
    stream.flush().await?;
    read_response(&mut stream).await
}

fn request(method: Method, path: &str) -> String {
    let length = if method == Method::Post {
        "Content-Length: 0\r\n"
    } else {
        ""
    };
    format!(
        "{} {path} HTTP/1.1\r\nHost: docker\r\nUser-Agent: shellfox\r\nAccept: application/json\r\nConnection: close\r\n{length}\r\n",
        method.as_str()
    )
}

async fn read_response(stream: &mut (impl AsyncRead + Unpin)) -> Result<Response> {
    let mut buffer = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let read = match stream.read(&mut chunk).await {
            // A closed pipe reports ERROR_BROKEN_PIPE instead of end of stream.
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => 0,
            other => other?,
        };
        if read == 0 {
            return parse_response(&buffer, true)?.context("truncated Docker API response");
        }
        if buffer.len() + read > MAX_RESPONSE {
            bail!("Docker API response exceeds {MAX_RESPONSE} bytes");
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(response) = parse_response(&buffer, false)? {
            return Ok(response);
        }
    }
}

/// Parses a complete response, or returns `None` while more bytes are needed.
/// At end of stream (`eof`) an incomplete response is an error.
pub(super) fn parse_response(buffer: &[u8], eof: bool) -> Result<Option<Response>> {
    let head_window = &buffer[..buffer.len().min(MAX_HEAD)];
    let Some(head_end) = find(head_window, b"\r\n\r\n") else {
        if eof {
            bail!("truncated Docker API response head");
        }
        if buffer.len() >= MAX_HEAD {
            bail!("Docker API response head exceeds {MAX_HEAD} bytes");
        }
        return Ok(None);
    };
    let head = std::str::from_utf8(&buffer[..head_end]).context("non-UTF-8 response head")?;
    let mut lines = head.split("\r\n");
    let status = parse_status(lines.next().unwrap_or_default())?;
    let mut length = None;
    let mut chunked = false;
    for line in lines {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| anyhow!("malformed response header"))?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.parse::<usize>().context("invalid Content-Length")?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value
                .split(',')
                .any(|coding| coding.trim().eq_ignore_ascii_case("chunked"));
        }
    }
    let rest = &buffer[head_end + 4..];
    let body = if status == 204 || status == 304 {
        Some(Vec::new())
    } else if chunked {
        // Go servers end every chunked body with an empty trailer; skip decoding until it arrives.
        if !eof && !rest.ends_with(b"0\r\n\r\n") {
            return Ok(None);
        }
        decode_chunked(rest)?
    } else if let Some(length) = length {
        if length > MAX_RESPONSE {
            bail!("Docker API response exceeds {MAX_RESPONSE} bytes");
        }
        (rest.len() >= length).then(|| rest[..length].to_vec())
    } else {
        eof.then(|| rest.to_vec())
    };
    match body {
        Some(body) => Ok(Some(Response { status, body })),
        None if eof => bail!("truncated Docker API response body"),
        None => Ok(None),
    }
}

fn parse_status(line: &str) -> Result<u16> {
    let mut parts = line.split_whitespace();
    let version = parts.next().unwrap_or_default();
    let code = parts.next().and_then(|code| code.parse().ok());
    match code {
        Some(code) if version.starts_with("HTTP/1.") => Ok(code),
        _ => bail!("malformed response status line"),
    }
}

/// Decodes a chunked body, or returns `None` when it is incomplete. Trailers are ignored.
fn decode_chunked(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut body = Vec::new();
    let mut position = 0;
    loop {
        let Some(line_end) = find(&data[position..], b"\r\n") else {
            return Ok(None);
        };
        let line = std::str::from_utf8(&data[position..position + line_end])
            .context("invalid chunk size")?;
        let size_text = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16).context("invalid chunk size")?;
        position += line_end + 2;
        if size == 0 {
            return Ok(Some(body));
        }
        if size > MAX_RESPONSE - body.len() {
            bail!("Docker API response exceeds {MAX_RESPONSE} bytes");
        }
        let end = position + size;
        if data.len() < end + 2 {
            return Ok(None);
        }
        if &data[end..end + 2] != b"\r\n" {
            bail!("malformed chunk");
        }
        body.extend_from_slice(&data[position..end]);
        position = end + 2;
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(unix)]
async fn connect(endpoint: &Endpoint) -> Result<tokio::net::UnixStream> {
    let Endpoint::Unix(path) = endpoint;
    Ok(tokio::net::UnixStream::connect(path).await?)
}

#[cfg(windows)]
async fn connect(endpoint: &Endpoint) -> Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    let Endpoint::Pipe(name) = endpoint;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(name) {
            Ok(pipe) => return Ok(pipe),
            // Every instance is serving another client; the caller's deadline bounds the wait.
            Err(error)
                if error.raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32) =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}
