//! data resolve list (wequant/service/resolutions.py): the App's merge decides every conflict by its rules, so its data
//! root has no resolutions file, and the page is empty, as Python's is without the file.

use crate::Context;
use crate::models::{ResolveListRequest, ResolvePage};
use crate::operations::Answer;

pub fn data_resolve_list(request: ResolveListRequest, _: &Context) -> Answer<ResolvePage> {
    Ok(ResolvePage {
        total: 0,
        offset: request.offset,
        limit: request.limit,
        counts: Vec::new(),
        rows: Vec::new(),
    })
}
