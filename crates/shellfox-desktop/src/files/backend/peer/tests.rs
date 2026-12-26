use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn cancel_abandons_a_chunk_in_flight_at_once() {
    let cancel = EditorCancellation::default();
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = DropFlag(dropped.clone());
    // A chunk request whose peer never answers.
    let chunk = async move {
        let _flag = flag;
        std::future::pending::<Result<()>>().await
    };
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        trigger.cancel();
    });
    let result = tokio::time::timeout(Duration::from_secs(2), until_cancelled(&cancel, chunk))
        .await
        .expect("cancel waited for the chunk");
    assert!(result.is_err());
    assert!(dropped.load(Ordering::SeqCst));
}

#[tokio::test]
async fn an_earlier_cancel_never_starts_the_request() {
    let cancel = EditorCancellation::default();
    cancel.cancel();
    let started = Arc::new(AtomicBool::new(false));
    let seen = started.clone();
    let result = until_cancelled(&cancel, async move {
        seen.store(true, Ordering::SeqCst);
        Ok(())
    })
    .await;
    assert!(result.is_err());
    assert!(!started.load(Ordering::SeqCst));
}

fn page(names: &[&str], truncated: bool) -> FileList {
    FileList {
        path: "/work".into(),
        parent_path: Some("/".into()),
        entries: names
            .iter()
            .map(|name| shellfox_files::FileEntry {
                name: (*name).into(),
                path: format!("/work/{name}"),
                kind: shellfox_files::EntryKind::File,
            })
            .collect(),
        truncated,
    }
}

fn names(list: &FileList) -> Vec<&str> {
    list.entries.iter().map(|e| e.name.as_str()).collect()
}

#[tokio::test]
async fn later_pages_use_the_resolved_folder_and_the_entries_already_read() {
    let asked = Mutex::new(Vec::new());
    let list = collect_pages(".".into(), |path, offset| {
        asked.lock().unwrap().push((path, offset));
        async move {
            Ok(match offset {
                0 => page(&["b", "c"], true),
                // "c" moved up when a file appeared between the pages.
                _ => page(&["c", "a"], false),
            })
        }
    })
    .await
    .unwrap();
    assert_eq!(names(&list), ["a", "b", "c"]);
    assert!(!list.truncated);
    assert_eq!(
        *asked.lock().unwrap(),
        [(".".to_owned(), 0), ("/work".to_owned(), 2)]
    );
}

#[tokio::test]
async fn a_host_without_paging_keeps_its_first_page_but_a_lost_connection_fails() {
    let after_first = |error: fn() -> anyhow::Error| {
        collect_pages("/work".into(), move |_, offset| async move {
            if offset == 0 {
                Ok(page(&["b", "a"], true))
            } else {
                Err(error())
            }
        })
    };
    let list = after_first(|| file_error(wire::ErrorCode::Validation, "Invalid request.".into()))
        .await
        .unwrap();
    assert_eq!(names(&list), ["a", "b"]);
    assert!(list.truncated);
    assert!(after_first(|| anyhow!("connection lost")).await.is_err());
}
