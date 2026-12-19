use super::*;

const HOME: &str = if cfg!(windows) {
    r"C:\Users\me"
} else {
    "/home/me"
};

fn expanded(path: &str, home: Option<&str>) -> Result<String, AppError> {
    let mut path = path.to_owned();
    expand_home(&mut path, home).map(|()| path)
}

#[test]
fn host_home_requests_name_the_host_account_home() {
    assert_eq!(expanded("~", Some(HOME)).unwrap(), HOME);
    assert_eq!(
        Path::new(&expanded("~/docs/a.txt", Some(HOME)).unwrap()),
        Path::new(HOME).join("docs/a.txt")
    );
    if cfg!(windows) {
        assert_eq!(
            Path::new(&expanded(r"~\docs", Some(HOME)).unwrap()),
            Path::new(HOME).join("docs")
        );
    }
}

#[test]
fn other_paths_are_left_for_session_resolution() {
    for path in ["~user", "~.txt", "docs/~", ".", "/tmp", r"C:\Temp"] {
        assert_eq!(expanded(path, Some(HOME)).unwrap(), path);
    }
    assert_eq!(expanded("docs", None).unwrap(), "docs");
}

#[test]
fn a_missing_host_home_is_reported_instead_of_guessed() {
    let error = expanded("~", None).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
}
