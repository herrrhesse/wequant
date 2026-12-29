//! What a result relied on that its data do not vouch for.

use crate::expr::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub code: &'static str,
    /// English, filled from params.
    pub text: String,
    pub params: Vec<(String, Value)>,
}
