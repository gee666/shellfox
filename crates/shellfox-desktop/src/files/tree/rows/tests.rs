use super::*;

fn listing(folder: &str, entries: &[(&str, EntryKind)], truncated: bool) -> FileList {
    FileList {
        path: folder.into(),
        parent_path: None,
        entries: entries
            .iter()
            .map(|(name, kind)| FileEntry {
                name: (*name).into(),
                path: format!("{folder}/{name}"),
                kind: *kind,
            })
            .collect(),
        truncated,
    }
}

fn shown(rows: &[TreeRow]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            TreeRow::Entry { entry, depth, .. } => format!("{depth}:{}", entry.name),
            TreeRow::Note(text) => text.to_string(),
            TreeRow::Failed { error, .. } => format!("failed:{error}"),
        })
        .collect()
}

#[test]
fn rows_follow_open_folders_and_the_filter_only_limits_the_top_level() {
    use EntryKind::{Directory, File};
    let root = listing(
        "/r",
        &[("Über", Directory), ("src", Directory), ("a.rs", File)],
        false,
    );
    let mut branches = Branches::new();
    branches.insert(
        "/r/src".into(),
        (1, Branch::Ready(listing("/r/src", &[("lib", File)], false))),
    );
    branches.insert("/r/Über".into(), (2, Branch::Failed("denied".into())));
    assert_eq!(
        shown(&flatten(&root, &branches, "")),
        ["0:Über", "failed:denied", "0:src", "1:lib", "0:a.rs"]
    );
    assert_eq!(shown(&flatten(&root, &branches, "src")), ["0:src", "1:lib"]);
    assert_eq!(
        shown(&flatten(&root, &branches, "über")),
        ["0:Über", "failed:denied"]
    );
    assert_eq!(
        shown(&flatten(&root, &branches, "zzz")),
        ["No matches in this listing"]
    );
    assert_eq!(
        shown(&flatten(&listing("/e", &[], false), &branches, "")),
        ["Empty folder"]
    );
}

#[test]
fn a_truncated_listing_says_so_above_its_entries() {
    let root = listing("/r", &[("a", EntryKind::File)], true);
    let branches = Branches::new();
    let rows = flatten(&root, &branches, "");
    assert_eq!(
        shown(&rows),
        [
            "Only 1 entries are listed. Enter a path to open others.",
            "0:a"
        ]
    );
    assert_eq!(step(&rows, 0, "home"), Some(1));
}

#[test]
fn movement_skips_rows_without_focus_and_stops_at_the_ends() {
    use EntryKind::{File, Other};
    let root = listing(
        "/r",
        &[("a", File), ("pipe", Other), ("b", File), ("sock", Other)],
        false,
    );
    let branches = Branches::new();
    let rows = flatten(&root, &branches, "");
    assert_eq!(step(&rows, 0, "down"), Some(2));
    assert_eq!(step(&rows, 2, "down"), Some(2));
    assert_eq!(step(&rows, 2, "up"), Some(0));
    assert_eq!(step(&rows, 0, "up"), Some(0));
    assert_eq!(step(&rows, 0, "end"), Some(2));
    assert_eq!(step(&rows, 2, "home"), Some(0));
    assert_eq!(step(&rows, 0, "left"), None);
}

#[test]
fn drawn_rows_cover_the_view_at_every_offset() {
    let (total, height) = (10_000, 600.);
    let end = total as f32 * ROW_HEIGHT;
    for top in [0., 23.9, 24., 5_000., end - height, end * 2.] {
        let drawn = rows_in_view(top, 1_000., total);
        assert!(drawn.len() < 80, "{drawn:?}");
        // Layout clamps an offset past the end.
        let top = top.min(end - height);
        assert!(drawn.start as f32 * ROW_HEIGHT <= top, "{top} {drawn:?}");
        assert!(
            drawn.end as f32 * ROW_HEIGHT >= top + height,
            "{top} {drawn:?}"
        );
    }
    assert_eq!(rows_in_view(0., 1_000., 3), 0..3);
    assert_eq!(rows_in_view(500., 1_000., 0), 0..0);
}
