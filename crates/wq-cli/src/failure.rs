//! A failed operation as the Python version reports it: an ErrorBody of exit code, name, message and located details.

use serde_json::{Value, json};

/// Bad arguments or input (the Python version's Exit.USAGE).
pub const USAGE: u8 = 2;

/// A failure with one detail.
#[derive(Debug)]
pub struct Failure {
    pub exit: u8,
    pub code: &'static str,
    pub message: String,
    pub hint: Option<&'static str>,
}

impl Failure {
    /// A USAGE failure: code, its English message and the Chinese hint, if the Python version has one for it.
    pub fn usage(code: &'static str, message: String, hint: Option<&'static str>) -> Failure {
        Failure {
            exit: USAGE,
            code,
            message,
            hint,
        }
    }

    /// The ErrorBody, field for field the Python model.
    pub fn body(&self) -> Value {
        let detail = json!({
            "code": self.code,
            "message": self.message,
            "loc": [],
            "path": [],
            "position": null,
            "hint": self.hint,
        });
        json!({"exit": self.exit, "name": name(self.exit), "message": self.message, "detail": [detail], "complete": true})
    }
}

fn name(exit: u8) -> &'static str {
    match exit {
        USAGE => "USAGE",
        _ => "INTERNAL",
    }
}
