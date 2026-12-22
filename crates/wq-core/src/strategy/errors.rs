//! Errors of a description (wequant/strategy/errors.py): a stable code, its location in the form and, inside an
//! expression, the path to the fault.

use std::fmt;

use crate::expr::ExprError;
use crate::formula::Span;

/// One step of a location: a field's name or an item's index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Name(String),
    Index(usize),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Name(name) => f.write_str(name),
            Key::Index(i) => write!(f, "{i}"),
        }
    }
}

impl From<&str> for Key {
    fn from(name: &str) -> Key {
        Key::Name(name.to_string())
    }
}

impl From<usize> for Key {
    fn from(i: usize) -> Key {
        Key::Index(i)
    }
}

/// Where in a formula's text an error is: its span and the token at fault (FormulaError.position).
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub span: Span,
    pub token: Option<String>,
}

/// A description that breaks one rule; loc names the field like pydantic, path the node inside its expression.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecError {
    pub code: &'static str,
    pub loc: Vec<Key>,
    pub message: String,
    pub path: Vec<usize>,
    /// Inside a formula's text (S4.1), boxed: most errors have none.
    pub position: Option<Box<Position>>,
}

impl SpecError {
    pub fn new(code: &'static str, loc: Vec<Key>, message: impl Into<String>) -> SpecError {
        SpecError {
            code,
            loc,
            message: message.into(),
            path: Vec::new(),
            position: None,
        }
    }

    /// An error inside the value being read, located by whoever reads it.
    pub(crate) fn here(code: &'static str, message: impl Into<String>) -> SpecError {
        SpecError::new(code, Vec::new(), message)
    }

    /// An error located at one field.
    pub(crate) fn at(code: &'static str, field: &str, message: impl Into<String>) -> SpecError {
        SpecError::new(code, vec![Key::from(field)], message)
    }

    /// The same error located under prefix.
    pub fn under(mut self, prefix: &[Key]) -> SpecError {
        self.loc.splice(0..0, prefix.iter().cloned());
        self
    }
}

impl fmt::Display for SpecError {
    /// str(error): "loc.of.it: message", or the message alone.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let loc: Vec<String> = self.loc.iter().map(Key::to_string).collect();
        if loc.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", loc.join("."), self.message)
        }
    }
}

/// Every field error of one form, in the form's order; complete is false when the rules across fields did not run
/// because a field failed, so fixing these may reveal more.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecErrors {
    pub errors: Vec<SpecError>,
    pub complete: bool,
}

impl From<SpecError> for SpecErrors {
    /// One error alone, as a SpecError reads (complete).
    fn from(error: SpecError) -> SpecErrors {
        SpecErrors {
            errors: vec![error],
            complete: true,
        }
    }
}

/// What reading a form raises: its field errors, or one of the two other errors Python lets through.
#[derive(Clone, Debug, PartialEq)]
pub enum FormError {
    Spec(SpecErrors),
    /// An ExprError compile_formula raises outside any place in the text, which form.py does not catch.
    Expr(ExprError),
    /// MetricSpec's ValueError, which is not a SpecError.
    Value(String),
}

impl From<SpecErrors> for FormError {
    fn from(errors: SpecErrors) -> FormError {
        FormError::Spec(errors)
    }
}

/// What reading a value raises: one error, the errors of a part read field by field, or a FormError other than
/// those, which nothing on the way catches.
#[derive(Debug)]
pub(crate) enum Raised {
    One(SpecError),
    Many(SpecErrors),
    Other(FormError),
}

impl From<SpecError> for Raised {
    fn from(error: SpecError) -> Raised {
        Raised::One(error)
    }
}

impl From<SpecErrors> for Raised {
    fn from(errors: SpecErrors) -> Raised {
        Raised::Many(errors)
    }
}

impl Raised {
    /// What from_form raises at the top.
    pub(crate) fn into_form_error(self) -> FormError {
        match self {
            Raised::One(error) => FormError::Spec(error.into()),
            Raised::Many(errors) => FormError::Spec(errors),
            Raised::Other(error) => error,
        }
    }
}

/// Errors gathered field by field, raised together by check().
#[derive(Default)]
pub(crate) struct Collector {
    errors: Vec<SpecError>,
}

impl Collector {
    /// The value of read, or None with its SpecError or SpecErrors kept, located under loc; any other error goes on.
    pub(crate) fn at<T>(&mut self, loc: &[Key], read: Result<T, Raised>) -> Result<Option<T>, Raised> {
        match read {
            Ok(value) => Ok(Some(value)),
            Err(Raised::One(error)) => {
                self.errors.push(error.under(loc));
                Ok(None)
            }
            Err(Raised::Many(errors)) => {
                self.errors.extend(errors.errors.into_iter().map(|e| e.under(loc)));
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    pub(crate) fn push(&mut self, error: SpecError) {
        self.errors.push(error);
    }

    /// SpecErrors of everything kept, if anything was: field errors, so the rules across fields wait.
    pub(crate) fn check(self) -> Result<(), Raised> {
        if self.errors.is_empty() {
            return Ok(());
        }
        Err(Raised::Many(SpecErrors {
            errors: self.errors,
            complete: false,
        }))
    }
}
