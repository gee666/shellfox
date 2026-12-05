//! Grammar for `terminals start|run|wait`: options and an optional session
//! first, then `--` and the program with its literal arguments.
use crate::{manager_args::Target, output::CliError};
use anyhow::Result;
use shellfox_core::{EnvVar, ProfileId, SessionId, TabId};
use shellfox_service::local_api::{SpawnTerminal, TerminalCommand};
use std::time::Duration;

pub const START_USAGE: &str = "Usage: shellfox terminals start [SESSION_UUID|--current|--id UUID] [--cwd PATH] [--title TEXT] [--profile ID] [--env NAME[=VALUE]]... [-- PROGRAM [ARG...]]";
pub const RUN_USAGE: &str = "Usage: shellfox terminals run [SESSION_UUID|--current|--id UUID] [--cwd PATH] [--title TEXT] [--env NAME[=VALUE]]... -- PROGRAM [ARG...]";
pub const WAIT_USAGE: &str = "Usage: shellfox terminals wait TERMINAL_UUID [--timeout SECONDS]";

/// A terminal to start. No session starts it detached.
#[derive(PartialEq)]
pub struct Spawn {
    pub session: Option<Target>,
    /// Its `session_id` is filled in once `session` is resolved.
    pub input: SpawnTerminal,
}
// Debug must never show arguments or variable values.
impl std::fmt::Debug for Spawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Spawn(<redacted>)")
    }
}

/// `terminals run` and `terminals wait`, which end with the program's exit code.
#[derive(Debug, PartialEq)]
pub enum Follow {
    Run(Box<Spawn>),
    Wait {
        tab: TabId,
        timeout: Option<Duration>,
    },
}

pub fn parse_follow(operation: &str, words: &[&str]) -> Result<Follow> {
    Ok(match operation {
        "run" => Follow::Run(Box::new(parse_spawn(words, true)?)),
        _ => parse_wait(words)?,
    })
}

/// `start` takes an optional program; `run` requires one.
pub fn parse_spawn(words: &[&str], run: bool) -> Result<Spawn> {
    let usage = || CliError::usage(if run { RUN_USAGE } else { START_USAGE });
    let separator = words.iter().position(|word| *word == "--");
    let (options, command) = match separator {
        Some(at) => (&words[..at], Some(&words[at + 1..])),
        None => (words, None),
    };
    let mut session = None;
    let mut current = false;
    let (mut cwd, mut title, mut profile) = (None, None, None);
    let mut env = Vec::new();
    let mut index = 0;
    while index < options.len() {
        let word = options[index];
        index += 1;
        if !word.starts_with("--") {
            if session.is_some() {
                return Err(CliError::usage("Expected at most one session UUID."));
            }
            session = Some(session_id(word)?);
            continue;
        }
        let (flag, inline) = match word.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (word, None),
        };
        if flag == "--current" {
            if inline.is_some() || current {
                return Err(usage());
            }
            current = true;
            continue;
        }
        let valued = ["--env", "--id", "--cwd", "--title"];
        if !valued.contains(&flag) && (run || flag != "--profile") {
            return Err(CliError::usage(format!("Unknown option: {flag}")));
        }
        let value = match inline {
            Some(value) => value,
            None => {
                index += 1;
                *options
                    .get(index - 1)
                    .ok_or_else(|| CliError::usage(format!("Missing value for {flag}")))?
            }
        };
        let slot = match flag {
            "--env" => {
                env.push(variable(value)?);
                continue;
            }
            "--id" => {
                if session.is_some() {
                    return Err(CliError::usage(
                        "Choose one explicit session ID, not both a positional ID and --id.",
                    ));
                }
                session = Some(session_id(value)?);
                continue;
            }
            "--cwd" => &mut cwd,
            "--title" => &mut title,
            _ => &mut profile,
        };
        if slot.replace(value.to_owned()).is_some() {
            return Err(CliError::usage(format!("Duplicate option: {flag}")));
        }
    }
    let command = match command {
        Some([program, args @ ..]) if !program.is_empty() => Some(TerminalCommand {
            program: (*program).to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }),
        Some(_) => return Err(usage()),
        None if run => return Err(usage()),
        None => None,
    };
    if command.is_some() && profile.is_some() {
        return Err(CliError::usage(
            "--profile selects a shell; a program runs in place of it.",
        ));
    }
    if current && session.is_some() {
        return Err(CliError::usage("Choose --current or one session UUID."));
    }
    let session = match session {
        Some(id) => Some(Target::Id(id)),
        None => current.then_some(Target::Current),
    };
    let invoking = std::env::current_dir()?;
    let cwd = crate::launch_args::directory(cwd.as_deref().unwrap_or("."), &invoking)?;
    let profile_id = profile
        .map(|id| ProfileId::new(&id).map_err(|_| CliError::usage("Invalid terminal profile.")))
        .transpose()?;
    if let Some(title) = &title {
        shellfox_core::validation::title(title)
            .map_err(|_| CliError::usage("Invalid terminal title."))?;
    }
    let input = SpawnTerminal {
        session_id: None,
        title,
        cwd,
        profile_id,
        command,
        env,
    };
    shellfox_protocol::Validate::validate(&input)
        .map_err(|_| CliError::usage("Invalid program, argument or environment variable."))?;
    Ok(Spawn { session, input })
}

/// `NAME=VALUE`, or `NAME` to pass on this shell's value.
fn variable(text: &str) -> Result<EnvVar> {
    let (name, value) = match text.split_once('=') {
        Some((name, value)) => (name, value.to_owned()),
        None => {
            let value = std::env::var(text)
                .map_err(|_| CliError::usage(format!("{text} is not set in this shell.")))?;
            (text, value)
        }
    };
    if name.is_empty() {
        return Err(CliError::usage("--env requires NAME=VALUE or NAME."));
    }
    Ok(EnvVar {
        name: name.to_owned(),
        value,
    })
}

fn session_id(value: &str) -> Result<SessionId> {
    full_uuid(value).ok_or_else(|| CliError::usage("Expected a full session UUID."))
}
fn full_uuid<T: std::str::FromStr>(value: &str) -> Option<T> {
    (value.len() == 36 && uuid::Uuid::try_parse(value).is_ok())
        .then(|| value.parse().ok())
        .flatten()
}

fn parse_wait(words: &[&str]) -> Result<Follow> {
    let usage = || CliError::usage(WAIT_USAGE);
    let (mut tab, mut timeout) = (None, None);
    let mut index = 0;
    while index < words.len() {
        let word = words[index];
        index += 1;
        let seconds = match word.split_once('=') {
            Some(("--timeout", value)) => Some(value),
            _ if word == "--timeout" => {
                index += 1;
                Some(*words.get(index - 1).ok_or_else(usage)?)
            }
            _ => None,
        };
        match seconds {
            Some(_) if timeout.is_some() => {
                return Err(CliError::usage("Duplicate option: --timeout"))
            }
            Some(seconds) => {
                let seconds = seconds
                    .parse::<f64>()
                    .ok()
                    .filter(|s| s.is_finite() && *s >= 0.0 && *s <= 31_536_000.0)
                    .ok_or_else(|| CliError::usage("--timeout takes a number of seconds."))?;
                timeout = Some(Duration::from_secs_f64(seconds));
            }
            None if word.starts_with("--") || tab.is_some() => return Err(usage()),
            None => {
                tab = Some(
                    full_uuid(word)
                        .ok_or_else(|| CliError::usage("Expected a full terminal UUID."))?,
                )
            }
        }
    }
    Ok(Follow::Wait {
        tab: tab.ok_or_else(usage)?,
        timeout,
    })
}

#[cfg(test)]
mod tests {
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
            !format!("{:?}", parse_spawn(&["--env", "S=secret"], false).unwrap())
                .contains("secret")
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
}
