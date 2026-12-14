# Administrator Windows PowerShell tabs

On Windows, right-click the `+` terminal button and choose **Administrator Windows PowerShell**. Windows requests UAC approval for that tab. Shellfox and its ordinary tabs keep their existing tokens. The administrator shell uses Windows PowerShell from the Windows system directory, not PowerShell 7 or an executable supplied by the client.

An administrator tab starts in the session's folder and runs the user's own PowerShell profile and environment, as a normal elevated PowerShell does; Settings and session variables don't reach it.

The profile is an explicit tab choice. Discovery, settings, ordinary tab creation and session reopening do not elevate. Administrator Windows PowerShell cannot be saved as the default shell. Denying UAC produces a failed, closed tab and an error for the opening action. There is no external-window fallback.

Requires Windows 10 1809 or newer. Windows desktop packages include the self-contained .NET 10 helper under `resources/elevated-terminal/`. Keep the complete directory beside the application. See [Rust packaging](rust-packaging.md#managed-runtime-audit).

## IPC and ownership

`crates/shellfox-terminal/src/elevated/` handles the launcher protocol. The helper in `native/Shellfox.ElevatedTerminal/` authenticates the elevated process and owns its ConPTY and Windows Job.

1. The app starts the native launcher without elevation and gives it private inherited stdin/stdout pipes. The environment and cwd are JSON data, not command-line text. CLR startup-hook and profiler variables are removed from the launcher's inherited environment and the merged shell environment. The native ConPTY constructor independently strips all `COR_`, `CORECLR_`, `COMPLUS_` and `DOTNET_` variables case-insensitively immediately before `CreateProcess`, including session overrides.
2. The launcher creates a random, single-instance Windows named pipe. `FILE_FLAG_FIRST_PIPE_INSTANCE` prevents name takeover; `PIPE_REJECT_REMOTE_CLIENTS` excludes remote connections. Its protected DACL grants only the initiating user, SYSTEM and Administrators. A medium mandatory-integrity label denies low-integrity writes.
3. `ShellExecute` with `runas` elevates only the helper. Before sending any launch data, the launcher verifies the connected client's PID against the live process handle returned by Windows. The helper verifies the pipe server's PID and birth against an open parent process handle. The endpoint name is not a bearer credential. The elevated client uses anonymous impersonation level, so the medium server cannot impersonate its elevated token.
4. The helper accepts one bounded launch frame and creates real ConPTY input/output pipes. It starts a fixed system PowerShell suspended, assigns it to a non-inheritable kill-on-close job with no breakaway permission, then resumes it. Null standard handles keep the launcher's redirected stdio out of the shell. VT output, input and resize travel through ConPTY, not an external terminal window.
5. A close or natural shell exit terminates the whole job. The helper waits for zero active job members and a signalled root handle before acknowledging exit. It drains ConPTY output while closing. Disconnect and parent death trigger the same cleanup. Watchdogs bound stalled resize, native close and launcher console writes. Process death closes the job handle but is not itself a successful cleanup acknowledgement.

Pipe messages have a four-byte length prefix and a 256 KiB limit checked before allocation. The Rust host and launcher exchange bounded JSON lines over stdio.

Cancellation removes the endpoint before any delayed UAC approval can receive a launch frame. Startup has deadlines. Cleanup errors retain ownership and prevent replacement or a claimed successful shutdown. Once a launch frame was sent, only authenticated job-empty evidence clears cleanup ownership. A helper crash may therefore leave an unconfirmed tab even though Windows has scheduled job termination. Restarting the app does not recover that PTY.

The trusted code and runtime directory must remain intact. This does not defend against an administrator, process injection into the same user's app, or intentional privileged commands typed after UAC approval. Release signing determines the publisher shown by UAC. The code does not install a privileged service or persistent elevation broker.

## Checks

On Windows, run `pnpm test:native` for the ElevatedTerminal helper and `cargo test --locked -p shellfox-terminal elevated` for the Rust protocol through the [test wrapper](testing.md). Neither replaces a live UAC check. Use an isolated desktop profile for the following checks:

- Open normal tabs and browse the right-click menu. No UAC prompt should appear until choosing Administrator Windows PowerShell.
- Approve and deny UAC. Confirm shell input, paste, resize and screen replay in the app, with no separate PowerShell window.
- Close Shellfox while UAC is pending, then approve a delayed prompt. No shell should start.
- Exit PowerShell after starting a child; close a running administrator tab; terminate the app or helper. Confirm descendants disappear and missing cleanup evidence is reported rather than silently discarded.
- Run the packaged x64 and arm64 builds, including credential-based UAC with a different administrator account. Process tracking may remain unknown when the nonadmin host cannot inspect elevated command lines or executable paths. PTY I/O and job cleanup do not depend on that tracker.
