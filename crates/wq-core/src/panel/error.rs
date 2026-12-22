//! Why a panel cannot be loaded or read, with Python's messages.

use std::fmt;

/// A panel error: what wequant.panel raises, word for word.
#[derive(Debug)]
pub enum PanelError {
    /// A day or code the panel does not have (Python's NotInPanel): code not_a_trading_day or unknown_code.
    NotInPanel { code: &'static str, message: String },
    /// What Python refuses with ValueError: duplicate codes, a field that is not one of the panel's.
    Invalid(String),
    /// The store could not be read.
    Store(wq_store::Error),
}

impl PanelError {
    pub(crate) fn not_in_panel(code: &'static str, message: String) -> PanelError {
        PanelError::NotInPanel { code, message }
    }
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PanelError::NotInPanel { message, .. } | PanelError::Invalid(message) => f.write_str(message),
            PanelError::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PanelError {}

impl From<wq_store::Error> for PanelError {
    fn from(error: wq_store::Error) -> PanelError {
        PanelError::Store(error)
    }
}

pub type Result<T> = std::result::Result<T, PanelError>;
