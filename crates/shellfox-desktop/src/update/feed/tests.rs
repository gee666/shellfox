use super::*;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn fixture(
    payload: &'static str,
    size: u64,
    hash: &str,
    duplicate: bool,
) -> (Feed, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let asset = serde_json::json!({
        "name": "ShellfoxSetup.exe", "size": size, "digest": format!("sha256:{hash}"),
        "browser_download_url": format!("{origin}/releases/download/v2.0.0/ShellfoxSetup.exe"),
    });
    let json = serde_json::json!({ "tag_name": "v2.0.0", "assets": vec![asset; if duplicate { 2 } else { 1 }] }).to_string();
    let task = tokio::spawn(async move {
        for response in [json.as_str(), payload] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
                assert!(request.len() < 8192);
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response.len()
            );
            stream.write_all(header.as_bytes()).await.unwrap();
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let feed = Feed::with_urls(
        format!("{origin}/latest").parse().unwrap(),
        format!("{origin}/releases").parse().unwrap(),
    )
    .unwrap();
    (feed, task)
}

#[test]
fn product_version_is_newer_than_the_installed_electron_release() {
    let version = Version::parse(env!("SHELLFOX_VERSION")).unwrap();
    assert!(version > Version::new(0, 9, 15));
}

#[tokio::test]
async fn verifies_size_and_digest_from_loopback_feed() {
    let scratch = tempfile::tempdir().unwrap();
    let digest = format!("{:x}", Sha256::digest(b"test installer"));
    for (case, payload, size, hash, valid) in [
        ("valid", "test installer", 14, digest.clone(), true),
        ("short", "test installer", 15, digest.clone(), false),
        ("long", "test installer", 13, digest, false),
        ("digest", "test installer", 14, "00".repeat(32), false),
    ] {
        let (feed, task) = fixture(payload, size, &hash, false).await;
        let release = feed.check(|_| "ShellfoxSetup.exe".into()).await.unwrap();
        assert_eq!(release.version, Version::new(2, 0, 0));
        let file = scratch.path().join(case);
        assert_eq!(
            feed.download(&release.asset.unwrap(), &file, |_| {})
                .await
                .is_ok(),
            valid,
            "{case}"
        );
        if valid {
            assert_eq!(std::fs::read(file).unwrap(), payload.as_bytes());
        }
        task.await.unwrap();
    }
}

#[tokio::test]
async fn duplicate_asset_is_notice_only() {
    let (feed, task) = fixture("unused", 1, &"00".repeat(32), true).await;
    let release = feed.check(|_| "ShellfoxSetup.exe".into()).await.unwrap();
    assert_eq!(release.version, Version::new(2, 0, 0));
    assert!(release.asset.is_none());
    task.abort();
}

#[test]
fn only_trusted_https_origins_can_receive_download_redirects() {
    let source = Url::parse(RELEASES).unwrap();
    for url in [
        "http://github.com/path",
        "https://other.example/",
        "https://release-assets.githubusercontent.com:123/",
        "https://user@github.com/path",
    ] {
        assert!(
            !allowed_asset_origin(&url.parse().unwrap(), &source),
            "{url}"
        );
    }
    assert!(allowed_asset_origin(
        &"https://release-assets.githubusercontent.com/path"
            .parse()
            .unwrap(),
        &source
    ));
}

/// Test builds are published as GitHub pre-releases; installed apps must never pick them up.
#[tokio::test]
async fn prerelease_metadata_is_never_an_update() {
    for (tag, prerelease) in [
        ("v2.0.0", true),
        ("v2.0.0-beta.1", false),
        ("v2.0.0-beta.1", true),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let json = serde_json::json!({ "tag_name": tag, "prerelease": prerelease, "assets": [] })
            .to_string();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                json.len()
            );
            stream.write_all(header.as_bytes()).await.unwrap();
            stream.write_all(json.as_bytes()).await.unwrap();
        });
        let feed = Feed::with_urls(
            format!("{origin}/latest").parse().unwrap(),
            format!("{origin}/releases").parse().unwrap(),
        )
        .unwrap();
        assert!(
            feed.check(|_| "ShellfoxSetup.exe".into()).await.is_err(),
            "{tag} {prerelease}"
        );
        task.await.unwrap();
    }
}

#[test]
fn stable_release_is_newer_than_its_own_prerelease() {
    let stable = Version::new(0, 10, 0);
    assert!(stable > Version::parse("0.10.0-beta.3").unwrap());
    assert!(Version::parse("0.10.1").unwrap() > Version::parse("0.10.1-rc.1").unwrap());
}

/// Reads one request head and answers it with `respond(head)`.
async fn serve_once(listener: &TcpListener, respond: impl FnOnce(&str) -> Vec<u8>) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        request.push(stream.read_u8().await.unwrap());
    }
    let reply = respond(&String::from_utf8_lossy(&request).to_ascii_lowercase());
    let _ = stream.write_all(&reply).await;
}

#[tokio::test]
async fn a_dropped_download_continues_from_where_it_stopped() {
    const BODY: &[u8] = b"a long installer that the network drops halfway";
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let asset = Asset {
        name: "ShellfoxSetup.exe".into(),
        url: format!("{origin}/releases/download/v2.0.0/ShellfoxSetup.exe")
            .parse()
            .unwrap(),
        size: BODY.len() as u64,
        sha256: format!("{:x}", Sha256::digest(BODY)),
    };
    let server = tokio::spawn(async move {
        serve_once(&listener, |_| {
            let mut reply =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", BODY.len()).into_bytes();
            reply.extend_from_slice(&BODY[..20]);
            reply
        })
        .await;
        serve_once(&listener, |head| {
            assert!(head.contains("range: bytes=20-"), "{head}");
            let mut reply = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 20-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                BODY.len() - 1,
                BODY.len(),
                BODY.len() - 20
            )
            .into_bytes();
            reply.extend_from_slice(&BODY[20..]);
            reply
        })
        .await;
    });
    let feed = Feed::with_urls(
        format!("{origin}/latest").parse().unwrap(),
        format!("{origin}/releases").parse().unwrap(),
    )
    .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("ShellfoxSetup.exe");
    let error = feed.download(&asset, &file, |_| {}).await.unwrap_err();
    assert_eq!(
        shellfox_service::update_download::Failure::of(&error),
        shellfox_service::update_download::Failure::Offline
    );
    let seen = std::sync::Mutex::new(Vec::new());
    feed.download(&asset, &file, |received| {
        seen.lock().unwrap().push(received)
    })
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), BODY);
    assert_eq!(seen.lock().unwrap().first(), Some(&20));
    // A verified file is not downloaded again.
    feed.download(&asset, &file, |_| {}).await.unwrap();
}

#[tokio::test]
async fn the_previous_release_is_found_by_its_tag_even_as_a_prerelease() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let json = serde_json::json!({ "tag_name": "v1.0.0-beta.2", "prerelease": true, "assets": [] })
        .to_string();
    let server = tokio::spawn(async move {
        serve_once(&listener, |head| {
            assert!(head.starts_with("get /tags/v1.0.0-beta.2 "), "{head}");
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            )
            .into_bytes()
        })
        .await;
    });
    let feed = Feed::with_urls(
        format!("{origin}/latest").parse().unwrap(),
        format!("{origin}/releases").parse().unwrap(),
    )
    .unwrap();
    let version = Version::parse("1.0.0-beta.2").unwrap();
    let release = feed
        .tagged(&version, |_| "ShellfoxSetup.exe".into())
        .await
        .unwrap();
    assert_eq!(release.version, version);
    server.await.unwrap();
}
