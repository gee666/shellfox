# Testing without stealing focus

Tests start consoles, desktop windows and helper processes. To keep them off your desktop while you work, run checks through the wrapper:

```sh
pwsh -File scripts/run-unfocused.ps1 -- cargo test -p shellfox-desktop
pwsh -File scripts/run-unfocused.ps1 -- pnpm test:unit
scripts/run-unfocused.sh -- cargo test -p shellfox-desktop   # Linux, macOS
```

On Windows the command runs on a separate hidden desktop (`CreateDesktop`), so nothing it or its children open can take focus on yours. Its stdout and stderr come back to your console, stdin is empty, and the exit code is the command's. A `.cmd` command such as `pnpm` goes through `cmd /c`, so its arguments must not contain `&`, `|`, `<`, `>` or `^`. The child gets `SHELLFOX_TEST_NO_FOCUS=1`.

GPU desktop windows work there: `cargo test -p shellfox-desktop --test launch_smoke` opens and drives real GPUI windows on the hidden desktop. Nothing on it is visible, so use the plain command for anything you need to watch, such as `scripts/gpui-ui-acceptance.ps1`. UAC prompts from `pnpm test:administrator` always appear on the secure desktop.

On Linux the script runs the command under `xvfb-run` when that is installed, otherwise as is. macOS has no hidden desktop, so the command runs as is.

## No focus in test runs

With `SHELLFOX_TEST_NO_FOCUS=1`, and always in the desktop's unit tests, the desktop never activates a window: on Windows the main window shows without activation, host notices stay hidden, forwarded launches and the quit dialog don't bring the window forward, and the host's "window keeps closing" message box is only logged. `crates/shellfox-desktop/tests/support` sets it for every desktop it starts on Windows. Linux keeps normal activation because the X11 tests type into the focused window.

## Console windows

Rust code starts console helpers with `shellfox_terminal::process::hidden_command` and tests with `shellfox_test_support::hidden_command`. Both set `CREATE_NO_WINDOW` on Windows. Scripts and tests import `scripts/child-process.mjs` instead of `node:child_process`; it sets `windowsHide: true` unless a call passes `windowsHide: false`. `tests/unit/hidden-spawn-sites.test.ts` fails on a new direct `Command::new` or `node:child_process` import. Add a deliberate exception to its allowlist with the reason.
