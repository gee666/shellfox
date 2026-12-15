//! Breadth-first, time-boxed search for a link below the project folders.
//!
//! Each depth level is read by a few threads at once. The search stops at the deadline
//! or the folder limit and then reports itself incomplete, so a lone partial match is
//! never opened as if it were the only one.
use super::{same_name, LinkPath};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub(super) struct Budget {
    pub time: Duration,
    pub folders: usize,
    pub matches: usize,
}

impl Budget {
    pub const DEFAULT: Self = Self {
        time: Duration::from_millis(150),
        folders: 40_000,
        matches: 64,
    };
}

pub(super) struct Search {
    /// Matches with the folder they were found under.
    pub matches: Vec<(PathBuf, PathBuf)>,
    pub complete: bool,
}

/// Dependency, cache and build-tool folders: large, and never where an agent saves output.
const SKIPPED: &[&str] = &[
    "node_modules",
    "bower_components",
    "jspm_packages",
    "__pycache__",
    "site-packages",
    "Pods",
    "DerivedData",
];
/// Folders that mark their parent as a virtual environment or a cache (Cargo's `target`).
const MARKERS: &[&str] = &["pyvenv.cfg", "CACHEDIR.TAG"];
/// Large per-user application data, skipped directly under the home folder.
const HOME_SKIPPED: &[&str] = &["AppData", "Library"];
/// How far up from a tab's folder to look for the repository root.
const ROOT_LEVELS: usize = 32;

/// The repository root above each base, or the base itself. Never the filesystem root,
/// and never above the home folder. Nested roots are covered by their outer root.
pub(super) fn roots(bases: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for base in bases {
        let root = project_root(base, home);
        if root.parent().is_none() || roots.iter().any(|known| root.starts_with(known)) {
            continue;
        }
        roots.retain(|known| !known.starts_with(&root));
        roots.push(root);
    }
    roots
}

fn project_root(base: &Path, home: Option<&Path>) -> PathBuf {
    for folder in base.ancestors().take(ROOT_LEVELS) {
        if Some(folder) == home || folder.parent().is_none() {
            break;
        }
        if folder.join(".git").exists() {
            return folder.to_path_buf();
        }
    }
    base.to_path_buf()
}

pub(super) fn search(
    roots: &[PathBuf],
    link: &LinkPath,
    home: Option<&Path>,
    budget: Budget,
) -> Search {
    let deadline = Instant::now() + budget.time;
    let walker = Walker { link, home };
    let mut level: Vec<Folder> = roots
        .iter()
        .map(|root| Folder {
            path: root.clone(),
            root: root.clone(),
            top: true,
        })
        .collect();
    let mut matches = Vec::new();
    let mut read = 0;
    while !level.is_empty() {
        if read + level.len() > budget.folders {
            return Search {
                matches,
                complete: false,
            };
        }
        read += level.len();
        let (found, next, finished) = walker.level(&level, deadline);
        matches.extend(found);
        if !finished || matches.len() >= budget.matches {
            matches.truncate(budget.matches);
            return Search {
                matches,
                complete: false,
            };
        }
        level = next;
    }
    Search {
        matches,
        complete: true,
    }
}

struct Folder {
    path: PathBuf,
    root: PathBuf,
    top: bool,
}

struct Walker<'a, 'b> {
    link: &'a LinkPath<'b>,
    home: Option<&'a Path>,
}

type Level = (Vec<(PathBuf, PathBuf)>, Vec<Folder>, bool);

impl Walker<'_, '_> {
    /// Reads one depth level. Results are sorted so the outcome does not depend on threads.
    fn level(&self, level: &[Folder], deadline: Instant) -> Level {
        let threads = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(8)
            .min(level.len());
        let next = AtomicUsize::new(0);
        let expired = AtomicBool::new(false);
        let work = || {
            let mut found = Vec::new();
            let mut children = Vec::new();
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(folder) = level.get(index) else {
                    break;
                };
                if Instant::now() >= deadline {
                    expired.store(true, Ordering::Relaxed);
                    break;
                }
                self.read(folder, &mut found, &mut children);
            }
            (found, children)
        };
        let parts: Vec<_> = if threads <= 1 {
            vec![work()]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
                handles
                    .into_iter()
                    .filter_map(|handle| handle.join().ok())
                    .collect()
            })
        };
        let mut found = Vec::new();
        let mut children = Vec::new();
        for (f, c) in parts {
            found.extend(f);
            children.extend(c);
        }
        found.sort();
        children.sort_by(|a, b| a.path.cmp(&b.path));
        (found, children, !expired.load(Ordering::Relaxed))
    }

    fn read(
        &self,
        folder: &Folder,
        found: &mut Vec<(PathBuf, PathBuf)>,
        children: &mut Vec<Folder>,
    ) {
        let Ok(entries) = fs::read_dir(&folder.path) else {
            return;
        };
        let (found_before, children_before) = (found.len(), children.len());
        let under_home = self.home == Some(folder.path.as_path());
        let folders_match = self.folders_match(&folder.path);
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !folder.top && MARKERS.iter().any(|marker| name == OsStr::new(marker)) {
                found.truncate(found_before);
                children.truncate(children_before);
                return;
            }
            let Some(text) = name.to_str() else {
                continue;
            };
            if folders_match && same_name(text, self.link.name()) {
                found.push((entry.path(), folder.root.clone()));
            }
            // A symlink or junction is never followed: it may loop or leave the project.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !self.skipped(text, under_home)
            {
                children.push(Folder {
                    path: entry.path(),
                    root: folder.root.clone(),
                    top: false,
                });
            }
        }
    }

    fn skipped(&self, name: &str, under_home: bool) -> bool {
        let named = |list: &[&str]| list.contains(&name);
        // Hidden folders hold tool state, unless the link itself names one.
        (name.starts_with('.') && !self.link.folders().iter().any(|part| same_name(part, name)))
            || name.starts_with('$')
            || named(SKIPPED)
            || under_home && named(HOME_SKIPPED)
    }

    /// The folder ends with the link's own folders, such as `out/` for `out/a.png`.
    fn folders_match(&self, folder: &Path) -> bool {
        let mut names = folder.components().rev().map(|c| c.as_os_str().to_str());
        self.link.folders().iter().rev().all(|part| {
            names
                .next()
                .flatten()
                .is_some_and(|name| same_name(name, part))
        })
    }
}
