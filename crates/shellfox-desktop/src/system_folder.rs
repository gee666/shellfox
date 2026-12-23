//! Shows a folder in the system file manager.
//!
//! Folders do not go through `cx.open_url`: the Linux desktop portal refuses `file://`
//! URLs, and gpui drops that refusal, so the click would silently do nothing.
use crate::root::Root;
use gpui::Context;
use shellfox_service::system::{NativeSystemOpener, SystemOpenTarget, SystemOpener};
use std::path::PathBuf;

impl Root {
    /// `resolve` runs on a background thread and returns the folder to open.
    pub(crate) fn open_system_folder(
        &mut self,
        resolve: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_executor().spawn(async move {
            open(
                &NativeSystemOpener {
                    interactive_session: true,
                },
                resolve()?,
            )
        });
        cx.spawn(async move |root, cx| {
            if let Err(message) = task.await {
                let _ = root.update(cx, |root, cx| {
                    root.notifications.error(message);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

fn open(opener: &dyn SystemOpener, folder: PathBuf) -> Result<(), String> {
    opener
        .open(SystemOpenTarget::Directory(folder))
        .map_err(|error| format!("The folder could not be opened: {}", error.message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shellfox_service::system::SystemResult;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<SystemOpenTarget>>);
    impl SystemOpener for Recorder {
        fn open(&self, target: SystemOpenTarget) -> SystemResult<()> {
            self.0.lock().unwrap().push(target);
            Ok(())
        }
    }

    #[test]
    fn folder_is_opened_as_a_native_path() {
        let recorder = Recorder::default();
        let folder = PathBuf::from("/tmp/with space #1");
        open(&recorder, folder.clone()).unwrap();
        assert_eq!(
            *recorder.0.lock().unwrap(),
            [SystemOpenTarget::Directory(folder)]
        );
    }

    #[test]
    fn refused_folder_is_reported() {
        let unavailable = NativeSystemOpener {
            interactive_session: false,
        };
        let message = open(&unavailable, PathBuf::from("/tmp")).unwrap_err();
        assert!(message.starts_with("The folder could not be opened: "));
    }
}
