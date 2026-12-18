use crate::{root::Root, terminal::FileLinkClick};
use gpui::{AnyWindowHandle, Context, Window};
use shellfox_core::{SessionId, TabId};
use shellfox_protocol::AuthenticatedPeerId;
use std::path::Path;

#[derive(Clone, Copy)]
pub(crate) struct SourcePosition {
    pub line: usize,
    pub column: Option<usize>,
    pub window: AnyWindowHandle,
}

#[derive(Clone, Copy)]
pub(crate) enum LinkOrigin {
    Local(u64),
    Peer {
        tab: TabId,
        navigation: u64,
        source: u64,
    },
}

/// What finding a relative link needs when the tab's own folder does not hold it:
/// the link as printed and the text around it. See docs/files-api.md.
#[derive(Clone)]
pub(crate) struct LinkLookup {
    pub path: String,
    pub context: Vec<String>,
    /// Local and WSL backends start from these; a peer host uses the tab's own.
    pub directories: Vec<String>,
    pub peer_tab: Option<(SessionId, TabId)>,
}

impl LinkOrigin {
    pub(super) fn matches_peer(
        self,
        current_source: u64,
        current_tab: Option<TabId>,
        current_navigation: Option<u64>,
    ) -> bool {
        matches!(self, Self::Peer { tab, navigation, source }
            if current_source == source && current_tab == Some(tab) && current_navigation == Some(navigation))
    }
}

/// A link that names a place relative to the shell, rather than an absolute or home path.
fn relative(path: &str) -> bool {
    !(Path::new(path).is_absolute()
        || path.starts_with(['/', '\\', '~'])
        || path.as_bytes().get(1) == Some(&b':'))
}

impl Root {
    pub(crate) fn link_is_current(&self, origin: LinkOrigin) -> bool {
        if self.settings.open {
            return false;
        }
        match origin {
            LinkOrigin::Local(epoch) => {
                self.is_local_source() && self.workspace.navigation.epoch() == epoch
            }
            LinkOrigin::Peer { .. } => self.peers.selected_peer().is_some_and(|(peer, state)| {
                origin.matches_peer(
                    self.source_selection_epoch(),
                    state.selected_tab,
                    self.peer_ui.navigation.get(peer).copied(),
                )
            }),
        }
    }

    /// The same link's origin in the current view, if that view still shows its tab.
    fn renewed_origin(&self, origin: LinkOrigin) -> Option<LinkOrigin> {
        match origin {
            LinkOrigin::Local(_) => self
                .is_local_source()
                .then(|| LinkOrigin::Local(self.workspace.navigation.epoch())),
            LinkOrigin::Peer { tab, .. } => self.peers.selected_peer().and_then(|(peer, state)| {
                (state.selected_tab == Some(tab)).then_some(())?;
                Some(LinkOrigin::Peer {
                    tab,
                    navigation: *self.peer_ui.navigation.get(peer)?,
                    source: self.source_selection_epoch(),
                })
            }),
        }
    }

    /// Looks up an unopenable link again, as if it were clicked in the current view.
    pub(crate) fn retry_file_link(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self
            .files
            .panel
            .as_ref()
            .and_then(|f| f.link_error.as_ref())
        else {
            return;
        };
        let (path, position, lookup) = (link.path.clone(), link.position, link.lookup.clone());
        if let Some(origin) = self.renewed_origin(link.origin) {
            self.navigate_link(
                path,
                lookup,
                super::list::Navigation::TerminalLink(origin, position),
                cx,
            );
        }
    }

    /// Opens one of the files that matched an ambiguous link. It goes through the
    /// resolver, which remembers its folder for the next link.
    pub(crate) fn open_link_choice(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(link) = self
            .files
            .panel
            .as_ref()
            .and_then(|f| f.link_error.as_ref())
        else {
            return;
        };
        let position = link.position;
        let lookup = LinkLookup {
            path: path.clone(),
            context: Vec::new(),
            directories: Vec::new(),
            peer_tab: link.lookup.as_ref().and_then(|lookup| lookup.peer_tab),
        };
        if let Some(origin) = self.renewed_origin(link.origin) {
            self.navigate_link(
                path,
                Some(lookup),
                super::list::Navigation::TerminalLink(origin, position),
                cx,
            );
        }
    }

    pub(crate) fn copy_link_error_path(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = self
            .files
            .panel
            .as_ref()
            .and_then(|f| f.link_error.as_ref())
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.path.clone()));
            self.notify_info(cx, "Path copied");
        }
    }

    pub(crate) fn open_terminal_file_link(
        &mut self,
        id: TabId,
        click: &FileLinkClick,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.open || !self.is_local_source() || self.selected_tab() != Some(id) {
            return;
        }
        let Some((backend, stored_directory)) = self.selected_document_backend(cx) else {
            return;
        };
        let target = &click.link;
        let live_directory = self
            .tabs
            .views
            .get(&id)
            .and_then(|view| view.read(cx).working_directory());
        let (path, directories) = if let Some(scope) = backend.wsl_scope() {
            match scope.guest_from(&target.path, live_directory.as_deref()) {
                Ok(path) => {
                    let live = live_directory.and_then(|cwd| scope.guest(&cwd).ok());
                    (path, vec![live, Some(scope.guest_cwd().to_owned())])
                }
                Err(error) => {
                    self.notifications.error(error.to_string());
                    cx.notify();
                    return;
                }
            }
        } else if Path::new(&target.path).is_absolute()
            || target.path.starts_with("~/")
            || target.path.starts_with("~\\")
        {
            (target.path.clone(), Vec::new())
        } else {
            let Some(cwd) = live_directory.clone().or(stored_directory.clone()) else {
                return;
            };
            let Some(path) = Path::new(&cwd)
                .join(&target.path)
                .to_str()
                .map(str::to_owned)
            else {
                return;
            };
            (path, vec![live_directory, stored_directory])
        };
        let lookup = relative(&target.path).then(|| LinkLookup {
            path: target.path.clone(),
            context: click.context.clone(),
            directories: dedup(directories),
            peer_tab: None,
        });
        self.select_file_scope(backend, cx);
        let position = target.line.map(|line| SourcePosition {
            line,
            column: target.column,
            window: window.window_handle(),
        });
        self.navigate_link(
            path,
            lookup,
            super::list::Navigation::TerminalLink(
                LinkOrigin::Local(self.workspace.navigation.epoch()),
                position,
            ),
            cx,
        );
    }

    pub(crate) fn open_peer_terminal_file_link(
        &mut self,
        peer: &AuthenticatedPeerId,
        tab: TabId,
        click: &FileLinkClick,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .peers
            .selected_peer()
            .filter(|(selected, _)| *selected == peer)
            .and_then(|(_, state)| state.selected_session)
        else {
            return;
        };
        let Some(&navigation) = self.peer_ui.navigation.get(peer) else {
            return;
        };
        let origin = LinkOrigin::Peer {
            tab,
            navigation,
            source: self.source_selection_epoch(),
        };
        if !self.link_is_current(origin) {
            return;
        }
        let Ok((backend, cwd)) = self.peer_file_backend() else {
            return;
        };
        let target = &click.link;
        let path = if let Some(scope) = backend.wsl_scope() {
            match scope.guest(&target.path) {
                Ok(path) => path,
                Err(error) => {
                    self.notifications.error(error.to_string());
                    cx.notify();
                    return;
                }
            }
        } else if target.path.starts_with(['/', '\\'])
            || target.path.starts_with("~/")
            || target.path.as_bytes().get(1) == Some(&b':')
        {
            target.path.clone()
        } else {
            let Some(cwd) = cwd else {
                return;
            };
            let sep = if cwd.contains('\\') { '\\' } else { '/' };
            format!("{}{sep}{}", cwd.trim_end_matches(['/', '\\']), target.path)
        };
        let lookup = relative(&target.path).then(|| LinkLookup {
            path: target.path.clone(),
            context: click.context.clone(),
            directories: Vec::new(),
            peer_tab: Some((session, tab)),
        });
        self.select_file_scope(backend, cx);
        let position = target.line.map(|line| SourcePosition {
            line,
            column: target.column,
            window: window.window_handle(),
        });
        self.navigate_link(
            path,
            lookup,
            super::list::Navigation::TerminalLink(origin, position),
            cx,
        );
    }
}

fn dedup(directories: Vec<Option<String>>) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    for directory in directories.into_iter().flatten() {
        if !unique.contains(&directory) {
            unique.push(directory);
        }
    }
    unique
}
