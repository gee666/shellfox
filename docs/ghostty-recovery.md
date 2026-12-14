# Ghostty recovery contracts

`FormattedActiveBufferV1` is a negotiated ANSI projection, not complete terminal state. It is separate from `VisibleScreen`, which only repaints visible cells. Neither capability may be labeled `FullState`. Selection and viewport scroll position are view-local and are not restored by this projection.

## Implemented projection

`crates/shellfox-runtime/src/recovery.rs` builds the response without feeding the source terminal, querying its PTY, or draining its pending replies:

1. Copy the public replay-safe continuation. Refuse recovery if tracking was unavailable or exceeded its bound.
2. Ask the public formatter for active-buffer VT data, with trimming and unwrapping disabled. Include supported public extras except the process-controlled working-directory OSC 7 value and the palette. The viewer keeps its own theme.
3. Prefix CAN and RIS. CAN cancels an unfinished receiver sequence; RIS resets stale cells, history and modes even when the grid size is unchanged. Completing an old OSC with ST is deliberately avoided.
4. Append the continuation last. No SGR, cursor or other command may follow an unfinished parser suffix before the next ordered live byte.
5. Refuse output above 4 MiB, without shortening history or returning a partial stream. The formatter and Rust allocations must enforce the bound before allocating an unbounded native result.

The sender serializes this operation with output and resize. Its response sequence is the highest complete source chunk represented by the projection, including any unfinished parser suffix within that chunk. Later chunks start strictly after this boundary. The receiver replaces its parser state and ACKs the recovery boundary before delivery resumes. Recovery does not implicitly acknowledge outstanding output or authorize input. `crates/shellfox-runtime/src/delivery.rs` manages output credits.

The receiving renderer is a passive mirror. Query replies and clipboard operations must remain disabled during replay and recovery, and the authoritative host alone answers live terminal queries. Appending a continuation can leave a query or OSC unfinished; completing it with later live bytes must not turn a mirror into another authoritative host. Links are untrusted metadata and still require the normal URL/user-intent policy. Recovery never grants permission to open a link.

## Why this is not full state

These facts are from the retained official libghostty-vt 1.0.1 source tarball, whose hash and signed release manifest are recorded in `crates/ghostty-vt-sys/README.md`:

- `include/ghostty/vt/formatter.h`, `ghostty_formatter_terminal_new`, describes a formatter for the terminal's **active screen**. The public constructor has no screen argument.
- `src/terminal/formatter.zig`, `TerminalFormatter`, explicitly says it only emits the active screen. Formatting all screens requires the internal Zig `ScreenFormatter`; that is not a public C constructor.
- The public terminal getter list has no saved-cursor export or immutable inactive-screen formatter.
- `ScreenFormatter.format`, pending-wrap handling, explicitly says the blank-cell workaround replaces the saved cursor, which the formatter does not emit.
- The formatter emits current Kitty keyboard flags, not its complete push/pop stack. Current modes are emitted only when they differ from Ghostty's configured reset defaults. A formatter result therefore does not prove all future mode-stack operations will behave identically on another engine.
- Public continuation tracking is disabled by default. It must be enabled before the first source write. Enabling it after an unfinished sequence cannot reconstruct missing earlier bytes. `ghostty_terminal_continuation_buf` reports unavailable state rather than returning a guessed prefix.

The regression tests demonstrate two concrete losses: returning from alternate screen cannot restore the source's inactive primary buffer, and DECRC cannot restore an omitted DECSC position. These are counterexamples to a full-state claim, not accepted equivalence tests. Switching or replaying control sequences into the authoritative source to inspect hidden state is not an acceptable workaround.

## Remote protocol v1

The remote v1 response has a 256 KiB text limit. The host budgets 240 KiB for ANSI data to leave room for framing and UTF-8 substitution. If the full active buffer does not fit, it tries the newest rows and then the visible screen. This fallback applies to v1, not to the negotiated 4 MiB projection.

Run `cargo test --locked -p shellfox-runtime recovery` with the [test wrapper](testing.md). The xterm comparisons need Node and `@xterm/headless` from the workspace install.
