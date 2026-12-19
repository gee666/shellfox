//! Sizes, thresholds and process-name patterns of the resource guard config.
use serde::{de, Deserialize, Deserializer};

const UNITS: [(&str, u64); 5] = [
    ("TB", 1 << 40),
    ("GB", 1 << 30),
    ("MB", 1 << 20),
    ("KB", 1 << 10),
    ("B", 1),
];

/// A share of the total or an absolute size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Threshold {
    Percent(f64),
    Bytes(u64),
}
impl Threshold {
    pub fn bytes(self, total: u64) -> u64 {
        match self {
            Self::Percent(percent) => (total as f64 * percent / 100.0) as u64,
            Self::Bytes(bytes) => bytes,
        }
    }
    /// Orders two thresholds of the same kind; mixed kinds depend on the total.
    pub(crate) fn comparable(self, other: Self) -> Option<std::cmp::Ordering> {
        match (self, other) {
            (Self::Percent(a), Self::Percent(b)) => a.partial_cmp(&b),
            (Self::Bytes(a), Self::Bytes(b)) => Some(a.cmp(&b)),
            _ => None,
        }
    }
}
impl std::str::FromStr for Threshold {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some(number) = text.strip_suffix('%') {
            let percent: f64 = number
                .trim()
                .parse()
                .map_err(|_| format!("\"{text}\" is not a percentage."))?;
            if !(percent > 0.0 && percent < 100.0) {
                return Err(format!("{text} must be above 0% and below 100%."));
            }
            return Ok(Self::Percent(percent));
        }
        parse_size(text).map(Self::Bytes)
    }
}
impl<'de> Deserialize<'de> for Threshold {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        Scalar::deserialize(de)?
            .0
            .parse()
            .map_err(de::Error::custom)
    }
}
impl std::fmt::Display for Threshold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Percent(percent) => write!(f, "{percent}%"),
            Self::Bytes(bytes) => f.write_str(&format_size(*bytes)),
        }
    }
}

/// A size such as `2GB`, `512 MB`, `1.5GiB` or a plain byte count.
fn parse_size(text: &str) -> Result<u64, String> {
    let upper = text.to_ascii_uppercase().replace("IB", "B");
    let (number, scale) = UNITS
        .iter()
        .find_map(|(unit, scale)| upper.strip_suffix(unit).map(|n| (n.trim(), *scale)))
        .unwrap_or((upper.as_str(), 1));
    let value: f64 = number.parse().map_err(|_| {
        format!("\"{text}\" is not a size such as 2GB or a percentage such as 10%.")
    })?;
    let bytes = value * scale as f64;
    if !(value.is_finite() && bytes > 0.0 && bytes < u64::MAX as f64) {
        return Err(format!("{text} must be a positive size."));
    }
    Ok(bytes as u64)
}

/// A string or number scalar, so `10%`, `2GB` and `1073741824` all parse.
struct Scalar(String);
impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = Scalar;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a size such as 2GB or a percentage such as 10%")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Scalar, E> {
                Ok(Scalar(value.into()))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Scalar, E> {
                Ok(Scalar(value.to_string()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Scalar, E> {
                Ok(Scalar(value.to_string()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Scalar, E> {
                Ok(Scalar(value.to_string()))
            }
        }
        de.deserialize_any(Visitor)
    }
}

/// `1.5 GB`, `512 MB`, `0 B`: one decimal at most, in powers of 1024.
pub fn format_size(bytes: u64) -> String {
    let (unit, scale) = UNITS
        .iter()
        .find(|(_, scale)| bytes >= *scale)
        .copied()
        .unwrap_or(("B", 1));
    if scale == 1 {
        return format!("{bytes} B");
    }
    let value = bytes as f64 / scale as f64;
    let text = format!("{value:.1}");
    format!("{} {unit}", text.strip_suffix(".0").unwrap_or(&text))
}

/// Matches a kill-list entry case-insensitively against a process name, with or
/// without `.exe`, or as whole words inside its command line.
pub fn process_pattern_matches(pattern: &str, name: &str, command_line: &str) -> bool {
    let pattern = pattern.trim().to_lowercase();
    if pattern.is_empty() {
        return false;
    }
    let name = name.to_lowercase();
    if name.strip_suffix(".exe").unwrap_or(&name)
        == pattern.strip_suffix(".exe").unwrap_or(&pattern)
    {
        return true;
    }
    let line = command_line.to_lowercase();
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    line.match_indices(&pattern).any(|(start, found)| {
        let before = line[..start].chars().next_back();
        let after = line[start + found.len()..].chars().next();
        before.is_none_or(|c| !word(c)) && after.is_none_or(|c| !word(c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thresholds_parse_percentages_and_sizes() {
        assert_eq!("15%".parse::<Threshold>(), Ok(Threshold::Percent(15.0)));
        assert_eq!("2GB".parse::<Threshold>(), Ok(Threshold::Bytes(2 << 30)));
        assert_eq!(
            "1.5 gib".parse::<Threshold>(),
            Ok(Threshold::Bytes(3 << 29))
        );
        assert_eq!(
            "512MB".parse::<Threshold>(),
            Ok(Threshold::Bytes(512 << 20))
        );
        assert_eq!("4096".parse::<Threshold>(), Ok(Threshold::Bytes(4096)));
        for bad in ["0%", "100%", "-1GB", "lots", "GB", "%"] {
            assert!(bad.parse::<Threshold>().is_err(), "{bad}");
        }
        assert_eq!(Threshold::Percent(10.0).bytes(1000), 100);
        assert_eq!(Threshold::Bytes(5).bytes(1000), 5);
    }
    #[test]
    fn sizes_format_compactly() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(2 << 30), "2 GB");
        assert_eq!(format_size(1536 << 20), "1.5 GB");
        assert_eq!(format_size(300 << 20), "300 MB");
    }
    #[test]
    fn patterns_match_names_with_or_without_exe_and_whole_words() {
        assert!(process_pattern_matches("chrome", "chrome.exe", ""));
        assert!(process_pattern_matches("Chrome", "CHROME", ""));
        assert!(process_pattern_matches("node", "node.exe", ""));
        assert!(process_pattern_matches(
            "next dev",
            "node",
            "node /app/node_modules/.bin/next dev"
        ));
        assert!(process_pattern_matches(
            "vitest",
            "node",
            "C:\\a\\vitest.exe run"
        ));
        assert!(process_pattern_matches(
            "webpack --watch",
            "node",
            "node webpack --watch"
        ));
        assert!(!process_pattern_matches(
            "chrome",
            "node",
            "node chrome-launcher.js"
        ));
        assert!(!process_pattern_matches("tsc", "node", "node tscx"));
        assert!(!process_pattern_matches("", "node", "node"));
    }
}
