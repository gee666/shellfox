//! Host-supplied file names can carry characters that reorder or hide text,
//! so `evil\u{202E}gnp.exe` reads as `evilexe.png`. Shown names drop them.
use std::borrow::Cow;

/// Bidi controls, zero-width and other invisible format characters.
pub(crate) fn is_hidden(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// The name as displayed in listings and titles. Control characters are
/// dropped too; C1 controls pass the wire validation.
pub(crate) fn visible(name: &str) -> Cow<'_, str> {
    let drop = |ch: char| is_hidden(ch) || ch.is_control();
    if name.chars().any(drop) {
        Cow::Owned(name.chars().filter(|&ch| !drop(ch)).collect())
    } else {
        Cow::Borrowed(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_bidi_and_invisible_characters() {
        assert_eq!(visible("evil\u{202E}gnp.exe"), "evilgnp.exe");
        assert_eq!(
            visible("a\u{2066}b\u{2069}c\u{200B}d\u{200F}e\u{061C}f\u{FEFF}g\u{85}h"),
            "abcdefgh"
        );
        assert!(matches!(visible("plain name.txt"), Cow::Borrowed(_)));
        assert_eq!(visible("日本語.md"), "日本語.md");
    }
}
