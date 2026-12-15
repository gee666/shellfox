use super::*;

#[test]
fn refresh_hides_stale_rows_through_loading_and_retry_then_shows_the_new_listing() {
    let old = FileList {
        path: "/folder".into(),
        parent_path: Some("/".into()),
        entries: Vec::new(),
        truncated: false,
    };
    let failure = ListingError {
        message: "Folder unavailable".into(),
        retry: Some(old.path.clone()),
    };
    assert!(matches!(
        ListingView::new(true, Some(&old), None),
        ListingView::Loading
    ));
    assert!(matches!(
        ListingView::new(false, Some(&old), Some(&failure)),
        ListingView::Retry {
            message: "Folder unavailable",
            path: "/folder"
        }
    ));
    assert!(matches!(
        ListingView::new(true, Some(&old), Some(&failure)),
        ListingView::Loading
    ));
    let fresh = FileList {
        truncated: true,
        ..old
    };
    assert!(matches!(
        ListingView::new(false, Some(&fresh), None),
        ListingView::Rows { listing: Some(listing), message: None } if listing.truncated
    ));
}

#[test]
fn initial_folder_prefers_the_start_directory_and_defaults_to_its_scope() {
    assert_eq!(initial_folder(Some("/work".into()), false), "/work");
    assert_eq!(initial_folder(Some("/work".into()), true), "/work");
    assert_eq!(initial_folder(None, true), ".");
    assert_eq!(initial_folder(None, false), "~");
}
