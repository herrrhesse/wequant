//! Replies cut into pages, and pages joined into a table, as baostock's query functions and ResultData.next() do.

use crate::error::{Error, Result};
use crate::protocol::{PAGE_ROWS, SPLIT, SUCCESS, parse_fields, parse_rows, reply_body};
use crate::query::{Layout, Query, REPLY_PAGE};
use crate::table::Table;

/// One successful reply.
#[derive(Debug)]
pub(crate) struct Page {
    pub rows: Vec<Vec<String>>,
    /// The field names; only the first page's count (ResultData.next() does not read them again).
    pub fields: Vec<String>,
    /// The page number the server reports, on paged queries.
    pub number: Option<String>,
}

/// A reply of `query`: its rows, or the error its code stands for. `first`: the reply to the first page, whose field
/// names are read; later pages are read as ResultData.next() reads them.
pub(crate) fn parse_page(query: &Query, frame: &[u8], first: bool) -> Result<Page> {
    let layout = query.layout();
    let body = reply_body(frame, layout.cut)?;
    let parts: Vec<&str> = body.split(SPLIT).collect();
    if parts.len() < 2 {
        return Err(Error::protocol(format!(
            "{}: reply body has {} fields",
            query.method(),
            parts.len()
        )));
    }
    if parts[0] != SUCCESS {
        return Err(Error::from_code(query.method(), parts[0], parts[1]));
    }
    let last = if first {
        layout.data.max(layout.fields)
    } else {
        layout.data
    };
    let last = if layout.paged { last.max(REPLY_PAGE) } else { last };
    if parts.len() <= last {
        return Err(Error::protocol(format!(
            "{}: reply body has {} fields",
            query.method(),
            parts.len()
        )));
    }
    Ok(Page {
        rows: parse_rows(parts[layout.data])?,
        fields: if first {
            parse_fields(parts[layout.fields])
        } else {
            Vec::new()
        },
        number: layout.paged.then(|| parts[REPLY_PAGE].to_string()),
    })
}

/// The page to ask for after `page`, if any: only a paged query's page of exactly PAGE_ROWS rows has a successor
/// (fewer rows is the last page; more is a reply that was never paged).
pub(crate) fn next_page(layout: &Layout, page: &Page) -> Result<Option<u64>> {
    if !layout.paged || page.rows.len() != PAGE_ROWS {
        return Ok(None);
    }
    let number = page.number.as_deref().unwrap_or_default();
    let current: u64 = number
        .parse()
        .ok()
        .filter(|_| number.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| Error::protocol(format!("page number {number:?}")))?;
    Ok(Some(current + 1))
}

/// The table the replies of one query make, page by page; an error if they do not make a whole answer.
pub fn table_from_frames(query: &Query, frames: &[Vec<u8>]) -> Result<Table> {
    if frames.is_empty() {
        return Err(Error::protocol(format!("{}: no reply", query.method())));
    }
    let layout = query.layout();
    let mut table = Table::default();
    let mut more = true;
    for (n, frame) in frames.iter().enumerate() {
        if !more {
            return Err(Error::protocol(format!(
                "{}: a reply after the last page",
                query.method()
            )));
        }
        let page = parse_page(query, frame, n == 0)?;
        more = next_page(&layout, &page)?.is_some();
        if n == 0 {
            table.fields = page.fields;
        }
        table.rows.extend(page.rows);
    }
    if more {
        return Err(Error::protocol(format!("{}: the last page is missing", query.method())));
    }
    Ok(table)
}
