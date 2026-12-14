//! Neutralises markup that reaches the network without script and outside
//! CSP's reach: resource hints such as `<link rel=preconnect>`, hyperlink
//! pings, attribution requests and `<meta http-equiv>` overrides. Windows
//! previews also have no DNS; WKWebView has no such switch.
//!
//! The scan is context free. Every `<link`, `<meta`, `<a`, `<area`, `<img`
//! and `<script` start tag is checked wherever it appears, even inside
//! comments, script text or another tag, so the browser's parser cannot find
//! a tag this scan skipped. Attributes are read with the HTML tokenizer's
//! rules, and anything not plainly allowed is neutralised.
use std::borrow::Cow;

/// A `<link>` keeps working only when every rel token is listed here.
const INERT_LINK_RELS: [&[u8]; 5] = [
    b"stylesheet",
    b"alternate",
    b"icon",
    b"shortcut",
    b"apple-touch-icon",
];
const NETWORK_ATTRIBUTES: [&[u8]; 2] = [b"ping", b"attributionsrc"];
/// Nested candidate tags make the scan quadratic; real pages stay far below.
const WORK_PER_BYTE: usize = 8;

#[derive(Clone, Copy)]
enum Tag {
    Link,
    Meta,
    /// Elements whose `ping` or `attributionsrc` may send a request.
    Requester,
}

struct Attribute<'a> {
    name: &'a [u8],
    start: usize,
    value: &'a [u8],
}

pub(super) fn neutralise(document: &[u8]) -> anyhow::Result<Cow<'_, [u8]>> {
    let mut edits: Vec<(usize, usize, &'static [u8])> = Vec::new();
    let mut budget = document.len().saturating_mul(WORK_PER_BYTE).max(1 << 16);
    let mut cursor = 0;
    while let Some(offset) = document[cursor..].iter().position(|&byte| byte == b'<') {
        let open = cursor + offset;
        cursor = open + 1;
        let Some((tag, after_name)) = tag_name(document, cursor) else {
            continue;
        };
        let (attributes, end) = attributes(document, after_name);
        budget = budget
            .checked_sub(end - open)
            .ok_or_else(|| anyhow::anyhow!("This HTML document is too complex to preview."))?;
        let first = |name: &[u8]| {
            attributes
                .iter()
                .find(|attribute| attribute.name.eq_ignore_ascii_case(name))
                .map(|attribute| attribute.value)
        };
        match tag {
            Tag::Link if !inert_link(first(b"rel")) => edits.push((cursor, after_name, b"x-link")),
            Tag::Meta
                if first(b"http-equiv")
                    .is_some_and(|value| !value.eq_ignore_ascii_case(b"content-type")) =>
            {
                edits.push((cursor, after_name, b"x-meta"))
            }
            Tag::Requester => edits.extend(
                attributes
                    .iter()
                    .filter(|attribute| {
                        NETWORK_ATTRIBUTES
                            .iter()
                            .any(|name| attribute.name.eq_ignore_ascii_case(name))
                    })
                    .map(|attribute| {
                        (
                            attribute.start,
                            attribute.start + attribute.name.len(),
                            &b"data-inert"[..],
                        )
                    }),
            ),
            _ => {}
        }
    }
    if edits.is_empty() {
        return Ok(Cow::Borrowed(document));
    }
    // A tag nested in another tag's attribute value can repeat an edit.
    edits.sort_by_key(|edit| edit.0);
    let mut out = Vec::with_capacity(document.len() + edits.len() * 8);
    let mut copied = 0;
    for (start, end, replacement) in edits {
        if start < copied {
            continue;
        }
        out.extend_from_slice(&document[copied..start]);
        out.extend_from_slice(replacement);
        copied = end;
    }
    out.extend_from_slice(&document[copied..]);
    Ok(Cow::Owned(out))
}

fn inert_link(rel: Option<&[u8]>) -> bool {
    let mut tokens = rel
        .unwrap_or_default()
        .split(|&byte| whitespace(byte))
        .filter(|token| !token.is_empty())
        .peekable();
    tokens.peek().is_some()
        && tokens.all(|token| {
            INERT_LINK_RELS
                .iter()
                .any(|rel| token.eq_ignore_ascii_case(rel))
        })
}

fn tag_name(document: &[u8], start: usize) -> Option<(Tag, usize)> {
    [
        (&b"link"[..], Tag::Link),
        (b"meta", Tag::Meta),
        (b"area", Tag::Requester),
        (b"a", Tag::Requester),
        (b"img", Tag::Requester),
        (b"script", Tag::Requester),
    ]
    .into_iter()
    .find_map(|(text, tag)| {
        let end = start + text.len();
        let named = document
            .get(start..end)
            .is_some_and(|found| found.eq_ignore_ascii_case(text));
        // The name ends at whitespace, '/' or '>'; anything else continues it.
        let ended = document
            .get(end)
            .is_some_and(|&byte| whitespace(byte) || matches!(byte, b'/' | b'>'));
        (named && ended).then_some((tag, end))
    })
}

fn whitespace(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

/// Every attribute of the start tag at `at`, in order, and where the tag ends.
/// Follows the tokenizer's attribute states; character references in values
/// are left encoded, so an encoded value never matches an allowed one.
fn attributes(document: &[u8], mut at: usize) -> (Vec<Attribute<'_>>, usize) {
    let byte = |at: usize| document.get(at).copied();
    let mut found = Vec::new();
    loop {
        // Before attribute name; a lone '/' is skipped.
        while byte(at).is_some_and(|b| whitespace(b) || b == b'/') {
            at += 1;
        }
        match byte(at) {
            None => return (found, at),
            Some(b'>') => return (found, at + 1),
            _ => {}
        }
        // A leading '=' belongs to the name.
        let start = at;
        at += 1;
        while byte(at).is_some_and(|b| !whitespace(b) && !matches!(b, b'/' | b'>' | b'=')) {
            at += 1;
        }
        let name = &document[start..at];
        while byte(at).is_some_and(whitespace) {
            at += 1;
        }
        let mut value: &[u8] = &[];
        if byte(at) == Some(b'=') {
            at += 1;
            while byte(at).is_some_and(whitespace) {
                at += 1;
            }
            match byte(at) {
                Some(quote @ (b'"' | b'\'')) => {
                    let begin = at + 1;
                    let end = document[begin..]
                        .iter()
                        .position(|&b| b == quote)
                        .map_or(document.len(), |offset| begin + offset);
                    value = &document[begin..end];
                    at = (end + 1).min(document.len());
                }
                _ => {
                    let begin = at;
                    while byte(at).is_some_and(|b| !whitespace(b) && b != b'>') {
                        at += 1;
                    }
                    value = &document[begin..at];
                }
            }
        }
        found.push(Attribute { name, start, value });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(html: &str) -> String {
        String::from_utf8(neutralise(html.as_bytes()).unwrap().into_owned()).unwrap()
    }

    #[test]
    fn neutralises_resource_hints_and_keeps_stylesheets() {
        for rel in [
            "dns-prefetch",
            "preconnect",
            "prefetch",
            "prerender",
            "preload",
            "modulepreload",
            "PreConnect stylesheet",
            "pre&#99;onnect",
            "",
        ] {
            let html = format!("<link rel=\"{rel}\" href=\"https://leak.example/\">");
            assert!(run(&html).starts_with("<x-link "), "{rel}");
        }
        assert_eq!(run("<LINK href=//x>"), "<x-link href=//x>");
        for kept in [
            "<link rel=stylesheet href=site.css>",
            "<link rel='alternate stylesheet' href=a.css>",
            "<link\nREL=\"icon\" href=i.png/>",
        ] {
            assert!(
                matches!(neutralise(kept.as_bytes()).unwrap(), Cow::Borrowed(_)),
                "{kept}"
            );
        }
        // The first rel wins, as in the browser.
        assert!(run("<link rel=stylesheet rel=preconnect>").starts_with("<link "));
        assert!(run("<link rel=preconnect rel=stylesheet>").starts_with("<x-link "));
        // A '>' inside a quoted value does not end the tag.
        assert!(run("<link title='a>b' rel=preconnect>").starts_with("<x-link "));
    }

    #[test]
    fn neutralises_meta_overrides_and_request_attributes() {
        assert_eq!(
            run(
                "<meta http-equiv=x-dns-prefetch-control content=on><meta http-equiv=\"Refresh\" content=0>"
            ),
            "<x-meta http-equiv=x-dns-prefetch-control content=on><x-meta http-equiv=\"Refresh\" content=0>"
        );
        let kept = "<meta charset=utf-8><meta http-equiv=Content-Type content=text/html><meta name=viewport>";
        assert_eq!(run(kept), kept);
        assert_eq!(
            run(
                "<a href=#x PING=https://p.example/ ping=y>a</a><img src=i.png attributionsrc=//t><area ping='z'>"
            ),
            "<a href=#x data-inert=https://p.example/ data-inert=y>a</a><img src=i.png data-inert=//t><area data-inert='z'>"
        );
        assert_eq!(
            run("<abbr ping=x><scripts ping=x>"),
            "<abbr ping=x><scripts ping=x>"
        );
    }

    #[test]
    fn finds_tags_the_browser_may_see_in_any_context() {
        // The comment ends at the first "-->", so the browser sees this link.
        let html = "<!-- <a title=\"--> <link rel=preconnect href=//x> \"> -->";
        let out = run(html);
        assert!(out.contains("<x-link rel=preconnect"), "{out}");
        assert!(run("<script>'<link rel=preload href=//x>'</script>").contains("<x-link"));
        assert_eq!(run("<a <a ping=x>"), "<a <a data-inert=x>");
    }

    #[test]
    fn refuses_pathologically_nested_tags() {
        let html = "<a ".repeat(200_000);
        assert!(neutralise(html.as_bytes()).is_err());
        let page = format!(
            "<img src=\"data:image/png;base64,{}\">",
            "A".repeat(1 << 20)
        );
        assert!(neutralise(page.as_bytes()).is_ok());
    }
}
