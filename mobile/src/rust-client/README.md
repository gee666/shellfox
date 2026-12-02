# Rust-backed mobile presentation

`useShellfox` uses the native Rust client on Android and iOS. `TerminalView`
renders the Ghostty Fabric view on both platforms. The same screens handle
sessions, files, settings and approval. Embedded Go owns authenticated tailnet
transport. The factory checks the Rust module ABI, required methods and Fabric
registration before connecting.

For an isolated iOS simulator fixture, pass `--shellfox-control-url http://127.0.0.1:<port>`.

## Native client and terminal flow

`RustHostClient` starts only when the existing model calls `connect()`. Typed
operations use the shared request and response schemas, including chunked file
transfer, directories, stats and terminal uploads. A bounded operation pump reads
coarse native results and deduplicates connection notifications. It never reads
terminal output. Completion origin is explicit through `internal: boolean`;
internal ACK/input/resize successes are not presentation events.

Native refuses a start when its result budget is full (only three file reads
fit at once). The pump therefore queues work rather than failing it: at most
eight in flight, user actions ahead of background refreshes, FIFO within each,
and a start that native refuses retries in its place. Work that waits 20 s for a
slot fails with "The host is busy"; background callers do not show that, and a
busy snapshot read retries once. Identical reads in flight share one request; a
user action that joins a waiting background read moves it ahead.
`setVisibleSessions` sends in order, only the latest waiting value.

Each Rust client registers a terminal driver by its stable `terminalApi` object.
`TerminalView` uses that registration to choose `RustTerminalView`, without
changes to App or SessionScreen props. The driver creates, configures and binds
an opaque native terminal handle before attaching. Attachment results contain
metadata only. No JavaScript code fabricates empty replay chunks or feeds raw
output into the view.

The native view owns IME, hardware input, gestures, output parsing, rendering,
lease-checked writes, resize and consumption credit. Existing TypeScript
accessory keys send physical identity and layout text for Ghostty to encode.
Sticky modifiers, keyboard toggles, safe-area layout, theme, paste preview,
selection/copy and upload controls remain in the existing presentation.
Read-only automation views keep selection but cannot send input or take control.

Suspend stops the old client cycle. Terminal cleanup waits for in-flight
initialization, detaches, unbinds and closes handles. Native `closeClient` must
perform bounded graceful disconnect before local destruction. Resume creates a
fresh client identity; native generation fences and owner-thread reset prevent
old callbacks from feeding or ACKing new recovery.

## Recovery

The native client restores a terminal from the host's bounded ANSI snapshot. A
host that cannot supply its restore format returns UNSUPPORTED; the UI shows
that failure and does not invent a restoration.

Run device checks for drawing, IME, selection, file links, resize and reconnect.
JavaScript and C ABI fixtures do not exercise those platform interactions.

Focused checks include the factory, RustHostClient, RustTerminalView, existing
TerminalView, SessionScreen and useShellfox suites. Test native modules use
inert fixtures only; no account data or network is needed.
