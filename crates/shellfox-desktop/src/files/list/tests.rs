use super::*;

#[test]
fn refresh_hides_the_tree_through_loading_and_retry() {
    let failure = ListingError {
        message: "Folder unavailable".into(),
        retry: Some("/folder".into()),
    };
    assert!(matches!(ListingView::new(true, None), ListingView::Loading));
    assert!(matches!(
        ListingView::new(true, Some(&failure)),
        ListingView::Loading
    ));
    assert!(matches!(
        ListingView::new(false, Some(&failure)),
        ListingView::Retry {
            message: "Folder unavailable",
            path: "/folder"
        }
    ));
    assert!(matches!(
        ListingView::new(false, Some(&ListingError::message("Source retired"))),
        ListingView::Rows {
            message: Some("Source retired")
        }
    ));
}

#[test]
fn initial_folder_prefers_the_start_directory_and_defaults_to_its_scope() {
    assert_eq!(initial_folder(Some("/work".into()), false), "/work");
    assert_eq!(initial_folder(Some("/work".into()), true), "/work");
    assert_eq!(initial_folder(None, true), ".");
    assert_eq!(initial_folder(None, false), "~");
}
