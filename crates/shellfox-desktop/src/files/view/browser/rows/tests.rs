use super::*;
#[test]
fn filter_only_limits_the_current_level() {
    assert!(matches_filter(0, "Über.rs", "über"));
    assert!(!matches_filter(0, "src", "rs"));
    assert!(matches_filter(1, "src", "rs"));
    assert!(matches_filter(0, "src", ""));
}
#[test]
fn entry_kind_takes_priority_over_extension() {
    assert_eq!(entry_icon(EntryKind::Directory, "demo.ts"), "folder");
    assert_eq!(entry_icon(EntryKind::Symlink, "test.png"), "shortcut");
    assert_eq!(entry_icon(EntryKind::File, "photo.JPG"), "picture");
}
