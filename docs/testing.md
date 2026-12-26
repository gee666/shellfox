# Testing without stealing focus

Tests start consoles, desktop windows and helper processes. To keep them off your desktop while you work, run checks through the wrapper:

```sh
pwsh -File scripts/run-unfocused.ps1 -- cargo test -p shellfox-desktop
pwsh -File scripts/run-unfocused.ps1 -- pnpm test:unit
scripts/run-unfocused.sh -- cargo test -p shellfox-desktop   # Linux, macOS
```

On Windows the command runs on a separate hidden desktop (`CreateDesktop`), so nothing it or its children open can take focus on yours. Its stdout and stderr come back to your console, stdin is empty, and the exit code is the command's. A `.cmd` command such as `pnpm` goes through `cmd /c`, so its arguments must not contain `&`, `|`, `<`, `>` or `^`. The child gets `SHELLFOX_TEST_NO_FOCUS=1`.

GPU desktop windows work there: `cargo test -p shellfox-desktop --test launch_smoke` opens and drives real GPUI windows on the hidden desktop. Nothing on it is visible, so use the plain command for anything you need to watch, such as `scripts/gpui-ui-acceptance.ps1`. Live UAC prompts still appear on the secure desktop.

On Linux the script runs the command under `xvfb-run` when that is installed, otherwise as is. macOS has no hidden desktop, so the command runs as is.

## Choosing checks

Use `cargo test --locked -p shellfox-cli` for CLI and host integration, and `cargo test --locked -p shellfox-terminal --features test-support` for PTYs. See [native prerequisites](rust-packaging.md#commands-and-prerequisites). On Windows, `pnpm test:native` covers the ElevatedTerminal helper only. For Android and iOS, see [mobile tests](mobile.md#local-android-build).

## GitHub Actions

Automatic checks cancel an older run of the same workflow on the same branch or pull request. Manual runs and releases are separate. macOS runs the workspace, Files UI and installer checks together per architecture. iOS has its own workflow. Windows, Linux and macOS checks cache compiled Rust dependencies, not Shellfox binaries. Release jobs build from source.

Run `node --run test:release` after installing dependencies. Pull requests, pushes to `main` and releases run the same checks for package versions, licenses, native build settings and workflow rules. To test the actual installers and signed Android APK before tagging, run **Release** manually on `main` and wait for all jobs to pass. A branch run does not publish.

If GitHub reports that it never assigned a hosted runner, **Recover unassigned runner** can requeue that job and its dependents once. It only acts on the current push to `main` or a release tag, when all other jobs succeeded or were skipped. It never retries a job that started. If capacity is still unavailable, use **Re-run failed jobs** after checking the annotations. This keeps successful packages from the same run.

## No focus in test runs

With `SHELLFOX_TEST_NO_FOCUS=1`, and always in the desktop's unit tests, the desktop never activates a window: on Windows the main window shows without activation, host notices stay hidden, forwarded launches and the quit dialog don't bring the window forward, and the host's "window keeps closing" message box is only logged. `crates/shellfox-desktop/tests/support` sets it for every desktop it starts on Windows. Linux keeps normal activation because the X11 tests type into the focused window.

## Console windows

Rust code starts console helpers with `shellfox_terminal::process::hidden_command` and tests with `shellfox_test_support::hidden_command`. Both set `CREATE_NO_WINDOW` on Windows. Scripts and tests import `scripts/child-process.mjs` instead of `node:child_process`; it sets `windowsHide: true` unless a call passes `windowsHide: false`. `tests/unit/hidden-spawn-sites.test.ts` fails on a new direct `Command::new` or `node:child_process` import. Add a deliberate exception to its allowlist with the reason.

## Scripts that tests run

Create them with `shellfox_test_support::write_script`. A script the test process writes itself can fail to run with "Text file busy" on Unix, because another test thread that forks at that moment still holds the file open for writing.

## One firewall prompt for Go tests

Windows Firewall asks once per executable path. The embedded Tailscale test in `native/tailscale/nethealth` binds UDP on all interfaces, and a plain `go test` builds a new binary in a new temporary folder on every run. Run Go tests through `pnpm test:tailscale` or `pnpm test:mobile:native`: `scripts/go-test.mjs` builds each package to one fixed path under `tmp/dev-helper/gotest/`, so the prompt appears once. On Windows that test skips when it runs from any other path. The desktop and headless hosts run their helper from `%LOCALAPPDATA%\Shellfox\helpers\<arch>\` and development from `tmp/dev-helper/`, both fixed across updates and rebuilds.
