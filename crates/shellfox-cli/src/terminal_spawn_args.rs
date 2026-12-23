//! Grammar for `terminals start|run|wait`: options and an optional session
//! first, then `--` and the program with its literal arguments.
use crate::{
    manager_args::{Parent, Target},
    output::CliError,
};
use anyhow::Result;
use shellfox_core::{EnvVar, ProfileId, SessionId, TabId};
use shellfox_service::local_api::{SpawnTerminal, TerminalCommand};
use std::time::Duration;

pub const START_USAGE: &str = "Usage: shellfox terminals start [SESSION_UUID|--current|--id UUID] [--parent TERMINAL_UUID|--subtab] [--cwd PATH] [--title TEXT] [--profile ID] [--env NAME[=VALUE]]... [-- PROGRAM [ARG...]]";
pub const RUN_USAGE: &str = "Usage: shellfox terminals run [SESSION_UUID|--current|--id UUID] [--parent TERMINAL_UUID|--subtab] [--cwd PATH] [--title TEXT] [--env NAME[=VALUE]]... -- PROGRAM [ARG...]";
pub const WAIT_USAGE: &str = "Usage: shellfox terminals wait TERMINAL_UUID [--timeout SECONDS]";

/// A terminal to start. No session and no parent start it detached.
#[derive(PartialEq)]
pub struct Spawn {
    /// None with a parent takes the parent's session.
    pub session: Option<Target>,
    pub parent: Option<Parent>,
    /// No `--cwd`, and a session or parent named by UUID: it opens in that one's
    /// folder, since this command may run in an unrelated one.
    pub inherit_folder: bool,
    /// Its `session_id` is filled in once `session` is resolved, and its `cwd`
    /// is replaced when `inherit_folder` is set.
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
    let (mut current, mut subtab) = (false, false);
    let mut parent = None;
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
        if flag == "--current" || flag == "--subtab" {
            let seen = if flag == "--current" {
                &mut current
            } else {
                &mut subtab
            };
            if inline.is_some() || *seen {
                return Err(usage());
            }
            *seen = true;
            continue;
        }
        let valued = ["--env", "--id", "--cwd", "--title", "--parent"];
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
            "--parent" => &mut parent,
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
    let parent = Parent::parse(parent.as_deref(), subtab)?;
    let session = match session {
        Some(id) => Some(Target::Id(id)),
        None => current.then_some(Target::Current),
    };
    let inherit_folder = cwd.is_none()
        && match (&parent, &session) {
            (Some(parent), _) => matches!(parent, Parent::Tab(_)),
            (None, session) => matches!(session, Some(Target::Id(_))),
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
        parent_tab_id: None,
        title,
        cwd,
        profile_id,
        command,
        env,
    };
    shellfox_protocol::Validate::validate(&input)
        .map_err(|_| CliError::usage("Invalid program, argument or environment variable."))?;
    Ok(Spawn {
        session,
        parent,
        inherit_folder,
        input,
    })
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
#[path = "terminal_spawn_args_tests.rs"]
mod tests;
