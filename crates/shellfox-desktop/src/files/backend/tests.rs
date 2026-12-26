use super::*;
use shellfox_files::Access;
use std::{fs, path::Path};

#[test]
fn typed_file_reveals_parent_and_missing_path_is_not_created_by_lookup() {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .canonicalize()
        .unwrap();
    let owned = tempfile::tempdir_in(tmp.to_str().unwrap().trim_start_matches("\\\\?\\")).unwrap();
    let root = owned.path().join("project");
    fs::create_dir(&root).unwrap();
    let file = root.join("reports.txt");
    fs::write(&file, "Report\n").unwrap();
    let service = Arc::new(FileService::approved_root(&root, Access::ReadWrite).unwrap());
    let backend = EditorBackend::new(service).unwrap();
    let local = LocalDocumentBackend {
        service: backend.capability(),
        session: backend.session(),
    };
    assert!(matches!(
        local.lookup_path(root.to_str().unwrap()).unwrap(),
        Target::Directory(_)
    ));
    assert!(matches!(local.lookup_path(file.to_str().unwrap()).unwrap(),
        Target::File { parent, path } if Path::new(&parent.path) == root && Path::new(&path) == file));
    let missing = root.join("new/child");
    assert!(
        matches!(local.lookup_path(missing.to_str().unwrap()).unwrap(), Target::Missing(path) if Path::new(&path) == missing)
    );
    assert!(!root.join("new").exists());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let list = runtime
        .block_on(
            DocumentBackend::Local(Arc::new(local)).create_directory(missing.to_str().unwrap()),
        )
        .unwrap();
    assert_eq!(Path::new(&list.path), missing);
    assert!(missing.is_dir());
}

#[test]
fn new_file_is_empty_and_never_replaces_an_existing_entry() {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .canonicalize()
        .unwrap();
    let owned = tempfile::tempdir_in(tmp.to_str().unwrap().trim_start_matches("\\\\?\\")).unwrap();
    let root = owned.path().join("project");
    fs::create_dir(&root).unwrap();
    let service = Arc::new(FileService::approved_root(&root, Access::ReadWrite).unwrap());
    let backend = EditorBackend::new(service).unwrap();
    let backend = DocumentBackend::local(&Arc::new(backend));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let file = root.join("notes.md");
    let created = runtime
        .block_on(backend.create_file(file.to_str().unwrap()))
        .unwrap();
    assert_eq!(Path::new(&created), file);
    assert_eq!(fs::read(&file).unwrap(), b"");
    fs::write(&file, "kept").unwrap();
    let error = runtime
        .block_on(backend.create_file(file.to_str().unwrap()))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "A file already exists at this destination."
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
}

#[test]
fn relative_terminal_links_open_the_file_the_nearby_text_names() {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .canonicalize()
        .unwrap();
    let owned = tempfile::tempdir_in(tmp.to_str().unwrap().trim_start_matches("\\\\?\\")).unwrap();
    // The repository marker keeps the search inside this fixture.
    let root = owned.path().join("project");
    for file in [".git/HEAD", "out/run1/a.wav", "out/run2/a.wav", "docs/b.md"] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    let service = Arc::new(FileService::local_desktop(Access::ReadWrite));
    let backend = DocumentBackend::local(&Arc::new(EditorBackend::new(service).unwrap()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    let lookup = |link: &str, context: &[&str]| {
        let lookup = crate::files::terminal_links::LinkLookup {
            path: link.into(),
            context: context.iter().map(|line| (*line).to_owned()).collect(),
            directories: vec![text(&root)],
            peer_tab: None,
        };
        runtime
            .block_on(backend.lookup_link(&text(&root.join(link)), &lookup))
            .unwrap()
    };
    assert!(matches!(lookup("b.md", &[]),
        Target::File { path, .. } if Path::new(&path) == root.join("docs/b.md")));
    let Target::Choices { searched, paths } = lookup("a.wav", &[]) else {
        panic!("two equal matches are offered");
    };
    assert_eq!(Path::new(&searched), root.join("a.wav"));
    assert_eq!(paths.len(), 2);
    assert!(matches!(lookup("a.wav", &["Rendered run2: a.wav"]),
        Target::File { path, .. } if Path::new(&path) == root.join("out/run2/a.wav")));
    // The folder of the file found above now settles the same link without a choice.
    assert!(matches!(lookup("a.wav", &[]),
        Target::File { path, .. } if Path::new(&path) == root.join("out/run2/a.wav")));
    assert!(matches!(lookup("none.txt", &[]),
        Target::Missing(path) if Path::new(&path) == root.join("none.txt")));
}

#[test]
fn a_large_folder_lists_every_file() {
    let owned = scratch();
    let root = owned.path();
    for index in 0..shellfox_files::LIST_LIMIT + 5 {
        fs::write(root.join(format!("file-{index}")), "").unwrap();
    }
    fs::write(root.join("HANDOFF.md"), "x").unwrap();
    let Target::File { parent, .. } = lookup_local(&root.join("HANDOFF.md")) else {
        panic!("an existing file opens by its path");
    };
    assert!(!parent.truncated);
    assert_eq!(parent.entries.len(), shellfox_files::LIST_LIMIT + 6);
    assert!(
        parent
            .entries
            .iter()
            .any(|entry| entry.name == "HANDOFF.md")
    );
}

/// Unix only: creating this many files takes too long on Windows runners.
#[cfg(unix)]
#[test]
fn a_file_past_the_end_of_its_folder_listing_still_opens_by_path() {
    let owned = scratch();
    let root = owned.path();
    for index in 0..shellfox_files::LIST_MAX {
        fs::write(root.join(format!("a-{index}")), "").unwrap();
    }
    let last = root.join("z-last.md");
    fs::write(&last, "x").unwrap();
    let Target::File { parent, path } = lookup_local(&last) else {
        panic!("an existing file opens by its path");
    };
    assert!(parent.truncated);
    assert!(!parent.entries.iter().any(|entry| entry.name == "z-last.md"));
    assert_eq!(Path::new(&path), last);
    assert!(matches!(
        lookup_local(&root.join("z-absent.md")),
        Target::Missing(_)
    ));
}

fn scratch() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .canonicalize()
        .unwrap();
    tempfile::tempdir_in(tmp.to_str().unwrap().trim_start_matches("\\\\?\\")).unwrap()
}

fn lookup_local(path: &Path) -> Target {
    let service = Arc::new(FileService::local_desktop(Access::ReadWrite));
    let backend = EditorBackend::new(service).unwrap();
    let local = LocalDocumentBackend {
        service: backend.capability(),
        session: backend.session(),
    };
    local.lookup_path(path.to_str().unwrap()).unwrap()
}
