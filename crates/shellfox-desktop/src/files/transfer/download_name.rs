//! The local name offered for a download. It comes from the file the user
//! chose, never from the host's transfer reply.
use crate::files::{names::is_hidden, pending::basename};
use anyhow::{Result, ensure};

const MAX_NAME_BYTES: usize = 255;
/// Longest extension kept whole when a name is shortened.
const MAX_KEPT_EXTENSION: usize = 32;

/// Refuses a reply for a file other than the one the user chose. Paths may
/// differ in case or separators on the host, so only the names are compared.
pub(super) fn check_reply(requested: &str, replied: &str) -> Result<()> {
    let (requested, replied) = (basename(requested), basename(replied));
    ensure!(
        requested == replied || requested.to_lowercase() == replied.to_lowercase(),
        "The host returned a different file ({}) than the one requested.",
        crate::files::names::visible(replied)
    );
    Ok(())
}

/// A save-dialog suggestion: no separators, controls, bidi or invisible
/// characters, no leading or trailing dots, no device names, at most 255 bytes.
pub(super) fn suggested(path: &str) -> String {
    let name: String = basename(path)
        .chars()
        .filter(|&ch| !is_hidden(ch))
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    let name = if name.is_empty() {
        "download-file".to_owned()
    } else if reserved(name) {
        format!("download-{name}")
    } else {
        name.to_owned()
    };
    shorten(name)
}

fn reserved(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or("").to_lowercase();
    let mut chars = first.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    matches!(
        first.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) || matches!(prefix.as_str(), "com" | "lpt")
        && matches!(rest.as_slice(), [digit] if digit.is_ascii_digit() || "¹²³".contains(*digit))
}

fn shorten(name: String) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() < MAX_KEPT_EXTENSION => {
            (stem, &name[stem.len()..])
        }
        _ => (name.as_str(), ""),
    };
    let mut end = MAX_NAME_BYTES - extension.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", stem[..end].trim_end_matches(['.', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_a_reply_for_another_name() {
        assert!(check_reply("/srv/notes.txt", "/srv/notes.txt").is_ok());
        assert!(check_reply(r"C:\srv\Notes.TXT", "C:/srv/notes.txt").is_ok());
        let error = check_reply("/srv/notes.txt", "/srv/notes.txt.lnk").unwrap_err();
        assert!(error.to_string().contains("notes.txt.lnk"));
        assert!(check_reply("/srv/report.pdf", "/srv/report.pdf.exe").is_err());
        assert!(check_reply("/srv/a.png", "/srv/a\u{202E}gnp.exe").is_err());
    }

    #[test]
    fn suggests_a_safe_name() {
        assert_eq!(suggested("/srv/Con.txt"), "download-Con.txt");
        assert_eq!(suggested("/srv/com0"), "download-com0");
        assert_eq!(suggested("/srv/LPT¹.log"), "download-LPT¹.log");
        assert_eq!(suggested("/srv/combo.txt"), "combo.txt");
        assert_eq!(suggested("/srv/.bashrc"), "bashrc");
        assert_eq!(suggested("/srv/trail. ."), "trail");
        assert_eq!(suggested("/srv/..."), "download-file");
        assert_eq!(suggested("/srv/a<b>?.txt"), "a_b__.txt");
        assert_eq!(suggested("/srv/evil\u{202E}gnp.exe"), "evilgnp.exe");
        assert_eq!(
            suggested("/srv/x\u{2066}\u{200B}\u{200E}\u{061C}\u{FEFF}y\u{85}z"),
            "xy_z"
        );
    }

    #[test]
    fn caps_the_name_at_255_bytes_keeping_the_extension() {
        let long = format!("/srv/{}.tar.gz", "é".repeat(300));
        let name = suggested(&long);
        assert!(name.len() <= MAX_NAME_BYTES, "{}", name.len());
        assert!(name.ends_with("é.gz"));
        let plain = suggested(&format!("/srv/{}", "a".repeat(400)));
        assert_eq!(plain.len(), MAX_NAME_BYTES);
        let odd = suggested(&format!("/srv/a.{}", "b".repeat(400)));
        assert_eq!(odd.len(), MAX_NAME_BYTES);
    }
}
