use super::*;
use crate::{
    chrome::Condition,
    options::{Mode, Options},
};

impl Root {
    pub fn open(
        options: Options,
        initial: crate::window_manager::InitialSelection,
        native: Result<
            crate::accessibility::NativeAccessibility,
            crate::accessibility::SemanticError,
        >,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut root = Self {
            host: None,
            pending_boot: None,
            snapshot: None,
            workspace: crate::workspace::WorkspaceState::new(initial),
            tabs: Default::default(),
            subtabs: Default::default(),
            sidebar: crate::sidebar::SidebarUi::new(cx),
            files: crate::files::FilesArea::new(&options.run_dir),
            settings: Default::default(),
            dialogs: crate::dialogs::DialogState::new(cx),
            peers: crate::peers::source::PeerSources::default(),
            peer_ui: crate::peers::PeerUi::default(),
            close: close::CloseState::new(cx),
            semantics: semantics::Semantics::new(crate::desktop_windows::caption(cx).into()),
            power: power::PowerUi::default(),
            resource_guard: Default::default(),
            update_ui: Default::default(),
            window_tracker: None,
            fixture: None,
            run_dir: options.run_dir,
            startup_failed: false,
            guard_error: None,
            notifications: Default::default(),
            layout_focus: cx.focus_handle(),
            watches: Vec::new(),
            panes: panes::Panes::new(cx),
        };
        root.sidebar.visibility.trace = options.ui_acceptance;
        if let Some(report) = crate::crash_notice::take(cx) {
            root.notifications.sticky(report);
        }
        root.hold_app_conditions(cx);
        match native {
            Ok(provider) => root.semantics.native = Some(provider),
            Err(error) => {
                root.fail_startup(
                    Condition::Accessibility,
                    format!("Native accessibility attachment failed: {error}"),
                );
                return root;
            }
        }
        root.watches.extend(root.watch_updates(window, cx));
        root.watches.extend(root.watch_semantics(window, cx));
        if options.mode == Mode::Fixture {
            match TerminalView::open(Mode::Fixture, &root.run_dir, window, cx) {
                Ok(view) => root.fixture = Some(view),
                Err(error) => root.fail_startup(Condition::Startup, error.message),
            }
            return root;
        }
        // GPUI dispatches unfocused keys at its own root, above our capture handler.
        root.layout_focus.focus(window);
        cx.on_focus_lost(window, |root, window, _| root.layout_focus.focus(window))
            .detach();
        let Some(config) = options.endpoint else {
            root.fail_startup(
                Condition::Startup,
                "The shared host requires --helper PATH and --helper-sha256 TRUSTED_DIGEST.".into(),
            );
            return root;
        };
        if config.data_dir != options.data_dir {
            root.fail_startup(
                Condition::Startup,
                "Endpoint and workspace data directories must match.".into(),
            );
            return root;
        }
        root.pending_boot = Some(config);
        root
    }
    /// This window will not get a host; the user must know why.
    fn fail_startup(&mut self, condition: Condition, message: String) {
        self.startup_failed = true;
        self.notifications.raise(condition, message);
    }
    pub(crate) fn start_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self;
        let Some(_config) = root.pending_boot.take() else {
            return;
        };
        match crate::app_host::adapter::get(cx).ok_or_else(|| anyhow::anyhow!("The exact prestarted application owner is not installed; Root will not start another Host")) {
            Ok(app_host) => {
                root.close.app_host = Some(app_host.clone());
                cx.spawn_in(window, async move |root, cx| {
                    let ready = app_host.open_window().await;
                    let catalog = match &ready {
                        Ok(window) => window.client.terminal_profiles().await,
                        Err(_) => Err(anyhow::anyhow!("Owner catalog is unavailable before a window client is ready")),
                    };
                    let _ = root.update_in(cx, |root, window, cx| {
                        match ready {
                            Ok(registered) => {
                                if !app_host.is_window_available(registered.id).unwrap_or(false) {
                                    root.startup_failed = true;
                                    root.notifications.error(
                                        "Application close superseded this window startup.".into(),
                                    );
                                    cx.notify();
                                    return;
                                }
                                root.close.window_id = Some(registered.id);
                                let client = registered.client;
                                let panel =
                                    crate::settings::SettingsPanel::new(client.clone(), window, cx);
                                match crate::device_prefs::get(cx).and_then(|store| panel.update(cx, |panel, cx| panel.install_device_colors(store, cx))) {
                                    Ok(()) => {}
                                    Err(error) => root.notifications.error(format!("Device color storage unavailable: {error}")),
                                }
                                cx.subscribe_in(&panel, window, |root, _, event, window, cx| {
                                    match event {
                                        crate::settings::SettingsEvent::Saved(settings) => {
                                            root.notifications.release(&Condition::Settings);
                                            let size = settings.history_page_size as usize;
                                            root.apply_history_page_size(size);
                                            root.apply_resource_guard(settings.resource_guard.enabled, window, cx);
                                            root.refresh_snapshot(window, cx);
                                            root.refresh_catalog(window, cx);
                                        }
                                        crate::settings::SettingsEvent::BackgroundSaveFailed(error) => {
                                            root.raise_operation_failure(Condition::Settings, "Settings were not saved", error, cx);
                                        }
                                        crate::settings::SettingsEvent::CloseRequested => {
                                            root.hide_settings(cx);
                                            root.focus_selected(window, cx);
                                            cx.notify();
                                        }
                                    }
                                })
                                .detach();
                                root.settings.panel = Some(panel);
                                crate::launch_runtime::install(cx);
                                root.watch_tab_activity(client.clone(), window, cx);
                                root.watch_terminal_control(window, cx);
                                let workspace = root.watch_workspace(client.clone(), window, cx);
                                let power = root.watch_power(client.clone(), window, cx);
                                let peers = root.watch_peer_inventory(client.clone(), window, cx);
                                root.watches.extend([workspace, power, peers]);
                                crate::update::view::read_initial_preference(client.clone(), cx);
                                root.host = Some(client);
                                root.refresh_snapshot(window, cx);
                            }
                            Err(error) => {
                                root.fail_startup(
                                    Condition::Startup,
                                    format!("Host startup failed: {error:#}"),
                                )
                            }
                        }
                        root.accept_catalog(catalog, cx);
                    });
                })
                .detach();
            }
            Err(error) => root.fail_startup(Condition::Startup, format!("Host startup failed: {error:#}")),
        }
    }
}
