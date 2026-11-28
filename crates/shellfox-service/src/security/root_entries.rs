//! The one list of entries a host creates in its data root. `plan` accepts a
//! root only when every entry is listed here, so the producers name their
//! entries through these constants. Also the OS litter that is ignored.
use std::ffi::OsStr;

pub(crate) const ENDPOINT_DIRECTORY: &str = "rust-service-v1";
/// Terminal upload inbox.
pub(crate) const UPLOADS_DIRECTORY: &str = "uploads";
/// Left by earlier 0.10 builds until `Service::open_owned` prunes it.
pub(crate) const TERMINAL_HOME_DIRECTORY: &str = "terminal-home";
/// The Go helper's ownership lock (native/tailscale/ownership.go).
pub(crate) const HOST_LOCK_DIRECTORY: &str = ".host-lock";
pub(crate) const WINDOW_STATE_FILE: &str = "desktop-window.json";
/// Windows keep-awake lid journal.
pub(crate) const KEEP_AWAKE_JOURNAL: &str = "keep-awake-lid.txt";
/// Staging file of an interrupted `NativeSystemFiles::replace` of the window state.
const STAGED_PREFIX: &str = ".shellfox-";
const STAGED_SUFFIX: &str = ".new";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Directory,
    File,
}

pub(crate) const ROOT_ENTRIES: &[(&str, Kind)] = &[
    (ENDPOINT_DIRECTORY, Kind::Directory),
    (UPLOADS_DIRECTORY, Kind::Directory),
    (TERMINAL_HOME_DIRECTORY, Kind::Directory),
    (HOST_LOCK_DIRECTORY, Kind::Directory),
    (shellfox_host::STORE_ARTIFACTS[0], Kind::File),
    (shellfox_host::STORE_ARTIFACTS[1], Kind::File),
    (shellfox_host::STORE_ARTIFACTS[2], Kind::File),
    (shellfox_host::STORE_ARTIFACTS[3], Kind::File),
    (shellfox_host::STORE_ARTIFACTS[4], Kind::File),
    (WINDOW_STATE_FILE, Kind::File),
    (KEEP_AWAKE_JOURNAL, Kind::File),
];

/// Files that file managers drop into any folder they show.
const OS_LITTER: &[&str] = &[
    ".DS_Store",
    "Thumbs.db",
    "ehthumbs.db",
    "desktop.ini",
    ".directory",
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Known(Kind),
    /// OS litter or a staging leftover: never inspected, never protected.
    Ignored,
    Unexpected,
}

pub(crate) fn classify(name: &OsStr) -> Entry {
    let Some(name) = name.to_str() else {
        return Entry::Unexpected;
    };
    if let Some((_, kind)) = ROOT_ENTRIES.iter().find(|(known, _)| *known == name) {
        return Entry::Known(*kind);
    }
    let litter = OS_LITTER
        .iter()
        .any(|litter| litter.eq_ignore_ascii_case(name))
        // macOS AppleDouble files on volumes without extended attributes.
        || name.starts_with("._");
    let staged = name.len() > STAGED_PREFIX.len() + STAGED_SUFFIX.len()
        && name.starts_with(STAGED_PREFIX)
        && name.ends_with(STAGED_SUFFIX);
    if litter || staged {
        Entry::Ignored
    } else {
        Entry::Unexpected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listed_entries_are_known_and_litter_is_ignored() {
        for (name, kind) in ROOT_ENTRIES {
            assert_eq!(classify(OsStr::new(name)), Entry::Known(*kind));
        }
        for name in [".DS_Store", "thumbs.db", "Desktop.ini", "._rust-service-v1"] {
            assert_eq!(classify(OsStr::new(name)), Entry::Ignored, "{name}");
        }
        assert_eq!(
            classify(OsStr::new(
                ".shellfox-0f6c1e2a-0000-4000-8000-000000000000.new"
            )),
            Entry::Ignored
        );
        for name in [
            "notes.txt",
            ".shellfox-.new",
            "Uploads",
            "shellfox-rust-v1.sqlite3-x",
        ] {
            assert_eq!(classify(OsStr::new(name)), Entry::Unexpected, "{name}");
        }
    }
}
