# Shipping decisions

The desktop and headless host use Rust. The desktop uses GPUI and all clients use libghostty-vt. Android and iOS share the React Native app.

## Product

- The terminal engine is the official libghostty-vt 1.0.1, with no patches.
- The desktop UI is a client of a separate host process, `shellfox-cli --desktop-host` ([desktop-host.md](desktop-host.md)). A UI crash, or an OOM kill of one shell, must not kill the other shells or the UI. A Linux display or login session ending does not authorize the UI to stop the host. Explicit Quit still stops a desktop-owned host.
- Approved devices get terminal control and full filesystem access for the host account, without elevation.
- Remote automation runs that aren't elevated are visible read-only to approved devices, like ordinary sessions.
- Remote Files reconnects an established peer by itself and reattaches only after checking the file scope and revision. It never saves on its own or replays a write.
- Local WSL Files runs an embedded Linux worker in the tab's distro as the tab's recorded non-root UID. A missing or different account is refused.
- Startup never refuses to launch because of the inherited ACL on our data dir. It tightens the ACL instead.
- On Windows the Tailscale helper runs from `%LOCALAPPDATA%\Shellfox\helpers\<arch>\`, so the firewall prompt appears once.
- Linux uses the native Rust PTY and supervisor. The legacy Linux Python preference is dropped on import; WSL keeps its guest Python check.
- Ghostty's own key encoder handles all input on desktop, the peer viewer and mobile. No custom key tables.
- Tests must cover: mobile soft keyboards whose autocorrect or suggestions replace typed text (Android and iOS); typing, Ctrl/Alt chords, arrows, Home/End/PgUp/PgDn, F-keys, paste and IME on desktop; Windows ConPTY with PSReadLine.
- Mobile keyboards keep suggestions, swipe and voice on, as in 0.9.15. An autocorrect replacement is sent as backspaces plus the new text, computed in Rust.
- Terminal cell metrics come from font metrics rounded to device pixels. The 8 px gutter stays.
- Sidebar rows and tabs use GPUI virtual lists.
- Layout shortcuts are GPUI actions with a keymap.
- Window bounds are stored in GPUI coordinates. Electron bounds are converted once, at import.
- Syntax highlighting cutoffs are byte limits, not UTF-16 units.
- Numeric fields are plain inputs without spin buttons. Up and Down step the value.
- The color picker is a compact theme-colored popup: SV square and hue slider, preview with HEX, RGB and HSL rows, then presets and 3 saved custom colors. Small font and inputs, no eyedropper.
- Windows keep-awake uses both SetThreadExecutionState and the 30 s mouse nudge. Don't change it.
- The Windows new-tab profile menu lists Command Prompt.
- Tabs get the user's own environment and run their shell profiles, as in 0.9.15. On Windows it's built fresh from the registry, like Windows Terminal, so variables exported in the prompt that started Shellfox don't reach tabs. Administrator tabs get the user's profile and environment but no Settings or session variables.
- HTML preview: Linux always shows the Source view with its notice, and the build has no WebKitGTK or GTK dependency. Windows and macOS use a sandboxed webview and serve local assets through a wry custom protocol.

## Compatibility with 0.9.15

0.10.0 replaced the Electron desktop and Node headless host. Keep the installer identities, headless launcher paths and first-start import compatible with 0.9.15. Rollback uses the previous release and its retained data. See [desktop import and cleanup](self-update.md#updating-from-electron-0915) and [headless upgrades](headless.md#updating-from-09).
