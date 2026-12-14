//! Display labels for peer-chosen hostnames. Mirrors
//! `native/tailscale/peername`, which already cleans what the helper sends;
//! this side keeps a bad name from failing a list or disguising a prompt.

/// DNS-label length; 63 characters also fit the 253-byte protocol limit.
const MAX_CHARS: usize = 63;

/// Returns a non-empty, single-line label without control, bidi or
/// zero-width characters, falling back to one derived from the node ID.
pub(crate) fn peer_label(hostname: &str, id: &str) -> String {
    let mut label = String::new();
    let mut count = 0;
    let mut gap = false;
    for c in hostname.chars() {
        if c.is_whitespace() {
            gap = count > 0;
            continue;
        }
        if c.is_control() || c == char::REPLACEMENT_CHARACTER || is_format(c) {
            continue;
        }
        let need = if gap { 2 } else { 1 };
        if count + need > MAX_CHARS {
            break;
        }
        if gap {
            label.push(' ');
        }
        label.push(c);
        count += need;
        gap = false;
    }
    if label.is_empty() {
        label.push_str("device-");
        label.extend(
            id.chars()
                .filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
                .take(MAX_CHARS - label.len()),
        );
    }
    label
}

/// Unicode general category Cf: bidi controls, zero-width characters and
/// other invisible formatting marks.
fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_invisible_characters_folds_space_and_bounds_length() {
        for (input, want) in [
            ("my laptop", "my laptop"),
            ("  my\t\tlaptop\n", "my laptop"),
            ("evil\u{202E}gnp.exe", "evilgnp.exe"),
            ("a\u{200B}b\u{200E}c\u{2066}d\u{061C}e", "abcde"),
            ("x\u{2028}y\u{00A0}z", "x y z"),
            ("\u{FEFF}zero\u{2060}width\u{00AD}soft", "zerowidthsoft"),
        ] {
            assert_eq!(peer_label(input, "n1"), want, "{input:?}");
        }
        let long = peer_label(&"é".repeat(300), "n1");
        assert_eq!(long.chars().count(), MAX_CHARS);
        assert!(long.len() <= 253);
        let spaced = format!("{} b", "a".repeat(MAX_CHARS - 1));
        assert_eq!(peer_label(&spaced, "n1"), "a".repeat(MAX_CHARS - 1));
    }
    #[test]
    fn empty_or_invisible_names_fall_back_to_the_node_id() {
        assert_eq!(peer_label("", "nABC123CNTRL"), "device-nABC123CNTRL");
        assert_eq!(peer_label("\u{200B}\t\u{1b}", "n-peer"), "device-n-peer");
        assert_eq!(peer_label("", &"n".repeat(200)).len(), MAX_CHARS);
    }
}
