//! data securities (wequant/service/securities.py): the codes of a data version matching a typed query, for search
//! boxes and the "no local data" check.

use wq_store::Security;
use wq_store::pyunicode::is_space;

use super::data::{open, reading};
use super::homes::home;
use crate::Context;
use crate::models::{Securities, SecuritiesRequest, SecurityRow};
use crate::operations::Answer;
use crate::types::Date;

/// The securities whose code starts with the query, in any case, or whose name contains it, by code.
pub fn data_securities(request: SecuritiesRequest, context: &Context) -> Answer<Securities> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let query = request.query.trim_matches(is_space);
    let prefix = query.to_uppercase();
    let is_match = |security: &&Security| {
        let name = security.name.as_deref();
        security.code.starts_with(&prefix) || name.is_some_and(|name| name.contains(query))
    };
    reading(&home, &store, |store| {
        let mut found: Vec<&Security> = store.securities()?.iter().flatten().filter(is_match).collect();
        found.sort_by(|a, b| a.code.cmp(&b.code));
        let shown = found.iter().take(request.limit as usize);
        Ok(Securities {
            data_version: store.id() as i64,
            data_version_name: store.doc().name.clone(),
            total: found.len() as i64,
            rows: shown.map(|security| row(security)).collect::<wq_store::Result<_>>()?,
        })
    })
}

fn row(security: &Security) -> wq_store::Result<SecurityRow> {
    let day = |text: &str| {
        let invalid = || wq_store::Error::Invalid(format!("{}: {text} is not a date", security.code));
        Date::parse(text).ok_or_else(invalid)
    };
    Ok(SecurityRow {
        code: security.code.clone(),
        name: security.name.clone(),
        exchange: security.exchange.clone(),
        board: security.board.clone(),
        first_date: day(&security.first_date)?,
        last_date: day(&security.last_date)?,
    })
}
