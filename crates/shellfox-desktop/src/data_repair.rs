//! A host that refused its data root for unexpected items: the user picks
//! Move aside, Delete or Quit. The UI applies the choice to exactly the items
//! it listed, then starts the host again.
use shellfox_service::{
    local::LocalBootstrap,
    startup_error::{RepairAction, StartupError},
};
use std::path::Path;

/// The user chose Quit over repairing the data folder. Shown as no error.
#[derive(Debug)]
pub(crate) struct Declined;
impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Startup cancelled; the data folder was not changed.")
    }
}
impl std::error::Error for Declined {}

const LISTED: usize = 10;
const MOVE: &str = "Move aside and continue";
const DELETE: &str = "Delete and continue";

/// True once the agreed repair of `data` is done, `Err(Declined)` for Quit,
/// false when `error` is not about unexpected items or no dialog could be shown.
pub(crate) fn resolve(error: &anyhow::Error, data: &Path) -> anyhow::Result<bool> {
    let Some(StartupError::DataDirUnexpectedItems { root, items }) = StartupError::find(error)
    else {
        return Ok(false);
    };
    let question = question(&root.display().to_string(), items);
    let action = match crate::native_dialog::choose(&question, MOVE, DELETE, "Quit") {
        Some(crate::native_dialog::Choice::First) => RepairAction::Move,
        Some(crate::native_dialog::Choice::Second) => RepairAction::Delete,
        Some(crate::native_dialog::Choice::Cancel) => return Err(Declined.into()),
        None => return Ok(false),
    };
    LocalBootstrap::repair_data_dir(data, action, items)?;
    Ok(true)
}

fn question(root: &str, items: &[String]) -> String {
    let mut text = format!("{root} contains items Shellfox did not create:\n");
    for item in items.iter().take(LISTED) {
        text.push_str(&format!("\n  {item}"));
    }
    if items.len() > LISTED {
        text.push_str(&format!("\n  and {} more", items.len() - LISTED));
    }
    text.push_str(&format!(
        "\n\nNothing was changed. Move aside puts them in {root}-unexpected-<time>. If this is not a Shellfox folder, choose Quit."
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_question_lists_the_items_and_where_they_go() {
        let items: Vec<String> = (1..=12).map(|n| format!("f{n}")).collect();
        let text = question("/d/host", &items);
        assert!(text.starts_with("/d/host contains items Shellfox did not create:\n\n  f1\n  f2"));
        assert!(text.contains("  f10\n  and 2 more\n\n"));
        assert!(text.contains("/d/host-unexpected-<time>"));
    }
    #[test]
    fn other_errors_ask_nothing() {
        let error = anyhow::Error::new(StartupError::OtherVersionRunning);
        assert!(matches!(resolve(&error, Path::new("/d")), Ok(false)));
    }
}
