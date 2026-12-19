use super::http::{parse_response, Response, MAX_RESPONSE};
use super::model::{
    checked_id, detect_backend, parse_containers, parse_engine, parse_running, parse_stats,
};
use super::{Backend, Endpoint};

fn complete(raw: &[u8]) -> Response {
    parse_response(raw, false)
        .unwrap()
        .expect("complete response")
}

#[test]
fn reads_content_length_body_and_waits_for_the_rest() {
    let raw =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\ncontent-length: 4\r\n\r\nOK!!extra";
    assert_eq!(
        complete(raw),
        Response {
            status: 200,
            body: b"OK!!".to_vec()
        }
    );
    assert_eq!(parse_response(&raw[..raw.len() - 7], false).unwrap(), None);
    assert!(parse_response(&raw[..raw.len() - 7], true).is_err());
    assert_eq!(
        parse_response(b"HTTP/1.1 200 OK\r\nContent-", false).unwrap(),
        None
    );
}

#[test]
fn decodes_chunked_body() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;ext=1\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
    assert_eq!(complete(raw).body, b"Wikipedia");
    assert_eq!(parse_response(&raw[..raw.len() - 5], false).unwrap(), None);
    assert!(parse_response(&raw[..raw.len() - 5], true).is_err());
    let malformed = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n0\r\n\r\n";
    assert!(parse_response(malformed, false).is_err());
}

#[test]
fn reads_body_without_length_until_end_of_stream() {
    let raw = b"HTTP/1.0 200 OK\r\n\r\n{}";
    assert_eq!(parse_response(raw, false).unwrap(), None);
    assert_eq!(parse_response(raw, true).unwrap().unwrap().body, b"{}");
}

#[test]
fn rejects_oversized_responses() {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        MAX_RESPONSE + 1
    );
    assert!(parse_response(head.as_bytes(), false).is_err());
    let chunked = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
        MAX_RESPONSE + 1
    );
    assert!(parse_response(chunked.as_bytes(), true).is_err());
    let endless_head = format!("HTTP/1.1 200 OK\r\nX: {}", "a".repeat(70 * 1024));
    assert!(parse_response(endless_head.as_bytes(), false).is_err());
}

#[test]
fn keeps_non_success_status() {
    let not_found = complete(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}");
    assert_eq!(not_found.status, 404);
    assert!(!not_found.is_success());
    // 304 has no body even when the server sends no length.
    assert_eq!(complete(b"HTTP/1.1 304 Not Modified\r\n\r\n").status, 304);
    assert!(parse_response(b"SSH-2.0-OpenSSH\r\n\r\n", false).is_err());
}

#[test]
fn detects_backend() {
    assert_eq!(
        detect_backend("linux", "Debian GNU/Linux 12 (bookworm)", "6.1.0-18-amd64"),
        Backend::Native
    );
    assert_eq!(
        detect_backend("linux", "Docker Desktop", "6.10.14-linuxkit"),
        Backend::Vm
    );
    assert_eq!(
        detect_backend(
            "windows",
            "Docker Desktop",
            "5.15.153.1-microsoft-standard-WSL2"
        ),
        Backend::Wsl
    );
    assert_eq!(
        detect_backend("windows", "Docker Desktop", "6.10.14-linuxkit"),
        Backend::Vm
    );
    assert_eq!(
        detect_backend("macos", "Docker Desktop", "6.10.14-linuxkit"),
        Backend::Vm
    );
    assert_eq!(
        detect_backend("macos", "fedora", "6.12.7-200.fc41.aarch64"),
        Backend::Vm
    );

    let info = br#"{"MemTotal":8232050688,"OperatingSystem":"Docker Desktop","KernelVersion":"5.15.153.1-microsoft-standard-WSL2","NCPU":8}"#;
    let engine = parse_engine(info, "windows").unwrap();
    assert_eq!(engine.mem_total, 8_232_050_688);
    assert_eq!(engine.operating_system, "Docker Desktop");
    assert_eq!(engine.backend, Backend::Wsl);
    assert!(parse_engine(b"not json", "linux").is_err());
}

#[test]
fn parses_running_containers() {
    let body = br#"[
        {"Id":"8dfafdbc3a40aaaa","Names":["/web-1"],"Image":"nginx:latest","Command":"nginx -g 'daemon off;'","Created":1700000000,
         "Labels":{"com.docker.compose.project":"web","com.docker.compose.project.working_dir":"/home/me/web"},"State":"running"},
        {"Id":"9cd87474be90bbbb","Names":null,"Image":"alpine","Command":"sleep 1d","Created":-1,"Labels":null}
    ]"#;
    let containers = parse_containers(body).unwrap();
    assert_eq!(containers.len(), 2);
    assert_eq!(containers[0].name, "web-1");
    assert_eq!(containers[0].image, "nginx:latest");
    assert_eq!(containers[0].created_s, 1_700_000_000);
    assert_eq!(containers[0].compose_project.as_deref(), Some("web"));
    assert_eq!(
        containers[0].compose_working_dir.as_deref(),
        Some("/home/me/web")
    );
    assert_eq!(containers[1].name, "");
    assert_eq!(containers[1].created_s, 0);
    assert_eq!(containers[1].compose_project, None);
}

#[test]
fn parses_cgroup_v2_stats() {
    let body = br#"{"memory_stats":{"usage":10000,"stats":{"inactive_file":3000,"anon":6000},"limit":99999},
        "blkio_stats":{"io_service_bytes_recursive":[
            {"major":8,"minor":0,"op":"read","value":111},{"major":8,"minor":0,"op":"write","value":200},
            {"major":8,"minor":16,"op":"write","value":50}]}}"#;
    let stats = parse_stats(body).unwrap();
    assert_eq!(stats.memory_bytes, 7000);
    assert_eq!(stats.written_bytes, Some(250));
}

#[test]
fn parses_cgroup_v1_stats() {
    let body = br#"{"memory_stats":{"usage":10000,"stats":{"total_inactive_file":4000,"inactive_file":1000,"cache":5000}},
        "blkio_stats":{"io_service_bytes_recursive":[{"op":"Read","value":7},{"op":"Write","value":300},{"op":"Total","value":307}]}}"#;
    let stats = parse_stats(body).unwrap();
    assert_eq!(stats.memory_bytes, 6000);
    assert_eq!(stats.written_bytes, Some(300));

    let old = br#"{"memory_stats":{"usage":10000,"stats":{"cache":2500}},"blkio_stats":{}}"#;
    assert_eq!(parse_stats(old).unwrap().memory_bytes, 7500);
}

#[test]
fn parses_stats_of_stopped_container() {
    let body = br#"{"memory_stats":{},"blkio_stats":{"io_service_bytes_recursive":null}}"#;
    let stats = parse_stats(body).unwrap();
    assert_eq!(stats.memory_bytes, 0);
    assert_eq!(stats.written_bytes, None);
}

#[test]
fn parses_inspect_state() {
    assert!(parse_running(br#"{"Id":"x","State":{"Status":"running","Running":true}}"#).unwrap());
    assert!(!parse_running(br#"{"State":{"Running":false}}"#).unwrap());
}

#[test]
fn validates_container_ids() {
    assert!(checked_id("8dfafdbc3a40").is_ok());
    assert!(checked_id(&"a".repeat(64)).is_ok());
    assert!(checked_id("8dfafdbc3a4").is_err());
    assert!(checked_id(&"a".repeat(65)).is_err());
    assert!(checked_id("8dfafdbc3a40/../x").is_err());
    assert!(checked_id("web-1").is_err());
}

#[cfg(unix)]
#[test]
fn accepts_only_local_docker_host() {
    use std::path::PathBuf;
    assert_eq!(
        super::endpoint_from_docker_host("unix:///run/user/1000/docker.sock"),
        Some(Endpoint::Unix(PathBuf::from("/run/user/1000/docker.sock")))
    );
    assert_eq!(
        super::endpoint_from_docker_host("tcp://127.0.0.1:2375"),
        None
    );
    assert_eq!(super::endpoint_from_docker_host("unix://"), None);
}

#[cfg(windows)]
#[test]
fn accepts_only_local_docker_host() {
    assert_eq!(
        super::endpoint_from_docker_host("npipe:////./pipe/docker_engine"),
        Some(Endpoint::Pipe(r"\\.\pipe\docker_engine".to_owned()))
    );
    assert_eq!(
        super::endpoint_from_docker_host("npipe://C:/docker.txt"),
        None
    );
    assert_eq!(super::endpoint_from_docker_host("npipe:////./pipe/"), None);
    assert_eq!(
        super::endpoint_from_docker_host("tcp://127.0.0.1:2375"),
        None
    );
}
