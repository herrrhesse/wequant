//! Shared by the integration tests.

use wq_source::{Error, Table};

/// What the client made of one query: its rows, or its error (the server's code and the error's text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Rows(Table),
    Failed { code: String, text: String },
}

impl Outcome {
    pub fn of(result: Result<Table, Error>) -> Outcome {
        match result {
            Ok(table) => Outcome::Rows(table),
            Err(error) => Outcome::Failed {
                code: error.code().unwrap_or("none").into(),
                text: error.to_string(),
            },
        }
    }
}
