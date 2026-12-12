//! Failures as the Python version reports them (base.error_body, details.usage): an ErrorBody of exit code, name,
//! message and located details, each detail with the hint of the rule it breaks.

use crate::hints;
use crate::models::{ErrorBody, ErrorDetail};
use crate::types::{Exit, Loc};

impl ErrorDetail {
    /// A detail at loc, its hint the one hints::hint finds (ErrorDetail's default_factory).
    pub fn new(code: &str, message: impl Into<String>, loc: Vec<Loc>) -> ErrorDetail {
        let message = message.into();
        let hint = hints::hint(code, &loc, &message);
        ErrorDetail {
            code: code.to_string(),
            message,
            loc,
            path: Vec::new(),
            position: None,
            hint,
        }
    }
}

impl ErrorBody {
    /// The body of a failure with exit, message and details (base.error_body).
    pub fn new(exit: Exit, message: impl Into<String>, detail: Vec<ErrorDetail>, complete: bool) -> ErrorBody {
        ErrorBody {
            exit,
            name: exit.name().to_string(),
            message: message.into(),
            detail,
            complete,
        }
    }

    /// A failure with one detail of code, at no loc, its message the failure's.
    pub fn one(exit: Exit, code: &str, message: impl Into<String>) -> ErrorBody {
        let message = message.into();
        ErrorBody::new(
            exit,
            message.clone(),
            vec![ErrorDetail::new(code, message, Vec::new())],
            true,
        )
    }

    /// The JSON the Python version prints for it (model_dump_json).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("an ErrorBody serializes")
    }
}

/// USAGE carrying details; the message is the first one's, located (details.usage).
pub fn usage(details: Vec<ErrorDetail>, complete: bool) -> ErrorBody {
    let first = details.first().expect("a usage failure has a detail");
    let more = if details.len() > 1 {
        format!(" (and {} more)", details.len() - 1)
    } else {
        String::new()
    };
    let at = first.loc.iter().map(ToString::to_string).collect::<Vec<_>>().join(".");
    let message = format!(
        "{}{}{more}",
        if at.is_empty() {
            String::new()
        } else {
            format!("{at}: ")
        },
        first.message
    );
    ErrorBody::new(Exit::Usage, message, details, complete)
}
