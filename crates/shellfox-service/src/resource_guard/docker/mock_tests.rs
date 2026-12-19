//! Drives the client against a canned engine on a real local socket or named pipe.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{Docker, Endpoint};

const ID: &str = "8dfafdbc3a40aaaa";

/// Serves one canned reply per connection, in order, and returns the request lines it saw.
struct MockEngine {
    endpoint: Endpoint,
    server: JoinHandle<Vec<String>>,
}

impl MockEngine {
    fn start(replies: Vec<String>) -> MockEngine {
        let (ready, endpoint) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                // Bounds a hung client so a failing test can't block forever.
                tokio::time::timeout(Duration::from_secs(30), serve(replies, ready))
                    .await
                    .expect("mock engine timed out")
            })
        });
        MockEngine {
            endpoint: endpoint.recv().expect("mock engine started"),
            server,
        }
    }

    fn docker(&self) -> Docker {
        Docker::at(self.endpoint.clone()).unwrap()
    }

    fn requests(self) -> Vec<String> {
        self.server.join().expect("mock engine thread")
    }
}

#[cfg(unix)]
async fn serve(replies: Vec<String>, ready: mpsc::Sender<Endpoint>) -> Vec<String> {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("dm")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let path = directory.path().join("d.sock");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    ready.send(Endpoint::Unix(path)).unwrap();
    let mut requests = Vec::new();
    for reply in replies {
        let (mut stream, _) = listener.accept().await.unwrap();
        // The reply stays readable after the server closes its end.
        requests.push(answer(&mut stream, &reply).await);
    }
    requests
}

#[cfg(windows)]
async fn serve(replies: Vec<String>, ready: mpsc::Sender<Endpoint>) -> Vec<String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let name = format!(r"\\.\pipe\shellfox-docker-test-{}", uuid::Uuid::new_v4());
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&name)
        .unwrap();
    ready.send(Endpoint::Pipe(name.clone())).unwrap();
    let mut requests = Vec::new();
    for reply in replies {
        server.connect().await.unwrap();
        // The next instance exists before this reply goes out, so the client's next request
        // never finds the pipe missing.
        let mut current =
            std::mem::replace(&mut server, ServerOptions::new().create(&name).unwrap());
        requests.push(answer(&mut current, &reply).await);
        wait_until_read(&current);
    }
    requests
}

/// Closing the server end may discard unread bytes, so wait until the client has read the
/// whole reply. Waiting for the client to hang up instead would deadlock: its runtime keeps
/// a read in flight, which holds the pipe open until that runtime runs again.
#[cfg(windows)]
fn wait_until_read(pipe: &tokio::net::windows::named_pipe::NamedPipeServer) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle belongs to `pipe`, which outlives the call.
    let flushed =
        unsafe { windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(pipe.as_raw_handle()) };
    assert_ne!(flushed, 0, "FlushFileBuffers failed");
}

/// Reads one request head and sends the reply.
async fn answer(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), reply: &str) -> String {
    let mut request = Vec::new();
    let mut byte = [0; 1];
    while !request.ends_with(b"\r\n\r\n") {
        assert_eq!(
            stream.read(&mut byte).await.unwrap(),
            1,
            "request ended early"
        );
        request.push(byte[0]);
    }
    let request = String::from_utf8(request).unwrap();
    assert!(
        request.contains("\r\nHost: docker\r\n") && request.contains("\r\nConnection: close\r\n")
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    request.lines().next().unwrap_or_default().to_owned()
}

fn reply(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn chunked(body: &str) -> String {
    let (first, second) = body.split_at(body.len() / 2);
    format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
        first.len(),
        second.len()
    )
}

#[test]
fn sends_expected_requests_and_kills_a_container_that_survives_stop() {
    let engine = MockEngine::start(vec![
        reply("200 OK", "OK"),
        reply(
            "200 OK",
            r#"{"MemTotal":4096,"OperatingSystem":"Ubuntu 24.04","KernelVersion":"6.8.0"}"#,
        ),
        chunked(&format!(
            r#"[{{"Id":"{ID}","Names":["/agent"],"Image":"node:22","Command":"npm test","Created":5}}]"#
        )),
        chunked(r#"{"memory_stats":{"usage":900,"stats":{"inactive_file":100}},"blkio_stats":{}}"#),
        reply("204 No Content", ""),
        reply("200 OK", r#"{"State":{"Running":true}}"#),
        reply("204 No Content", ""),
    ]);
    let docker = engine.docker();
    assert!(super::ping(&docker.runtime, &docker.endpoint));
    assert_eq!(docker.engine().unwrap().mem_total, 4096);
    let containers = docker.containers().unwrap();
    assert_eq!(
        (containers[0].id.as_str(), containers[0].name.as_str()),
        (ID, "agent")
    );
    assert_eq!(docker.stats(ID).unwrap().memory_bytes, 800);
    docker.stop(ID, 3).unwrap();
    assert_eq!(
        engine.requests(),
        [
            "GET /_ping HTTP/1.1".to_owned(),
            "GET /info HTTP/1.1".to_owned(),
            "GET /containers/json HTTP/1.1".to_owned(),
            format!("GET /containers/{ID}/stats?stream=false&one-shot=true HTTP/1.1"),
            format!("POST /containers/{ID}/stop?t=3 HTTP/1.1"),
            format!("GET /containers/{ID}/json HTTP/1.1"),
            format!("POST /containers/{ID}/kill HTTP/1.1"),
        ]
    );
}

#[test]
fn stop_skips_kill_when_container_is_gone_or_stopped() {
    let engine = MockEngine::start(vec![
        reply("304 Not Modified", ""),
        reply(
            "500 Internal Server Error",
            r#"{"message":"secret detail"}"#,
        ),
        reply("200 OK", r#"{"State":{"Running":false}}"#),
        reply(
            "500 Internal Server Error",
            r#"{"message":"secret detail"}"#,
        ),
    ]);
    let docker = engine.docker();
    docker.stop(ID, 0).unwrap();
    docker.stop(ID, 0).unwrap();
    let error = docker.engine().unwrap_err().to_string();
    assert_eq!(error, "Docker API GET /info returned HTTP 500");
    assert!(docker.stats("../info").is_err());
    assert_eq!(
        engine.requests(),
        [
            format!("POST /containers/{ID}/stop?t=0 HTTP/1.1"),
            format!("POST /containers/{ID}/stop?t=0 HTTP/1.1"),
            format!("GET /containers/{ID}/json HTTP/1.1"),
            "GET /info HTTP/1.1".to_owned(),
        ]
    );
}
