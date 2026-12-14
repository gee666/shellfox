//! A real WebView2 with the preview's browser arguments still serves the custom
//! protocol, but reaches no local listener by fetch, resource hints, pings,
//! WebRTC STUN or TURN. The markup is not neutralised here, so this checks the
//! browser arguments alone.
use super::windows::BROWSER_ARGS;
use ::windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
            TranslateMessage, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::w,
};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    borrow::Cow,
    net::{TcpListener, UdpSocket},
    num::NonZeroIsize,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use wry::{WebViewBuilderExtWindows, http};

struct Parent(NonZeroIsize);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the hidden parent outlives the webview built on it.
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0)))
        })
    }
}

fn page(udp: u16, tcp: u16) -> String {
    format!(
        r##"<!doctype html><link rel="preconnect" href="http://127.0.0.1:{tcp}/"><link rel="dns-prefetch" href="http://localhost:{tcp}/"><a ping="http://127.0.0.1:{tcp}/ping" href="#x" id="p">p</a><img src="/files/a.svg" onload="ipc.postMessage('asset')"><script>
fetch('http://localhost:{tcp}/', {{mode: 'no-cors'}}).then(() => ipc.postMessage('fetched'), () => ipc.postMessage('fetch blocked'));
const pc = new RTCPeerConnection({{iceServers: [{{urls: 'stun:127.0.0.1:{udp}'}},
  {{urls: 'turn:127.0.0.1:{tcp}?transport=tcp', username: 'u', credential: 'p'}}]}});
pc.onicecandidate = event => {{ if (!event.candidate) ipc.postMessage('gathered'); }};
pc.createDataChannel('probe');
document.getElementById('p').click();
pc.createOffer().then(offer => pc.setLocalDescription(offer));
</script>"##
    )
}

#[test]
fn previews_serve_their_assets_but_reach_no_listener() {
    // SAFETY: this test thread becomes the webview's single-threaded apartment.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    udp.set_nonblocking(true).unwrap();
    tcp.set_nonblocking(true).unwrap();
    let html = page(
        udp.local_addr().unwrap().port(),
        tcp.local_addr().unwrap().port(),
    );
    // SAFETY: a never-shown STATIC popup, destroyed below on this thread.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            200,
            200,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    let parent = Parent(NonZeroIsize::new(hwnd.0 as isize).unwrap());
    let profile = tempfile::tempdir().unwrap();
    let mut context = wry::WebContext::new(Some(profile.path().to_owned()));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let view = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_incognito(true)
        .with_ipc_handler(move |request| sink.lock().unwrap().push(request.body().clone()))
        .with_custom_protocol(super::sandbox::SCHEME.to_owned(), move |_, request| {
            let (mime, body) = if request.uri().path().ends_with(".svg") {
                (
                    "image/svg+xml",
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#.to_vec(),
                )
            } else {
                ("text/html", html.clone().into_bytes())
            };
            http::Response::builder()
                .header(http::header::CONTENT_TYPE, mime)
                .body(Cow::Owned(body))
                .unwrap()
        })
        .with_url(super::sandbox::ENTRY)
        .build_as_child(&parent)
        .unwrap();
    let mut reached = 0;
    let mut buffer = [0; 2048];
    let start = Instant::now();
    let done = || seen.lock().unwrap().len() >= 3;
    while !done() && start.elapsed() < Duration::from_secs(60) {
        let mut message = MSG::default();
        // SAFETY: standard message pump for windows owned by this thread.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        reached += std::iter::from_fn(|| udp.recv_from(&mut buffer).ok()).count();
        reached += std::iter::from_fn(|| tcp.accept().ok()).count();
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(view);
    // SAFETY: the popup was created above on this thread and is no longer used.
    let _ = unsafe { DestroyWindow(hwnd) };
    let mut seen = seen.lock().unwrap().clone();
    seen.sort();
    assert_eq!(seen, ["asset", "fetch blocked", "gathered"]);
    assert_eq!(reached, 0, "the preview reached a local listener");
}
