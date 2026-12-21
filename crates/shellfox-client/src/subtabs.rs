//! The one rule every client uses to tell a host that predates subtabs.
use shellfox_protocol::{AppError, ErrorCode};

/// Whether a failed `getTabParents` means the host predates subtabs. An old
/// host rejects the unknown method as an invalid request (VALIDATION, not
/// retryable) or reports it UNSUPPORTED. Any other failure is a failed read.
pub fn predates_subtabs(error: &AppError) -> bool {
    error.code == ErrorCode::Unsupported || error.code == ErrorCode::Validation && !error.retryable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(code: ErrorCode, retryable: bool) -> AppError {
        AppError {
            code,
            message: String::new(),
            retryable,
        }
    }

    #[test]
    fn only_an_unknown_method_marks_an_old_host() {
        assert!(predates_subtabs(&error(ErrorCode::Unsupported, false)));
        assert!(predates_subtabs(&error(ErrorCode::Validation, false)));
        assert!(!predates_subtabs(&error(ErrorCode::Validation, true)));
        assert!(!predates_subtabs(&error(ErrorCode::NotFound, false)));
        assert!(!predates_subtabs(&error(
            ErrorCode::NativeUnavailable,
            true
        )));
    }
}
