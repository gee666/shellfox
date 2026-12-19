//! Whether a user's last keystrokes left a half-typed draft in the program's
//! input. Enter submits it; Ctrl+C and Ctrl+U clear it; anything else may have
//! typed into it. Works on the bytes written to the terminal, so it doesn't
//! depend on the agent.

/// False when `encoded` ends with Enter, Ctrl+C or Ctrl+U, legacy or kitty
/// keyboard protocol. Shift+Enter and Alt+Enter add a line, so they don't count.
pub fn leaves_draft(encoded: &[u8]) -> bool {
    match encoded {
        [] => false,
        [.., 0x1b, b'\r' | b'\n'] => true,
        [.., b'\r' | b'\n' | 0x03 | 0x15] => false,
        [.., b'u'] => !kitty_submit_or_clear(encoded),
        _ => true,
    }
}

/// `CSI code [; mods[:event]] u` for unmodified Enter or keypad Enter, or Ctrl+C/U.
fn kitty_submit_or_clear(encoded: &[u8]) -> bool {
    let Some(start) = encoded.windows(2).rposition(|w| w == b"\x1b[") else {
        return false;
    };
    let Ok(body) = std::str::from_utf8(&encoded[start + 2..encoded.len() - 1]) else {
        return false;
    };
    let mut fields = body.split(';');
    let code = fields
        .next()
        .and_then(|c| c.split(':').next()?.parse::<u32>().ok());
    let mods = fields
        .next()
        .map(|m| m.split(':').next().and_then(|m| m.parse::<u32>().ok()))
        .unwrap_or(Some(1));
    matches!(
        (code, mods),
        (Some(13 | 57414), Some(1)) | (Some(99 | 117), Some(5))
    )
}

#[cfg(test)]
mod tests {
    use super::leaves_draft;
    #[test]
    fn enter_and_clear_keys_end_a_draft() {
        for done in [
            &b"\r"[..],
            b"hello\r",
            b"\n",
            b"\x03",
            b"\x15",
            b"\x1b[13u",
            b"\x1b[13;1u",
            b"\x1b[57414u",
            b"\x1b[99;5u",
            b"\x1b[117;5u",
        ] {
            assert!(!leaves_draft(done), "{done:?}");
        }
    }
    #[test]
    fn typing_pasting_and_new_lines_leave_one() {
        for draft in [
            &b"h"[..],
            b"\x1b[A",
            b"\x7f",
            b"\x1b\r",
            b"\x1b[13;2u",
            b"\x1b[104u",
            b"\x1b[200~text\n\x1b[201~",
            b"\x1b[99;1u",
        ] {
            assert!(leaves_draft(draft), "{draft:?}");
        }
    }
}
