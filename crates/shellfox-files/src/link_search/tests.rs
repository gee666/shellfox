use super::{walk::Budget, *};
use crate::test_support::TempDir;
use std::{fs, time::Duration};

/// A fixture tree that is also the home folder, so the root search stops at it
/// instead of reaching this repository's own `.git`.
struct Tree(TempDir);

impl Tree {
    fn new(files: &[&str]) -> Self {
        let tree = Self(TempDir::new());
        for file in files {
            let path = tree.path(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        tree
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn text(&self, relative: &str) -> String {
        normalize(&self.path(relative)).to_str().unwrap().to_owned()
    }

    fn query(&self, link: &str, cwd: &str, context: &[&str]) -> LinkQuery {
        LinkQuery {
            path: link.into(),
            directories: vec![self.text(cwd)],
            remembered: Vec::new(),
            context: context.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    fn resolve(&self, link: &str, cwd: &str, context: &[&str]) -> LinkResolution {
        resolve(
            &self.query(link, cwd, context),
            Some(&self.0.path),
            Budget::DEFAULT,
        )
    }

    fn found(&self, relative: &str) -> LinkResolution {
        LinkResolution::Found {
            path: self.text(relative),
        }
    }
}

#[test]
fn the_tab_directory_wins_over_any_other_match() {
    let tree = Tree::new(&["project/.git/HEAD", "project/a.png", "project/out/a.png"]);
    assert_eq!(
        tree.resolve("a.png", "project", &["Directory: out/"]),
        tree.found("project/a.png")
    );
}

#[test]
fn a_folder_named_near_the_link_resolves_it() {
    let tree = Tree::new(&["project/.git/HEAD", "elsewhere/render/b.png"]);
    let absolute = format!("Directory: {}/,", tree.text("elsewhere/render"));
    assert_eq!(
        tree.resolve("b.png", "project", &["files: a.mp3, b.png", &absolute]),
        tree.found("elsewhere/render/b.png")
    );
    assert_eq!(
        tree.resolve(
            "b.png",
            "project",
            &["files: b.png", "Saved to ../elsewhere/render/"]
        ),
        tree.found("elsewhere/render/b.png")
    );
}

#[test]
fn a_mentioned_file_path_names_its_folder() {
    let tree = Tree::new(&["project/media/clips/a.mp3", "project/media/clips/b.mp3"]);
    assert_eq!(
        tree.resolve("b.mp3", "project", &["wrote media/clips/a.mp3:3 and b.mp3"]),
        tree.found("project/media/clips/b.mp3")
    );
}

#[test]
fn folders_of_earlier_links_resolve_later_ones_without_a_search() {
    let tree = Tree::new(&[
        "project/x",
        "out/render/a.png",
        "out/render/b.png",
        "out/c/d.png",
    ]);
    let memory = LinkMemory::new();
    let query = tree.query("render/a.png", "project", &[]);
    memory.record(&query, &tree.found("out/render/a.png"));
    assert_eq!(
        memory.folders(),
        [tree.text("out/render"), tree.text("out")]
    );
    memory.record(
        &tree.query("d.png", "project", &[]),
        &tree.found("out/c/d.png"),
    );
    assert_eq!(memory.folders()[0], tree.text("out/c"));
    let mut later = tree.query("b.png", "project", &[]);
    later.remembered = memory.folders();
    // An empty budget proves no search ran.
    let none = Budget {
        time: Duration::ZERO,
        folders: 0,
        matches: 0,
    };
    assert_eq!(resolve(&later, None, none), tree.found("out/render/b.png"));
    // The tab's own folder is tried first anyway, so it is not kept.
    memory.record(&tree.query("x", "project", &[]), &tree.found("project/x"));
    assert!(!memory.folders().contains(&tree.text("project")));
    // A picked match is sent as an absolute path; only its own folder is kept.
    let picked = tree.text("out/c/d.png");
    memory.record(
        &tree.query(&picked, "project", &[]),
        &tree.found("out/c/d.png"),
    );
    assert_eq!(memory.folders().len(), 3);
}

#[test]
fn the_home_folder_is_tried_after_mentioned_folders() {
    let tree = Tree::new(&["notes/todo.md", "project/x"]);
    assert_eq!(
        tree.resolve("notes/todo.md", "project", &[]),
        tree.found("notes/todo.md")
    );
}

#[test]
fn a_unique_file_below_the_repository_root_is_found_from_a_subfolder() {
    let tree = Tree::new(&[
        "repo/.git/HEAD",
        "repo/app/src/x.rs",
        "repo/assets/deep/pic.png",
    ]);
    assert_eq!(
        tree.resolve("pic.png", "repo/app/src", &[]),
        tree.found("repo/assets/deep/pic.png")
    );
    assert_eq!(
        tree.resolve("./deep/pic.png", "repo/app", &[]),
        tree.found("repo/assets/deep/pic.png")
    );
}

#[test]
fn duplicates_are_told_apart_by_the_folder_names_in_the_text() {
    let tree = Tree::new(&["repo/run1/output/a.wav", "repo/run2/output/a.wav"]);
    assert_eq!(
        tree.resolve("a.wav", "repo", &["Rendered run2 into output: a.wav"]),
        tree.found("repo/run2/output/a.wav")
    );
    assert_eq!(
        tree.resolve("a.wav", "repo", &["Rendered a.wav"]),
        LinkResolution::Choices {
            paths: vec![
                tree.text("repo/run1/output/a.wav"),
                tree.text("repo/run2/output/a.wav")
            ]
        }
    );
}

#[test]
fn dependency_cache_hidden_and_environment_folders_are_not_searched() {
    let tree = Tree::new(&[
        "repo/.git/HEAD",
        "repo/node_modules/pkg/a.js",
        "repo/.cache/a.js",
        "repo/venv/pyvenv.cfg",
        "repo/venv/lib/a.js",
        "repo/target/CACHEDIR.TAG",
        "repo/target/debug/a.js",
        "repo/src/b.js",
    ]);
    assert_eq!(
        tree.resolve("a.js", "repo/src", &[]),
        LinkResolution::Missing
    );
    assert_eq!(
        tree.resolve(".cache/a.js", "repo/src", &[]),
        tree.found("repo/.cache/a.js")
    );
}

#[test]
fn an_exhausted_search_offers_its_matches_instead_of_opening_one() {
    let tree = Tree::new(&["repo/a/x.txt", "repo/b/c/d/e.txt"]);
    let link = LinkPath::parse("x.txt").unwrap();
    let budget = Budget {
        time: Duration::from_secs(5),
        folders: 3,
        matches: 64,
    };
    let search = walk::search(&[tree.path("repo")], &link, None, budget);
    assert!(!search.complete);
    assert_eq!(
        evidence::Evidence::read(&[]).choose(&link, search),
        LinkResolution::Choices {
            paths: vec![tree.text("repo/a/x.txt")]
        }
    );
}

#[test]
fn the_search_never_climbs_to_the_home_or_filesystem_root() {
    let tree = Tree::new(&["home/.git/HEAD", "home/proj/x"]);
    let home = tree.path("home");
    let roots = walk::roots(&[tree.path("home/proj")], Some(&home));
    assert_eq!(roots, [tree.path("home/proj")]);
    let top = PathBuf::from(std::path::MAIN_SEPARATOR_STR);
    assert!(walk::roots(&[top], None).is_empty());
}

#[test]
fn absolute_and_home_links_are_checked_but_not_searched() {
    let tree = Tree::new(&["a.txt", "project/b.txt", "project/deep/c.txt"]);
    assert_eq!(tree.resolve("~/a.txt", "project", &[]), tree.found("a.txt"));
    let absolute = tree.text("project/b.txt");
    assert_eq!(
        tree.resolve(&absolute, "project", &[]),
        tree.found("project/b.txt")
    );
    let missing = tree.text("project/c.txt");
    assert_eq!(
        tree.resolve(&missing, "project", &[]),
        LinkResolution::Missing
    );
}

#[test]
fn root_bound_capabilities_cannot_search() {
    let tree = Tree::new(&["a.txt"]);
    let service = FileService::approved_root(&tree.0.path, crate::Access::ReadOnly).unwrap();
    let query = LinkQuery {
        path: "a.txt".into(),
        directories: vec![],
        remembered: vec![],
        context: vec![],
    };
    assert!(service.resolve_link(&query).is_err());
}
