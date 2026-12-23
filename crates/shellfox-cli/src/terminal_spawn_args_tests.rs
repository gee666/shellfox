use super::*;

fn usage(words: &[&str], run: bool) -> String {
    let error = parse_spawn(words, run).expect_err("usage error");
    error
        .downcast_ref::<CliError>()
        .expect("CliError")
        .message
        .clone()
}

#[test]
fn the_program_and_its_arguments_stay_literal() {
    let spawn = parse_spawn(
        &[
            "--env",
            "A=1",
            "--env=B=x=y",
            "--",
            "node",
            "",
            "a b",
            "--json",
            "--",
        ],
        true,
    )
    .unwrap();
    assert_eq!(spawn.session, None);
    let command = spawn.input.command.unwrap();
    assert_eq!(command.program, "node");
    assert_eq!(command.args, ["", "a b", "--json", "--"]);
    let env: Vec<_> = spawn
        .input
        .env
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str()))
        .collect();
    assert_eq!(env, [("A", "1"), ("B", "x=y")]);
    assert!(
        !format!("{:?}", parse_spawn(&["--env", "S=secret"], false).unwrap()).contains("secret")
    );
}

#[test]
fn a_session_is_optional_and_named_once() {
    let id = "67e55044-10b1-426f-9247-bb680e5fe0c8";
    let spawn = parse_spawn(&[id, "--title", "worker"], false).unwrap();
    assert_eq!(spawn.session, Some(Target::Id(id.parse().unwrap())));
    assert_eq!(spawn.input.title.as_deref(), Some("worker"));
    let spawn = parse_spawn(&["--current"], false).unwrap();
    assert_eq!(spawn.session, Some(Target::Current));
    assert!(parse_spawn(&[id, "--id", id], false).is_err());
    assert!(parse_spawn(&[id, "--current"], false).is_err());
    assert!(parse_spawn(&[id, id], false).is_err());
    let spawn = parse_spawn(&["--parent", id, "--", "make"], true).unwrap();
    assert_eq!(spawn.parent, Some(Parent::Tab(id.parse().unwrap())));
    assert_eq!(spawn.session, None);
    let spawn = parse_spawn(&["--subtab"], false).unwrap();
    assert_eq!(spawn.parent, Some(Parent::Current));
    assert_eq!(
        usage(&["--parent", id, "--subtab"], false),
        "Choose --parent or --subtab."
    );
    assert!(usage(&["--parent", "short"], false).starts_with("--parent requires"));
}

#[test]
fn a_named_session_or_parent_lends_its_folder_unless_cwd_is_given() {
    let id = "67e55044-10b1-426f-9247-bb680e5fe0c8";
    let inherits = |words: &[&str]| parse_spawn(words, false).unwrap().inherit_folder;
    assert!(inherits(&[id]) && inherits(&["--id", id]) && inherits(&["--parent", id]));
    assert!(!inherits(&[id, "--cwd", "."]) && !inherits(&["--parent", id, "--cwd=."]));
    // Detached, or in the terminal this command runs in: the caller's folder.
    assert!(!inherits(&[]) && !inherits(&["--current"]) && !inherits(&["--subtab"]));
}

#[test]
fn invalid_combinations_are_usage_errors() {
    assert!(usage(&[], true).starts_with("Usage: shellfox terminals run"));
    assert!(usage(&["--"], true).starts_with("Usage: shellfox terminals run"));
    assert_eq!(
        usage(&["--title", "a", "--title", "b"], false),
        "Duplicate option: --title"
    );
    assert_eq!(usage(&["--nope"], false), "Unknown option: --nope");
    assert_eq!(
        usage(&["--profile", "cmd", "--", "x"], true),
        "Unknown option: --profile"
    );
    assert!(usage(&["--profile", "cmd", "--", "x"], false).starts_with("--profile"));
    assert_eq!(
        usage(&["--env", "=1"], false),
        "--env requires NAME=VALUE or NAME."
    );
    assert!(usage(&["--env", "SHELLFOX_SURELY_UNSET_9"], false).contains("is not set"));
    assert_eq!(usage(&["--cwd"], false), "Missing value for --cwd");
}

#[test]
fn wait_takes_one_terminal_and_an_optional_timeout() {
    let id = "67e55044-10b1-426f-9247-bb680e5fe0c8";
    assert_eq!(
        parse_follow("wait", &[id, "--timeout", "1.5"]).unwrap(),
        Follow::Wait {
            tab: id.parse().unwrap(),
            timeout: Some(Duration::from_millis(1500)),
        }
    );
    assert!(parse_follow("wait", &[]).is_err());
    assert!(parse_follow("wait", &[id, id]).is_err());
    assert!(parse_follow("wait", &[id, "--timeout", "-1"]).is_err());
    assert!(parse_follow("wait", &[id, "--timeout=1", "--timeout=2"]).is_err());
}
