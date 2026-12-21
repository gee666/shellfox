use super::*;
use crate::assets::{icon_button, tooltip};
use anyhow::{Result, anyhow, ensure};
use metadata::PeerApi;
impl Root {
    pub(crate) fn selected_peer_api(&self) -> Result<(source::PeerCycle, PeerApi)> {
        ensure!(
            !self.peer_ui.frozen,
            "Peer operations are frozen for window close."
        );
        let (peer, state) = self
            .peers
            .selected_peer()
            .ok_or_else(|| anyhow!("No peer source is selected."))?;
        let cycle = source::PeerCycle {
            peer: peer.clone(),
            generation: state.cycle,
        };
        let api = self.peer_api(&cycle)?;
        Ok((cycle, api))
    }
    pub(crate) fn ensure_peer_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.peer_ui.v1_failed = None;
        self.open_v1_terminal(window, cx);
    }

    pub(crate) fn peer_workspace(
        &self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((peer, state)) = self.peers.selected_peer() else {
            return self.with_peer_files(div(), palette, window, cx);
        };
        let cycle = source::PeerCycle {
            peer: peer.clone(),
            generation: state.cycle,
        };
        if state.phase != source::Phase::Connected {
            let connection = self.peer_connection_panel(peer, state, palette, cx);
            return self.with_peer_files(connection, palette, window, cx);
        }
        let mut pane = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0();
        let files_available = self.peer_api(&cycle).is_ok();
        let model = self.peer_strip_model();
        let visible_selected = model.as_ref().and_then(|model| model.selected);
        if let Some(model) = &model {
            pane = pane.child(self.peer_tab_strip(model, files_available, palette, cx));
        } else if files_available {
            pane = pane.child(
                div()
                    .h(px(30.))
                    .flex()
                    .justify_end()
                    .border_b_1()
                    .border_color(palette.border)
                    .child(self.render_files_toggle(true, palette, cx)),
            );
        }
        if let Some(tab) = visible_selected {
            let key = (peer.clone(), tab);
            if let Some(view) = self.peer_ui.v1_views.get(&key) {
                pane = pane.child(view.clone());
            } else if self.peer_ui.v1_failed.as_ref() == Some(&key) {
                pane = pane.child(
                    crate::chrome::pane_notice(palette).flex_1().child(
                        crate::chrome::pane_action("peer-retry-terminal", "Reconnect", palette)
                            .on_click(cx.listener(|root, _, window, cx| {
                                root.ensure_peer_terminal(window, cx)
                            })),
                    ),
                );
            } else {
                pane = pane.child(crate::renderer::terminal_loading(palette.accent));
            }
        }
        let pane = pane.children(self.peer_close_confirmation(palette, cx));
        self.with_peer_files(pane, palette, window, cx)
    }

    /// Files toggle and terminal folder at the end of the peer strip.
    pub(super) fn peer_strip_tools(
        &self,
        model: &crate::subtabs::TreeModel,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .child(self.render_files_toggle(true, palette, cx))
            .when(model.selected.is_some(), |tools| {
                tools.child(
                    self.workspace_button(
                        "workspace/peer/terminal-folder",
                        "Open terminal folder",
                        icon_button("peer-terminal-folder", "folder-terminal", palette)
                            .tab_index(0)
                            .tooltip(tooltip("Open terminal folder", palette))
                            .on_click(
                                cx.listener(|root, _, _, cx| root.open_peer_terminal_folder(cx)),
                            ),
                    ),
                )
            })
    }
}
