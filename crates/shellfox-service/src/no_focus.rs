//! Automated runs set `SHELLFOX_TEST_NO_FOCUS=1` so the windows they open
//! never take keyboard focus from the person using the machine.

pub const ENV: &str = "SHELLFOX_TEST_NO_FOCUS";

/// True when windows and message boxes must not activate or take focus.
pub fn requested() -> bool {
    static REQUESTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REQUESTED.get_or_init(|| std::env::var_os(ENV).is_some_and(|value| value == "1"))
}
