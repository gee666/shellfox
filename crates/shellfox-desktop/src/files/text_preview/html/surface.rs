use super::{assets::Page, sandbox};
use gpui::{Bounds, Pixels, Window, canvas, prelude::*};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use wry::{NewWindowResponse, PermissionResponse, WebView, WebViewBuilder, dpi};
#[cfg(all(test, windows))]
mod egress_tests;
#[cfg(windows)]
mod windows;

pub(crate) struct Surface {
    // Own only the preview shown in this window. Retained editors don't own native children.
    inner: Rc<RefCell<State>>,
    used: Cell<bool>,
    placed: Cell<bool>,
    #[cfg(windows)]
    profile_parent: std::path::PathBuf,
}

#[derive(Default)]
struct State {
    unavailable: bool,
    creating: bool,
    requested: Option<Document>,
    view: Option<(NativeView, Bounds<Pixels>)>,
}

/// A page and whether its scripts run. Changing either replaces the webview.
#[derive(Clone)]
struct Document {
    page: Arc<Page>,
    scripts: bool,
}

impl Document {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.page, &other.page) && self.scripts == other.scripts
    }
}

struct NativeView {
    view: WebView,
    #[cfg(windows)]
    popup: windows::Popup,
    #[cfg(windows)]
    _profile: tempfile::TempDir,
}

impl NativeView {
    fn resize(&self, bounds: Bounds<Pixels>) -> wry::Result<()> {
        #[cfg(windows)]
        let bounds = self.popup.resize(bounds);
        self.view.set_bounds(rect(bounds))
    }

    fn show(&self) -> wry::Result<()> {
        self.view.set_visible(true)?;
        #[cfg(windows)]
        self.popup.show();
        Ok(())
    }
}

impl Surface {
    pub fn new(run_dir: &std::path::Path) -> Self {
        let _ = run_dir;
        Self {
            inner: Rc::default(),
            used: Cell::default(),
            placed: Cell::default(),
            #[cfg(windows)]
            profile_parent: run_dir.to_owned(),
        }
    }

    pub fn available(&self, window: &Window) -> bool {
        !self.inner.borrow().unavailable
            && HasWindowHandle::window_handle(window)
                .is_ok_and(|handle| supports_embedding(handle.as_raw()))
    }

    /// Root render: the Files pane is placed again below, or its preview goes away.
    pub fn begin_frame(&self) {
        self.placed.set(false);
    }

    pub fn place(&self) {
        self.placed.set(true);
    }

    pub fn end_frame(&self) {
        if !self.placed.get() {
            self.remove();
        }
    }

    /// Files pane render. A cached pane keeps its preview until it renders again.
    pub fn begin_render(&self) {
        self.used.set(false);
    }

    pub fn end_render(&self, covered: bool) {
        if covered || !self.used.get() {
            self.remove();
        }
    }

    fn remove(&self) {
        let mut state = self.inner.borrow_mut();
        state.requested = None;
        state.remove_view();
    }

    pub(super) fn element(&self, page: Arc<Page>, scripts: bool) -> impl IntoElement {
        self.used.set(true);
        let page = Document { page, scripts };
        {
            let mut state = self.inner.borrow_mut();
            if !state.is_current(&page) {
                state.remove_view();
                state.requested = Some(page.clone());
            }
        }
        let weak = Rc::downgrade(&self.inner);
        #[cfg(windows)]
        let profile_parent = self.profile_parent.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if bounds.size.width <= gpui::px(0.) || bounds.size.height <= gpui::px(0.) {
                    if let Some(inner) = weak.upgrade() {
                        inner.borrow_mut().remove_view();
                    }
                    return;
                }
                window.defer(cx, move |window, cx| {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    {
                        let mut state = inner.borrow_mut();
                        if !state.is_current(&page) || state.unavailable || state.creating {
                            return;
                        }
                        if let Some((view, previous)) = &mut state.view {
                            if *previous == bounds || view.resize(bounds).is_ok() {
                                *previous = bounds;
                                return;
                            }
                            state.remove_view();
                        }
                        state.creating = true;
                    }
                    #[cfg(windows)]
                    windows::schedule(
                        window,
                        Rc::downgrade(&inner),
                        bounds,
                        page,
                        profile_parent,
                        cx,
                    );
                    #[cfg(not(windows))]
                    {
                        let result =
                            create(window, bounds, page.clone()).map(|view| NativeView { view });
                        publish(&mut inner.borrow_mut(), bounds, &page, result, cx);
                    }
                });
            },
        )
        .flex_1()
        .min_h_0()
        .w_full()
    }
}

fn supports_embedding(handle: RawWindowHandle) -> bool {
    match handle {
        RawWindowHandle::Win32(_) => cfg!(windows),
        RawWindowHandle::AppKit(_) => cfg!(target_os = "macos"),
        _ => false,
    }
}

impl State {
    fn is_current(&self, page: &Document) -> bool {
        self.requested.as_ref().is_some_and(|old| old.same(page))
    }

    fn remove_view(&mut self) {
        self.view = None;
    }
}

fn publish(
    state: &mut State,
    bounds: Bounds<Pixels>,
    page: &Document,
    result: anyhow::Result<NativeView>,
    cx: &mut gpui::App,
) {
    state.creating = false;
    if !state.is_current(page) {
        cx.refresh_windows();
        return;
    }
    match result.and_then(|view| {
        view.show()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        Ok(view)
    }) {
        Ok(view) => {
            state.view = Some((view, bounds));
            // The owner may have resized while the native controller initialized.
            cx.refresh_windows();
        }
        Err(error) => {
            eprintln!("HTML preview unavailable: {error:#}");
            state.unavailable = true;
            cx.refresh_windows();
        }
    }
}

fn rect(bounds: Bounds<Pixels>) -> wry::Rect {
    wry::Rect {
        position: dpi::LogicalPosition::new(f32::from(bounds.origin.x), f32::from(bounds.origin.y))
            .into(),
        size: dpi::LogicalSize::new(f32::from(bounds.size.width), f32::from(bounds.size.height))
            .into(),
    }
}

fn create(
    window: &impl HasWindowHandle,
    bounds: Bounds<Pixels>,
    Document { page, scripts }: Document,
    #[cfg(windows)] profile: &std::path::Path,
) -> anyhow::Result<WebView> {
    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(profile.to_owned()));
    #[cfg(windows)]
    let builder = WebViewBuilder::new_with_web_context(&mut context);
    #[cfg(not(windows))]
    let builder = WebViewBuilder::new();
    let navigation = sandbox::Navigation::default();
    let builder = builder
        .with_incognito(true)
        .with_bounds(rect(bounds))
        .with_focused(false)
        .with_visible(false)
        .with_hotkeys_zoom(false)
        .with_navigation_handler(move |url| navigation.allow(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_asynchronous_custom_protocol(
            sandbox::SCHEME.to_owned(),
            move |_, request, responder| match sandbox::route(&request) {
                sandbox::Route::Asset(path) => {
                    page.serve(path, move |response| responder.respond(response))
                }
                sandbox::Route::Outside(path) => {
                    page.outside(&path);
                    responder.respond(sandbox::not_found())
                }
                route => responder.respond(sandbox::page(&route, &page.document, scripts)),
            },
        );
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        builder
            .with_additional_browser_args(windows::BROWSER_ARGS)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_drag_drop_handler(|_| true)
    };
    let view = builder
        .build_as_child(window)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    #[cfg(windows)]
    windows::contain_frame_navigation(&view)?;
    view.load_url(sandbox::ENTRY)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(view)
}
