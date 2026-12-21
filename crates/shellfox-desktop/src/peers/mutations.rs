//! Original-origin peer mutations; UI changes never pull a user back from another source.
use super::*;
impl Root {
    /// Adds a tab to the selected session, as a subtab of `parent` when given.
    pub(super) fn add_peer_tab(
        &mut self,
        parent: Option<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (cycle, api) = match self.selected_peer_api() {
            Ok(value) => value,
            Err(error) => {
                self.notifications.error(error.to_string());
                return;
            }
        };
        if self.peer_ui.pending.contains(&cycle.peer) {
            return;
        }
        let state = &self.peers.peers[&cycle.peer];
        let Some(session) = state.selected_session else {
            return;
        };
        // A host that predates subtabs rejects the field.
        let parent_id = parent.filter(|_| state.parents.is_some());
        let session_id = session;
        let source_epoch = self.source_selection_epoch();
        let navigation = self
            .peer_ui
            .navigation
            .get(&cycle.peer)
            .copied()
            .unwrap_or(0);
        self.peer_ui.pending.insert(cycle.peer.clone());
        cx.spawn_in(window, async move |root, cx| {
            let result = async {
                let before = api.binding().v1_snapshot().await?;
                api.call(
                    shellfox_protocol::AddTab {
                        session_id,
                        title: None,
                        profile_id: None,
                        cwd: None,
                        parent_id,
                    },
                    |_| (),
                )
                .await
                .map_err(|error| anyhow::anyhow!(error.message))?;
                let old: HashSet<_> = before
                    .sessions
                    .iter()
                    .flat_map(|session| session.tabs.iter().map(|tab| tab.id))
                    .collect();
                let catalog = api.catalog().await?;
                let tab = catalog
                    .snapshot
                    .sessions
                    .iter()
                    .find(|value| value.id == session)
                    .and_then(|value| value.tabs.iter().find(|tab| !old.contains(&tab.id)))
                    .map(|tab| tab.id);
                anyhow::Ok((tab, catalog))
            }
            .await;
            let _ = root.update_in(cx, |root, _window, cx| {
                if !root.peers.current(&cycle) {
                    return;
                }
                root.peer_ui.pending.remove(&cycle.peer);
                match result {
                    Ok((tab, catalog)) => {
                        root.peers.catalog(&cycle, catalog);
                        if root.source_selection_epoch() == source_epoch
                            && root
                                .peer_ui
                                .navigation
                                .get(&cycle.peer)
                                .copied()
                                .unwrap_or(0)
                                == navigation
                            && !root.is_local_source()
                            && let Err(error) = root.peers.select(&cycle, session, tab)
                        {
                            root.notifications.error(error.to_string());
                        }
                    }
                    Err(error) => root
                        .notifications
                        .error(format!("Remote tab creation failed: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
