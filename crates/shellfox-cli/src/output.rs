//! Output policy: the 0.9.x CLI contract (`{"ok":true,"value":...}` with
//! `--json`, readable text otherwise), or raw JSON for development operator commands.
use serde::Serialize;
use shellfox_service::startup_error::StartupError;
use std::{
    borrow::Cow,
    fmt,
    io::{self, Write},
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Raw,
    Json,
    Human,
}
static MODE: AtomicU8 = AtomicU8::new(Mode::Raw as u8);

pub fn set_mode(mode: Mode) {
    MODE.store(mode as u8, Ordering::Relaxed);
}
pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Json,
        2 => Mode::Human,
        _ => Mode::Raw,
    }
}

/// A failure with the stable code and exit status that 0.9.x scripts check.
#[derive(Debug)]
pub struct CliError {
    pub code: Cow<'static, str>,
    pub message: String,
    pub retryable: bool,
    /// Invalid arguments exit 2; every other failure, host VALIDATION included, exits 1.
    usage: bool,
}
impl CliError {
    pub fn usage(message: impl Into<String>) -> anyhow::Error {
        Self {
            code: Cow::Borrowed("VALIDATION"),
            message: message.into(),
            retryable: false,
            usage: true,
        }
        .into()
    }
    /// A failure with a fixed code, such as NOT_FOUND.
    pub fn coded(code: &'static str, message: impl Into<String>, retryable: bool) -> anyhow::Error {
        Self {
            code: Cow::Borrowed(code),
            message: message.into(),
            retryable,
            usage: false,
        }
        .into()
    }
    /// A host or peer failure keeps its wire code, as 0.9 printed it.
    pub fn app(error: shellfox_protocol::AppError) -> anyhow::Error {
        Self::from_app(error).into()
    }
    /// The wire error behind this failure, when its code is a wire code.
    pub fn app_error(&self) -> Option<shellfox_protocol::AppError> {
        Some(shellfox_protocol::AppError {
            code: serde_json::from_value(serde_json::Value::from(self.code.as_ref())).ok()?,
            message: self.message.clone(),
            retryable: self.retryable,
        })
    }
    fn from_app(error: shellfox_protocol::AppError) -> Self {
        let code = serde_json::to_value(error.code)
            .ok()
            .and_then(|code| code.as_str().map(str::to_owned))
            .unwrap_or_else(|| "INTERNAL".into());
        Self {
            code: Cow::Owned(code),
            message: error.message,
            retryable: error.retryable,
            usage: false,
        }
    }
}
impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for CliError {}

/// 0.9 records, `ok` first. A struct fixes the field order whatever serde_json map features other crates enable.
#[derive(Serialize)]
#[serde(untagged)]
enum Record<'a, T: Serialize> {
    Ok { ok: bool, value: &'a T },
    Error { ok: bool, error: Failure<'a> },
}
#[derive(Serialize)]
struct Failure<'a> {
    code: &'a str,
    message: &'a str,
    retryable: bool,
    /// The typed host startup failure, with its facts and recovery.
    #[serde(skip_serializing_if = "Option::is_none")]
    startup: Option<Startup<'a>>,
}
#[derive(Serialize)]
struct Startup<'a> {
    #[serde(flatten)]
    error: &'a StartupError,
    recovery: shellfox_service::startup_error::Recovery,
    recoverable: bool,
}

/// One `--json` record, terminal-safe and line-safe like 0.9's `encode`.
fn json_line(record: &impl Serialize) -> serde_json::Result<String> {
    serde_json::to_string(record).map(|line| crate::terminal_text::escape_json_display(&line))
}

pub fn print_value(value: &impl Serialize) -> anyhow::Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    match mode() {
        Mode::Json => {
            let line = json_line(&Record::Ok { ok: true, value })?;
            writeln!(output, "{line}")?;
        }
        Mode::Human => {
            let value = serde_json::to_value(value)?;
            let style = crate::human_text::Style(crate::human_text::color(true));
            let width = crate::human_text::terminal_width();
            writeln!(output, "{}", crate::human::render(&value, style, width))?;
        }
        Mode::Raw => {
            let text = serde_json::to_string_pretty(value)?;
            writeln!(
                output,
                "{}",
                crate::terminal_text::escape_json_display(&text)
            )?;
        }
    }
    Ok(())
}

/// Trusted text such as help or a completion hook: verbatim, or a JSON string value.
pub fn print_text(text: &str) -> anyhow::Result<()> {
    if mode() == Mode::Json {
        return print_value(&text);
    }
    let stdout = io::stdout();
    let mut output = stdout.lock();
    output.write_all(text.as_bytes())?;
    Ok(output.flush()?)
}

/// Returns the process exit code: 2 for invalid arguments, 3 for a typed host
/// startup failure, 1 for other failures.
pub fn print_error(error: &anyhow::Error) -> i32 {
    if let Some(startup) = StartupError::find(error) {
        print_startup(startup);
        return StartupError::EXIT_CODE;
    }
    let host = error
        .downcast_ref::<shellfox_service::local::LocalRequestFailure>()
        .map(|failure| CliError::from_app(failure.error.clone()));
    let known = error.downcast_ref::<CliError>().or(host.as_ref());
    let code = known.map_or("INTERNAL", |error| &error.code);
    let message = known.map_or_else(|| format!("{error:#}"), |error| error.message.clone());
    match mode() {
        Mode::Json => {
            let error = Failure {
                code,
                message: &message,
                retryable: known.is_some_and(|e| e.retryable),
                startup: None,
            };
            let record = Record::<()>::Error { ok: false, error };
            println!("{}", json_line(&record).unwrap_or_default());
        }
        Mode::Human => eprintln!(
            "{}{}",
            crate::human_text::Style(crate::human_text::color(false)).red("Shellfox: "),
            crate::human_text::escape(&message)
        ),
        Mode::Raw => eprintln!("shellfox-cli: {error:#}"),
    }
    if known.is_some_and(|error| error.usage) {
        2
    } else {
        1
    }
}

fn print_startup(error: &StartupError) {
    match mode() {
        Mode::Json => {
            let message = error.to_string();
            let failure = Failure {
                code: error.code(),
                message: &message,
                retryable: false,
                startup: Some(Startup {
                    error,
                    recovery: error.recovery(),
                    recoverable: error.recoverable(),
                }),
            };
            let record = Record::<()>::Error {
                ok: false,
                error: failure,
            };
            println!("{}", json_line(&record).unwrap_or_default());
        }
        Mode::Human => eprintln!(
            "{}{}",
            crate::human_text::Style(crate::human_text::color(false)).red("Shellfox: "),
            crate::startup_repair::human(error)
                .lines()
                .map(crate::human_text::escape)
                .collect::<Vec<_>>()
                .join("\n")
        ),
        Mode::Raw => {
            eprintln!("shellfox-cli: {}", crate::startup_repair::human(error));
            eprintln!("{}", error.to_line());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_records_escape_terminal_controls() {
        let value = "a\u{9b}\u{2028}\u{202e}\u{2069}\u{7f}";
        let line = json_line(&Record::Ok {
            ok: true,
            value: &value,
        })
        .unwrap();
        assert_eq!(
            line,
            r#"{"ok":true,"value":"a\u009b\u2028\u202e\u2069\u007f"}"#
        );
        let error = Failure {
            code: "VALIDATION",
            message: "\u{2066}x",
            retryable: false,
            startup: None,
        };
        let line = json_line(&Record::<()>::Error { ok: false, error }).unwrap();
        assert!(line.contains(r"\u2066x") && !line.contains('\u{2066}'));
    }
    #[test]
    fn a_startup_failure_record_carries_its_facts() {
        let startup = StartupError::HostAlreadyRunning { root: "/d".into() };
        let error = Failure {
            code: startup.code(),
            message: "m",
            retryable: false,
            startup: Some(Startup {
                error: &startup,
                recovery: startup.recovery(),
                recoverable: startup.recoverable(),
            }),
        };
        assert_eq!(
            json_line(&Record::<()>::Error { ok: false, error }).unwrap(),
            r#"{"ok":false,"error":{"code":"HOST_ALREADY_RUNNING","message":"m","retryable":false,"startup":{"code":"HOST_ALREADY_RUNNING","root":"/d","recovery":"stop-other-host","recoverable":true}}}"#
        );
    }
}
