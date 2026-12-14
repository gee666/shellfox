//! Path validators run once per catalog entry, so they must stay cheap and stable.
use shellfox_protocol::{files, validation};

#[test]
fn cwd_accepts_local_and_wsl_paths() {
    for ok in [
        "/",
        "/home/me",
        "C:\\",
        "c:/work",
        r"\\wsl.localhost\Debian",
        r"\\WSL.LOCALHOST\Debian\tmp",
        r"\\wsl$\Ubuntu\home\me",
        r"\\wsl$\Ubuntu\",
    ] {
        assert!(validation::cwd(ok).is_ok(), "{ok}");
    }
}

#[test]
fn cwd_rejects_remote_and_malformed_paths() {
    for bad in [
        "",
        "relative",
        "//server/share",
        r"\\server\share",
        r"\\wsl.localhost\",
        r"\\wsl.localhost\Deb/ian",
        r"\\wsl.localhostx\Debian",
        "C:",
        "/tmp/a://b",
        "/tmp/\n",
    ] {
        assert!(validation::cwd(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn file_path_rejects_url_schemes() {
    for ok in ["/tmp/a", "C:\\x", "a", "C:x", "1a:b"] {
        assert!(files::path(ok).is_ok(), "{ok}");
    }
    for bad in ["", "file:x", "HTTP:x", "a+b.c-d:x", "/x://y", "/tmp/\u{7f}"] {
        assert!(files::path(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn validators_give_identical_results_on_repeat_calls() {
    let paths = ["/home/me", r"\\wsl$\Ubuntu\x", "file:x", "relative"];
    let first: Vec<_> = paths
        .iter()
        .map(|p| (validation::cwd(p).is_ok(), files::path(p).is_ok()))
        .collect();
    for _ in 0..1000 {
        let again: Vec<_> = paths
            .iter()
            .map(|p| (validation::cwd(p).is_ok(), files::path(p).is_ok()))
            .collect();
        assert_eq!(again, first);
    }
}
