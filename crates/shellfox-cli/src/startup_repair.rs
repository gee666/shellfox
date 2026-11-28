//! A host start the data root refused: the exact repair command, the prompt
//! on a terminal, and the agreed repair before the start resumes.
use shellfox_service::{
    local::LocalBootstrap,
    startup_error::{RepairAction, StartupError},
};
use std::{
    ffi::OsString,
    io::{BufRead, IsTerminal, Write},
    path::Path,
};

/// This invocation again with the repair flag first, where selection flags go.
pub fn repair_command(action: RepairAction) -> String {
    command_with(std::env::args_os().collect(), action)
}
fn command_with(all: Vec<OsString>, action: RepairAction) -> String {
    let flag = format!("{}={}", RepairAction::FLAG, action.name());
    // Leave out a repair flag of this invocation, if it had one.
    let mut words = Vec::with_capacity(all.len() + 1);
    let mut all = all.into_iter();
    while let Some(word) = all.next() {
        match word.to_str() {
            Some(text) if text == RepairAction::FLAG => {
                all.next();
            }
            Some(text) if text.starts_with(&format!("{}=", RepairAction::FLAG)) => {}
            _ => words.push(word),
        }
    }
    if words.is_empty() {
        words.push("shellfox".into());
    }
    words.insert(1, flag.into());
    words
        .iter()
        .map(|word| quote(&word.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}
fn quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=./:\\".contains(c))
    {
        word.to_owned()
    } else if cfg!(windows) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The text `print_error` shows for a typed startup failure.
pub fn human(error: &StartupError) -> String {
    match error {
        StartupError::DataDirUnexpectedItems { root, .. } => format!(
            "{}\n  Move them aside to {}-unexpected-<time> and start: {}\n  Delete them and start: {}\n  If this is not a Shellfox folder, choose another data folder instead.",
            error.message(),
            root.display(),
            repair_command(RepairAction::Move),
            repair_command(RepairAction::Delete)
        ),
        _ => format!("{}\n  {}", error.message(), error.advice()),
    }
}

/// Asks on a terminal what to do about unexpected items. None to quit.
pub fn ask(error: &StartupError) -> Option<RepairAction> {
    let StartupError::DataDirUnexpectedItems { root, .. } = error else {
        return None;
    };
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return None;
    }
    let mut stderr = std::io::stderr();
    let _ = write!(
        stderr,
        "Shellfox: {}\n[m]ove them aside to {}-unexpected-<time>, [d]elete them, or [q]uit? ",
        error.message(),
        root.display()
    );
    let _ = stderr.flush();
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).ok()?;
    match answer.trim() {
        "m" | "M" | "move" => Some(RepairAction::Move),
        "d" | "D" | "delete" => Some(RepairAction::Delete),
        _ => None,
    }
}

/// Applies the agreed repair and says what it did.
pub fn apply(data: &Path, action: RepairAction) -> anyhow::Result<()> {
    let report = LocalBootstrap::repair_data_dir(data, action)?;
    match (&report.moved_to, report.items.len()) {
        (_, 0) => {}
        (Some(aside), count) => {
            eprintln!("Shellfox: moved {count} item(s) to {}.", aside.display())
        }
        (None, count) => eprintln!("Shellfox: deleted {count} item(s)."),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_command_repeats_the_invocation_with_the_flag_first() {
        let words = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            command_with(words(&["shellfox", "host", "run"]), RepairAction::Move),
            "shellfox --repair-data-dir=move host run"
        );
        assert_eq!(
            command_with(
                words(&[
                    "shellfox",
                    "--repair-data-dir",
                    "move",
                    "--data-dir",
                    "/a b",
                    "host",
                    "run"
                ]),
                RepairAction::Delete
            ),
            if cfg!(windows) {
                r#"shellfox --repair-data-dir=delete --data-dir "/a b" host run"#
            } else {
                "shellfox --repair-data-dir=delete --data-dir '/a b' host run"
            }
        );
    }
}
