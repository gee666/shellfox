# Terminal commands

The same CLI controls desktop-owned and headless-owned hosts on Windows, macOS and Linux. In a headless release package, `shellfox update --check` checks for a stable release and `shellfox update` installs and selects a verified matching package for future launches. Keep the original launcher and service paths, then restart the host explicitly when ready. The updater does not stop the host. Both accept `--json`; see [headless updates](headless.md#updates). Session operations belong under `shellfox session`; terminal operations belong under `shellfox terminals`. The namespace shortcuts are `ss` and `tm`. `sessions` is also an alias for `session`, and `cmd` is an alias for `commands`. Root and group help list the aliases alongside the canonical commands.

Run `shellfox` or `shellfox help` for grouped help. There are no top-level session verbs or `tab` namespace. A desktop icon still opens the desktop application separately.

## Output and global options

Human-readable tables and key-value fields are the default, including generic API results. Terminal output uses color on a TTY. Redirected output, `NO_COLOR`, and `TERM=dumb` disable color. Session and terminal IDs are full UUIDs that can be copied directly into commands. UUID prefixes, titles and row numbers are not selectors. Tables use aligned columns when they fit the output terminal. Narrow terminals use labeled records and wrap long values without truncation. The same layout applies to session and terminal lists, machines, generic API data and custom commands. Help and process trees also wrap to the available width. Redirected output has no width limit; JSON output does not change.

```sh
shellfox session list
shellfox session inspect SESSION_UUID
shellfox --host remote-machine session stats SESSION_UUID
shellfox --user-data /absolute/private/data host status
```

| Option | Meaning |
| --- | --- |
| `--host local` | Use the local host, the default. |
| `--host <peer-id-or-hostname>` | Send the command through the local host's Tailscale node to a peer that has approved this machine. Each command pairs one view and disconnects it. Hostnames must be unambiguous. |
| `--user-data <path>` | Select the host's data directory. An explicit value overrides the installed launcher's default. |
| `--json` | Structured output and errors instead of human formatting. Never prompt. |
| `--yes` | Confirm a destructive operation without an interactive prompt. |

Globals can appear before or after ordinary arguments, including command administration: `shellfox commands --list --json` and `shellfox cmd --remove name --yes --json` work. Required option values and administrative operands are never mistaken for globals. `--` stops option parsing for literal values that begin with a flag.

For script execution, put globals before the script name. Everything after that name is opaque: `shellfox commands deploy --json` passes `--json` to the script, as does the `--run deploy` form. SSH accepts trailing globals, but `shellfox ssh profile --json` reports a structured error because interactive SSH does not support JSON mode.

JSON is opt-in. Each ordinary command writes exactly one compact record to stdout, including errors, with no headings or progress messages on stderr:

```json
{"ok":true,"value":{"stopped":true}}
{"ok":false,"error":{"code":"VALIDATION","message":"A session ID is required.","retryable":false}}
```

As in 0.9, records escape U+007F–U+009F, U+2028/U+2029 and the bidi controls as `\uXXXX`, so a record is always one line and never drives the terminal.

Exit status is `0` for success or help, `2` for invalid arguments or missing context, and `1` for failed operations or cancellation. SSH retains the remote exit code, `130` for cancellation, and `255` for connection failure. A failed manager result is never wrapped as a successful value.

`--input` accepts inline JSON, `@file.json`, or `-` to read stdin. JSON files and stdin are limited to 1 MiB. A file that can't be read, or input that isn't UTF-8, fails with `VALIDATION`. Terminal writes from stdin have a 64 KiB limit. Interactive attach, SSH, and custom script execution reject `--json`; registry management and completion generation support it.

## Updates

`update` always targets the local CLI installation, not the host that handles session commands. `--host local` is accepted; any remote `--host` is rejected before lookup, download or installer dispatch. To update another machine, run its own installed CLI there. `--user-data` does not select a different installation or restart a host.

| Installation | CLI update support |
| --- | --- |
| Headless Windows, macOS, Linux, x64/ARM64 | Verified matching archive, selected for future launches; supports `--json`. |
| Desktop Windows x64 Squirrel | Verified `ShellfoxSetup.exe`. The command returns at once; the install finishes in the background after the CLI exits, because Setup.exe stops every process running from the install folder. |
| Desktop Linux x64/ARM64 `.deb` | Verified package through `apt-get`, with `sudo` in a terminal and PolicyKit otherwise. |
| Desktop macOS x64/ARM64 `Shellfox.app` | Verified, signature-checked bundle swapped in place; the app must be in a writable Applications folder. |
| Desktop Windows ZIP/ARM64, Linux portable archive, source checkout | Manual update (exit code 3). No fallback to an unrelated installed copy. |

On desktop installs `update`, `update --check`, `update --resume` and `update --rollback` use the same release, checksum and package checks as the in-app updater, without its confirmation dialog, and reject `--json`. Pre-releases are never offered; a test build such as 0.10.0-beta.2 is offered the final 0.10.0. `update` refuses while this installation's app, its terminal host or another `shellfox` command is running: use Update in the app, or quit Shellfox and run it again. Exit codes: 0 up to date, available or installed; 1 failed; 2 usage; 3 unsupported installation. `--resume` retries an interrupted or rolled-back update and `--rollback` restores the version the last update replaced; see [rollback](self-update.md#downloads-health-check-and-rollback). Headless updates leave running hosts untouched.

See [headless updates](headless.md#updates) for stable launcher paths, explicit host restart, rollback and account restrictions, and [in-app updates](self-update.md) for the desktop confirmation and verification flow. These are different update mechanisms.

## Session

```sh
shellfox session list
shellfox session create . --title project
shellfox session inspect SESSION_UUID
shellfox session rename SESSION_UUID "new title"
shellfox session pin SESSION_UUID
shellfox session pin SESSION_UUID --off
shellfox session env SESSION_UUID
shellfox session env SESSION_UUID --input '[{"name":"LANG","value":"C"}]'
shellfox session settle SESSION_UUID
shellfox session unsettle SESSION_UUID
shellfox session delete SESSION_UUID --yes
shellfox session rm SESSION_UUID --yes
shellfox session stats SESSION_UUID
shellfox session processes SESSION_UUID
shellfox session stats --all
shellfox session processes --all --pid 4242
shellfox session focus SESSION_UUID
shellfox session refresh SESSION_UUID
shellfox session clear-error SESSION_UUID
```

`list` lists all sessions by default. `create` uses the caller's working directory unless a path is supplied; on a remote host its default is the remote home directory. Creating sessions does not change desktop selection. New sessions use the host's default terminal profile.

Targeted operations accept a positional session UUID or `--id UUID`. If neither is given, the CLI uses `SHELLFOX_TERMINAL_MARKER`: each Shellfox terminal gets its tab UUID there, and the command targets that tab's session while the tab is running. Missing, stale or unknown context fails. It never falls back to a selected desktop session, working directory or caller PID.

An explicit ID always wins over the ambient marker and `--current`. Supplying two explicit IDs, even if identical, is an error. Remote targeted commands require an explicit ID. A local marker is never forwarded to another host. Commands run inside that remote host's own terminal naturally use its localhost context instead.

These commands are useful inside a Shellfox terminal:

```sh
shellfox ss inspect
shellfox ss rename "current project"
shellfox ss pin
shellfox ss env
shellfox ss stats
shellfox ss processes
shellfox ss rm --yes
```

`stats` and `processes` require a session ID, current context, or explicit `--all`. They use the same validated `getSessionStats` method locally and remotely. Each request measures the running terminals once: the processes inside each tab's own Job (Windows), cgroup or session (Linux) or session (macOS), run by this user, with their parent PID, resident memory and start time. Nothing is sampled in the background.

`env --input` replaces the entire saved environment. Without `--input`, it reads it. `settle` closes every terminal in the session without confirmation, including running agents. It removes the tabs but keeps the session and its saved environment. If you run it inside the target session, that shell can close before the command prints its reply. `unsettle` clears the settled status without restarting anything. `delete`, `rm`, and `-rm` are the same operation within the session namespace. Noninteractive deletion requires `--yes`; piping `yes` is not a substitute. Interactive deletion inspects the resolved target before prompting and keeps that UUID pinned for the mutation.

### Filters and metrics

`session list`, `session stats`, and `session processes` accept these filters. Values accept both `--name text` and `--name=text` syntax.

| Filter | Meaning |
| --- | --- |
| `--running` | Session activity is running, not a CPU-utilization measurement. |
| `--idle` | A live session is waiting. Unknown, error and settled sessions do not qualify. |
| `--no-agents` | The reported agent count is zero, not proof that no process exists. |
| `--current` | Select the invoking Shellfox terminal's session unless an explicit ID is supplied. |
| `--id UUID` | Select one session by full UUID. |
| `--name TEXT` | Case-insensitive substring of the session name. |
| `--path TEXT` | Case-insensitive substring of its starting directory, not the shell's live CWD. |
| `--tab UUID` | Include only that terminal and its containing session. |
| `--pid PID` | `processes` only. Match a positive PID within each process domain. |

Filters combine with AND. `--running` and `--idle` conflict. Use `--all` intentionally for aggregate metrics rather than relying on ambient context. `--all` cannot be combined with an explicit session ID or `--current`.

RSS is in MiB. Session RSS sums included terminal measurements; duration is the oldest measured shell root. Closed terminals without stats are excluded from totals but remain visible as saved rows with `n/a`. Closed terminals with pending-cleanup stats still contribute. Missing live-terminal metrics leave the corresponding aggregate unavailable, not zero.

`--pid` filters process rows and selects their containing sessions and terminals. It does not recompute full-terminal RSS or duration. Process output covers observed owned trees, not all OS processes. Local and WSL domains are labeled separately. Short-lived, inaccessible, detached, remote, container or multiplexer activity may be missed. Control bytes in metadata are escaped rather than sent to the terminal.

## Terminals

```sh
shellfox terminals list
shellfox terminals list SESSION_UUID
shellfox terminals list --current
shellfox tm tree --tab TAB_UUID
shellfox tm create
shellfox terminals create SESSION_UUID --title shell --profile PROFILE_ID
shellfox tm create --parent TAB_UUID --title build
shellfox tm create --subtab
shellfox terminals rename SESSION_UUID TAB_UUID "new title"
shellfox tm rename TAB_UUID "current-session terminal"
shellfox terminals reorder SESSION_UUID FIRST_TAB_UUID SECOND_TAB_UUID
shellfox tm reorder --current FIRST_TAB_UUID SECOND_TAB_UUID
shellfox terminals write TAB_UUID "text without an Enter key"
shellfox terminals write TAB_UUID --stdin < commands.txt
shellfox terminals write TAB_UUID --take "explicitly switch control before writing"
shellfox terminals read TAB_UUID --after 41 --generation GENERATION_UUID --json
shellfox terminals close TAB_UUID --yes
shellfox terminals attach TAB_UUID
shellfox tm attach TAB_UUID
```

`tm` is a namespace alias for the same terminals. `create` and `rename` can resolve the containing session from current context when their session ID is omitted. Without `--profile`, a new terminal gets the same profile as a new session in its folder: on Windows a WSL share opens in its distro, and other folders in the saved local profile or PowerShell. `list` defaults to all terminals; `--current` selects the current session. `reorder` takes the complete saved permutation, including closed terminals. Supply the session ID first, or use `--current` or `--id SESSION_UUID` to treat all positional UUIDs as terminal IDs. Write and close require an explicit terminal UUID.

A terminal can have subtabs in the same session. `create --parent TAB_UUID` adds a subtab of that terminal in its session, and `--subtab` adds one under the terminal the command runs in (from `SHELLFOX_TERMINAL_MARKER`; without it the command fails with exit status 2, and `--host` refuses it). A session ID given with `--parent` must be the parent's session. A subtab opens in its parent's folder unless `--cwd` says otherwise. Subtabs nest at most 16 levels, and automation tabs can't have any. `start`, `run` and `open` take `--parent` too; `start` and `run` also take `--subtab`.

`tree` is another name for `list`. Once a listed terminal has a parent, human output puts each subtab under its parent and draws the branches before its title. `--tab TAB_UUID` lists that terminal and its subtabs only. JSON stays a flat list in saved order, with `parentId` on each subtab. A host from before subtabs answers without them, and the list is flat. `session stats` and `processes` indent each subtab under its parent.

`close` closes the terminal and all its subtabs. Its prompt says how many subtabs go with it. Closing a terminal from inside one of its subtabs ends the command's own shell, so the reply may never print, as with `settle`. A shell or program that exits on its own takes its tab's subtabs with it too. A program run inside a shell isn't the tab's own: when it exits, the shell and the tab stay. A peer can't close a terminal whose subtabs include a tab it doesn't see, such as an Administrator tab; close that one on the host.

`attach TAB_UUID` requires an existing terminal UUID and never creates a session or tab. It does not accept `--cwd` or `--session-id`, and it never falls back to desktop selection or ambient session context. The terminal keeps its existing shell and working directory.

Interactive attach requires TTY stdin and stdout and rejects `--json`. Only one client views and controls a terminal at a time. A blocked CLI shows a blank screen and a control message. Ctrl+T explicitly takes the terminal; a fresh replay is displayed before input is enabled. Losing control clears the view and drops stale queued input. Ctrl+] detaches locally; Ctrl+C goes to the shell only while this client owns it. There is no control timeout. An attached waiting client receives control automatically when the owner detaches or disconnects. One-shot `terminals write` refuses an occupied terminal unless `--take` is supplied. EOF, errors, termination signals and connection loss restore raw-input state. Cleanup resets mouse/focus reports, bracketed paste, keypad modes, colors, scroll region and cursor visibility before leaving the local alternate screen.

The CLI replays the saved screen at the host grid before requesting the client's PTY size. It temporarily requests a terminal-window resize with CSI 8 and restores the caller's dimensions, including failed replay. Those temporary changes are not treated as user resizes. If both grids already match, one short resize/restore pair forces a TUI repaint; a 100 ms hold prevents ConPTY from coalescing it. There is no resize heartbeat.

Queries answered by the host parser are not replayed to a second terminal responder. Historical color queries are removed while palette settings remain. Remote window-resize commands and ConPTY's private input mode cannot change the caller's window or keyboard protocol. This prevents nested resize and capability-reply feedback loops. Only the current owner can view terminal contents or change its size and input. Waiting clients receive a fresh replay after taking control or being promoted.

Output is acknowledged after delivery. Input is limited to 64 KiB per frame and 128 KiB pending. Oversized paste or a full queue detaches with an explicit error, not silent truncation. A lost reply may mean input was already delivered. The CLI never reconnects and resends that uncertain input. Inspect the terminal before sending it again. Detaching or exiting a client never closes the shell or stops the host.

With a remote `--host`, attach pairs one view of that peer and streams its terminal the same way. Keys are encoded for the remote terminal's modes on this machine; Ctrl+T takes control and Ctrl+] detaches.

### Reading output from automation

`terminals read TAB_UUID [--after SEQ] [--generation UUID]` (`api readTerminal`) reads a terminal's output without taking or changing control. It works while the desktop, a phone or `terminals attach` controls the terminal, never disconnects that client and never changes `controlEpoch`. It works on an automation run whose process has exited (`state: "closed"`), and never starts a shell. A shell tab is removed once its shell exits, as in 0.9, so reading it then fails with `NOT_FOUND`. It is local-only: with `--host` it fails with `UNSUPPORTED`.

A read, and an owned `api attachTerminal`, return:

```json
{ "tabId": "…", "sessionId": "…", "generation": "…",
  "firstSequence": 42, "lastSequence": 57,
  "chunks": [{ "type": "data", "tabId": "…", "generation": "…", "sequence": 42, "data": "…" }],
  "truncated": false, "state": "open", "exitCode": null, "cols": 120, "rows": 30,
  "lifetime": "app-owned", "settledAt": null }
```

- Output positions: `chunks[].sequence`, `firstSequence` and `lastSequence` count raw output chunks of one terminal generation. They keep increasing across CLI processes and never restart while the shell runs. The reply covers the positions from `firstSequence` to `lastSequence`. Chunks that decode to nothing are left out, so gaps are normal. A character split across chunks arrives whole in the later chunk.
- Resume: pass `afterSequence` (`--after`) set to the last `lastSequence` and the same `generation` to get only newer output. Without a cursor, the read starts at the generation's first output.
- Snapshot: when the requested output is no longer retained, or is more than 256 KiB, the reply instead has `snapshot: true`, `truncated: true`, `snapshotSequence` equal to `lastSequence`, an empty `chunks` and `snapshotChunks: [{"index": 1, "data": "…"}, …]`. Those pieces are the serialized screen with scrollback (ANSI, starting with a reset) at that position. `index` numbers the pieces and is not an output position.
- `replayLost: true` is set when the caller's cursor could not be continued: a stale `afterSequence`, or a `generation` that is no longer running. With a changed generation, the reply describes the current generation from its start (or a snapshot). Resume with `afterSequence: lastSequence` and the reply's `generation`.
- An `afterSequence` ahead of the terminal's output fails with `VALIDATION`. A tab without a running or retained terminal fails with `NOT_FOUND`.

A terminal running without a session reads the same way, with `sessionId: null` and no `settledAt`. Once a terminal closed, `exitCode` is its program's or shell's exit code when the host saw it.

### Programs and detached terminals

```sh
shellfox terminals run --env API_KEY -- node worker.mjs --task review
shellfox terminals run --json --env MODE=check -- npm test
shellfox terminals start --title worker --env MODE=watch --json -- node worker.mjs
shellfox terminals start SESSION_UUID --cwd ../api -- cargo watch
shellfox terminals start --profile pwsh
shellfox terminals write TAB_UUID "yes\r"
shellfox terminals read TAB_UUID --after 41 --json
shellfox terminals wait TAB_UUID --timeout 600
shellfox terminals open TAB_UUID SESSION_UUID
shellfox terminals start --parent TAB_UUID -- npm run dev
shellfox terminals detach TAB_UUID
shellfox terminals list --detached
shellfox terminals close TAB_UUID --yes
```

These start a terminal for a program or an integration. Without a session they start it detached: it runs in the host with no tab, and no client shows it until `open` adds it to a session as that session's last tab. `detach` takes a terminal out of its session again; the program keeps running and keeps its UUID. A client showing the terminal loses control of it, and a session whose last tab leaves stays empty until it opens a new shell. A session ID is a positional UUID, `--id UUID`, or `--current`. `open` without one uses the current session, like `terminals create`. With `--parent TAB_UUID`, `open` adds it as a subtab of that terminal and `start` or `run` start it as one; `detach` moves its subtabs up to its parent.

`start` returns the terminal's record once it runs: `tabId`, `sessionId` (null while detached), `generation`, `title`, `cwd`, `program` (null for a shell), `state` and `exitCode`. Everything after `--` is the program and its literal arguments. A bare name is looked up on the terminal's PATH from its working directory, as a shell would. Windows runs only `.exe` and `.com` files this way; run a batch file through `cmd /c`. If the program can't start, or the host already runs `maxTerminals` terminals, `start` and `run` fail with `LAUNCH_FAILED` and leave no tab. Without a program, `start` opens the profile's shell, or the folder's profile when `--profile` is not given.

The terminal gets the same environment as a new tab: your user environment, then Settings variables, then the session's variables when it starts in one. `--env NAME=VALUE` adds a variable over those, and `--env NAME` passes this shell's value. Repeat it for more variables. Without `--cwd`, a terminal in a session named by UUID opens in that session's folder, and one under `--parent TAB_UUID` in its parent's. Detached terminals and those started with `--current` or `--subtab` open in the folder the command runs in.

`run` starts the program, prints its output as it arrives and exits with its exit code. With `--json` it prints one record instead, with `exitCode`, `output` and `truncated`, and exits 0. A detached run closes its terminal when it finishes. When `run` names a session, its tab goes away when the program exits. Ctrl+C closes the terminal and exits 130. The output is the terminal's stream, colors and CRLF line endings included. When more than 256 KiB arrives between two reads, the host answers with the screen and scrollback instead of the stream; `run` prints that and sets `truncated`. `--json` keeps the last 16 MiB of output and also sets `truncated` when it drops the start. Use `shellfox run` when you need exact stdout and stderr bytes.

`wait` blocks until the terminal's program exits and exits with its code, or prints `{tabId, exitCode}` with `--json`. `--timeout SECONDS` gives up with `TIMEOUT` and exit status 1; the program keeps running. A shell tab in a session closes with its shell and keeps no exit code, so `wait` on one ends with `TARGET_LOST`, or `NOT_FOUND` once the tab is gone. `write`, `read` and `attach` work on detached terminals as on any other.

A tab goes away when the shell or program it was started with exits, and its subtabs are closed with it. After a program's tab is gone, `wait` and `read` still return its exit code and final output by UUID. The host keeps these results in memory for the last 16 programs and doesn't list them. A terminal that was detached when it exited keeps its screen and exit code until you close it, and `open` refuses it. One host runs at most 64 terminals; `maxTerminals` in the [settings](#settings-and-automation) changes that. Finished ones never block a new one: when the host is full, starting a terminal closes the oldest finished one first. Detached terminals end with their host and are not saved. A host restart ends every terminal and deletes its tab. These commands are local; with `--host` they fail with `UNSUPPORTED`.

## Automation processes

```sh
shellfox run [--cwd PATH] [--title TITLE] -- EXECUTABLE [ARG...]
shellfox run --detach --json -- EXECUTABLE [ARG...]
shellfox runs list --json
shellfox runs show RUN_UUID --json
shellfox runs stop RUN_UUID --yes
```

`run` starts an ordinary piped process in the local desktop or headless host. Foreground mode forwards stdin, separate stdout/stderr bytes, and the exit code without adding output. It rejects `--json`; detached mode closes stdin and returns a run record instead. Arguments after `--` are literal. Invoke a shell explicitly when shell parsing is required. Options go before `--`, once each, as `--cwd PATH` or `--cwd=PATH`; `--request-id` and run IDs must be full UUIDs. Invalid arguments fail with `VALIDATION` and exit code 2.

`runs show` creates or selects a read-only terminal view and returns its session/tab IDs. Viewing does not change the process's pipes. Recent visual replay remains available for finished jobs during the current host lifetime. It is bounded text, not a full transcript. Use foreground pipe capture for exact output.

These commands require an existing local host and reject remote `--host`. Jobs end when their owning host stops, not when an attached desktop client closes. See [headless automation](headless.md#automation-processes) for environment, buffering, retention, and platform details.

## Host

```sh
shellfox host run
shellfox host run --json
shellfox host status --json
shellfox host keep-awake on
shellfox host resource-guard --json
shellfox host stop --yes --json
shellfox host service install
shellfox host service install --startup
shellfox host service uninstall --yes
```

An existing desktop-owned or headless-owned host handles commands without opening or focusing a window. With no host, human-readable `session create` in a desktop install retains GUI fallback. JSON mode reports `HOST_UNAVAILABLE` rather than claiming an asynchronous GUI launch created a session. Headless packages have no GUI; start their host explicitly.

`host run` stays in the foreground until stopped or signaled. With `--json`, it writes one readiness record and stays running; a later fatal error is a separate error record.

A host that cannot start exits with code 3 and says what went wrong and what to do. With `--json`, the error record's `startup` object carries the stable `code`, its facts, `recovery` and `recoverable`. A data directory holding items Shellfox did not create is refused before any permission changes. On a terminal, `host run` lists them and asks whether to move them aside to `<data dir>-unexpected-<time>`, delete them, or quit. In scripts, start again with `--repair-data-dir=move` or `--repair-data-dir=delete` before the command. Either acts only on the items the refusal names. `host status` reports ownership mode, PID, start time and capabilities. `host resource-guard` reports the [resource guard](resource-guard.md)'s levels, recent actions and held messages. `host stop` waits for shutdown and requires confirmation or `--yes`.

`host service` uses the installer shipped with either the desktop CLI or headless package. Linux uses systemd user services, macOS a LaunchAgent, and Windows a same-user limited Scheduled Task, not an SCM service. Without `--startup`, Windows installation is login autostart. The startup option requires elevated registration and uses the current account, never LocalSystem. See [headless deployment](headless.md) for boot-time, account, credential and network limitations. No test or ordinary status command installs OS startup.

## Network, machines and approvals

```sh
shellfox network status
shellfox network enable --hostname workstation
shellfox network login
shellfox network login --auth-key-stdin < private-auth-key
shellfox network login --auth-key-file /protected/auth-key
shellfox machines list
shellfox machines connect PEER_ID
shellfox machines disconnect PEER_ID
shellfox machines forget PEER_ID --yes
shellfox approvals list
shellfox approvals approve PEER_ID
shellfox approvals reject PEER_ID --yes
shellfox approvals revoke PEER_ID --yes
shellfox network disable --yes
```

Login without a key returns a Tailscale login URL when authentication is needed. Auth keys are never accepted in argv, including generic remote-login payloads. Protected files contain raw key text, with an optional trailing newline. On Unix, the file must belong to the current user and have mode `0600` or stricter. On Windows, allow rules may grant access only to its current-user owner, SYSTEM or Administrators. Links and oversized files are rejected.

`machines list` includes only confirmed Shellfox hosts, not every Tailscale device. Saved confirmed hosts can appear offline. Unverified legacy saved targets remain visible in connection status but not this list until discovery succeeds. When an older running local host omits `hostConfirmed`, an already connected peer is included because its completed Shellfox pairing proves the host. Unconnected legacy peers and explicit `hostConfirmed: false` remain excluded. Discovery runs in the host, refreshes the peer map every three seconds and caches negative probes for 30 seconds; it does not pair or request approval.

Approval listing includes saved approvals and pending requests. Reject denies a pending pairing attempt. Revoke removes an existing grant. Being on the same tailnet is not enough to access a Shellfox host. Machine states distinguish waiting for approval, explicit rejection, disconnection and connection errors. Network, machine and approval commands always manage the local host and reject a remote `--host` instead of silently changing the wrong machine.

These commands and `remote api` print 0.9's network records: `status` is `disabled`, `starting`, `login-required`, `online` or `error`; `error` is a message or `null`; peer `connection` is `disconnected`, `connecting`, `reconnecting`, `awaiting-approval`, `rejected` or `connected`, and peers carry `approved`. Approvals are `{peerId, hostname, approvedAt, permission}` with an ISO `approvedAt`. Pending requests are `{id, hostname, addresses, online, clients}`; a requester missing from the peer list has no addresses and `online: false`. Fields this version added, such as `attempts`, `cleanupRetained`, `rootAccount` and each peer's `attemptId`, are kept.

## Settings and automation

```sh
shellfox settings read
shellfox settings update --input '{"historyPageSize":30}'
shellfox profiles list
shellfox path home
shellfox path resolve "~/project"
shellfox path complete /work/pro
shellfox path create /work/new-project
shellfox api getSnapshot
shellfox api getSessionStats --input '{"sessionId":"SESSION_UUID"}' --json
shellfox api renameSession --input '{"sessionId":"SESSION_UUID","title":"new title"}' --json
shellfox remote api getState --json
```

Settings updates merge supplied fields into current settings and validate the full result. `uploadDeleteHours` is how long the host keeps finished terminal uploads, in whole hours up to 720, and 0 keeps them. `maxTerminals` is how many terminals the host runs at once, from 1 to 256, 64 by default; `shellfox settings update --input '{"maxTerminals":128}'` or Settings > Terminals changes it at once. A lower number closes nothing: it only stops new terminals until enough have closed. The record `settings read` prints can be sent back as it is; its `pythonPath` field is ignored. `profiles` lists terminal profiles and availability. Directory helpers run on the selected host and resolve relative paths against its home directory; `path create` is an explicit request to create a directory. On a Windows host they also take WSL shares such as `\\wsl.localhost\Debian\home` or `//wsl.localhost/Debian/home`. With a remote `--host`, `settings read` reads the peer's settings and `settings update` is rejected.

`api` takes the 0.9 `ManagerMethod` names and payloads. Input defaults to `{}`. Unknown names and invalid payloads fail with `VALIDATION` and exit code 2 before the CLI connects or pairs, even with no host running. On the local host these work: `getSnapshot`, `getTabParents`, `getSessionStats`, `getTerminalProfiles`, `getHomeDirectory`, `resolveDirectory`, `completeDirectory`, `createDirectory`, `createSession`, `addTab`, `activateSession`, `focusSession`, `refreshSessionMembership`, `renameSession`, `renameTab`, `reorderTabs`, `setSessionPinned`, `settleSession`, `unsettleSession`, `clearSessionError`, `setSessionEnv`, `setTerminalEnv`, `deleteSession`, `closeTab`, `saveSettings`, `getKeepAwake`, `setKeepAwake`, `setVisibleSessions`, `listFiles`, `readFile`, `writeFile`, and the terminal methods `attachTerminal`, `takeTerminalControl`, `writeTerminal`, `resizeTerminal`, `acknowledgeTerminal` and `detachTerminal`. `saveSettings` takes this version's settings fields, as `settings update` does. Each command is its own terminal view, and its control ends when it exits, as in 0.9. `attachTerminal` takes `{tabId, generation?, afterSequence?}` and returns the output of a running terminal no other view controls, in the read shape below plus `control: "owned"` and `controlEpoch`. When the desktop or another client controls it, it returns `control: "blocked"` with no output; use `readTerminal` to read then. It never starts a shell. `readTerminal` takes the same input and is the read-only `terminals read`; it is local-only, and `--host` reports `UNSUPPORTED`. `writeTerminal` and `resizeTerminal` act only on a terminal no other view controls; their `controlEpoch` can come from an earlier `attachTerminal`. `takeTerminalControl` takes control from the other view, then releases it when the command exits. File transfer chunks, `writeImageFile`, `readFileAsset` and terminal uploads need a connection that outlives one command, so they fail with `UNSUPPORTED` locally. SSH-profile, update, clipboard, folder-picker, folder-opening and PuTTY methods also report `UNSUPPORTED`. `setCliIntegration` and `setExplorerIntegration` take `{"installed": true}` and install or repair the desktop's `shellfox` command or its Open in Shellfox file-manager entries. As in 0.9 they are always on: `{"installed": false}` fails with `VALIDATION`. On a headless install, `setCliIntegration` returns the bundled CLI's read-only state (`supported: false`, `installed: true`) and `setExplorerIntegration` reports `UNSUPPORTED`. With a remote `--host`, `api` sends any method on the v1 remote allowlist, and the peer applies its own permissions.

As in 0.9, `createSession` with a `requestId` it already used returns that session. `activateSession` selects the session and starts its first shell when none of its shells runs, or a new tab when it has none, so a restored session can be written to afterwards. `createDirectory` with `sessionId` (and optionally `tabId`) resolves a relative path against that session's or tab's folder. Host refusals keep their code on the local host, as over `--host`: an unknown session is `NOT_FOUND` and a bad tab order is `VALIDATION`, both with exit code 1. Input that doesn't match the method fails with `VALIDATION` and exit code 2, and the message names the problem without the rejected value, for example ``Invalid focusSession input: missing field `sessionId` ``.

`remote api` manages the local host's network: `getState`, `configure`, `login` (never with a key), `connect`, `disconnect`, `approve`, `reject`, `revoke`, `forget`, and `request` to send one allowlisted method to a peer. It returns this host's network state record. Destructive methods require confirmation or `--yes` in both generic channels.

## Commands and SSH

```sh
shellfox commands --register deploy "/path with spaces/deploy.sh"
shellfox commands deploy staging "two words"
shellfox commands --run deploy --help --register literal-argument
shellfox commands --list
shellfox commands --rename deploy ship
shellfox commands --remove ship
shellfox ssh --profile production
```

`cmd` remains an alias for `commands`. Either namespace alone shows the same canonical Commands help. Every argument after a script's name is literal, including `--help`, `--json`, `--register` and `--run`. Top-level commands never inspect the registry or collide with custom names. Registry management works without a host.

Registration stores an absolute path reference in `<userData>/cli-commands.json`, not a script copy. Each invocation reads the current file. Names are case-insensitive ASCII identifiers beginning with a letter, up to 64 letters, digits, underscores or hyphens. Rename cannot overwrite an existing name. Unregistering never deletes the script.

`.sh` runs with Bash. Windows uses Git Bash, or the distro saved when registering through its WSL shim. `.ps1` uses Windows PowerShell on Windows or `pwsh` on Unix. Other Unix files need an executable bit and valid executable format. Other Windows files must be `.exe` or `.com`; batch scripts are rejected to avoid reparsing arguments as command text. Scripts inherit the caller's directory and streams, and run with the caller's permissions, not in a sandbox. Their exit status is preserved.

Windows installs `.cmd` and `.ps1` shims. Prefer PowerShell or the POSIX shim when empty arguments or embedded quotes matter; the PowerShell shim uses encoded JSON argv. In cmd, the calling shell's percent expansion, caret handling and metacharacter quoting still apply. WSL registrations preserve the distro and guest path. Cross-distro execution requires Windows interop and WSL support for `--cd`.

### Completion and WSL routing

Tab completion works in every Shellfox tab with no setup: PowerShell and Windows PowerShell, bash and zsh, on Windows, Linux, macOS and in WSL tabs. The tab loads the hook after your own profile or rc files, and a `shellfox` completer you defined yourself stays in place. zsh needs `compinit` in your `.zshrc`. Nothing is written to your startup files. Administrator PowerShell tabs don't get it.

Outside Shellfox:

- Linux `.deb`: bash-completion loads `/usr/share/bash-completion/completions/shellfox`, and zsh loads `/usr/share/zsh/vendor-completions/_shellfox` after `compinit`.
- Linux portable and macOS: the app installs `${XDG_DATA_HOME:-~/.local/share}/bash-completion/completions/shellfox` at launch, which bash-completion 2 finds by itself. The bash 3.2 that ships with macOS has no bash-completion, so use the line below.
- Everywhere else, add one line to your own startup file:

```powershell
# $PROFILE
shellfox completion powershell | Out-String | Invoke-Expression
```

```bash
# ~/.bashrc
source <(shellfox completion bash)
```

```zsh
# ~/.zshrc, after compinit
source <(shellfox completion zsh)
```

Completion shows canonical groups and their operations, plus custom-management flags and validated script names. It also recognizes aliases already typed. It does not query session IDs or execute registry text. Loading a hook is safe more than once and does not edit profiles.

The Windows-installed WSL command runs the Windows `shellfox-cli` against the installation's Windows data directory. It forwards `SHELLFOX_TERMINAL_MARKER` and `NO_COLOR` through WSLENV, plus the caller's distro and folder for `commands`. A separately installed Linux command controls a Linux host. Use `type -a shellfox` and `hash -r` when diagnosing a shadowed command.

## What differs from 0.9

- Local session records are this host's fields (`id`, `title`, `cwd`, `createdAt`, `updatedAt`, `settledAt`, `pinnedAt`, `env`, `tabs`) plus 0.9's `status`, `activityStatus` and `counts`. Each tab adds `lifecycle`, `status`, `agents` and `generation`. The host reports whether a tab runs agents, not how many, so `agents` is 0 or 1. 0.9's `adapterId`, `shellId`, `window`, `canFocus`, `canAddTab`, `controlReason`, `terminalLifetime` and `shellSurvival` are not included. A remote `--host` peer returns its own v1 records.
- `api getSnapshot` returns `revision`, `sessions` and `settings`, without `probe`, `explorer` or `cli`. Settings use this version's fields.
- Over a remote `--host` to a Rust peer, `session stats` has no measurements yet.
