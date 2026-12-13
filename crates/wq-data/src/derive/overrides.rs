//! The user's overrides file (wequant.data.delistings.parse_overrides): one ["<code>"] table per code holding exactly
//! kind (forced, merger or suspension), evidence and source, each non-empty text. Whatever is wrong in it is named by
//! its entry, line and field.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use toml::de::{DeTable, DeValue};
use wq_store::delistings::{self, KINDS, OVERRIDES};

const FIELDS: [&str; 3] = ["kind", "evidence", "source"];

/// The kind the user gives a code, the evidence for it and where that comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Override {
    pub kind: String,
    pub evidence: String,
    pub source: String,
}

/// Overrides by code.
pub type Overrides = BTreeMap<String, Override>;

/// What is wrong with the overrides file, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid(pub String);

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The overrides in the file's bytes; none without a file.
pub fn parse(bytes: Option<&[u8]>) -> Result<Overrides, Invalid> {
    let Some(bytes) = bytes else {
        return Ok(Overrides::new());
    };
    let text =
        std::str::from_utf8(bytes).map_err(|_| Invalid(format!("覆盖文件 {OVERRIDES} 不是 UTF-8 编码的文字")))?;
    let table = DeTable::parse(text).map_err(|e| {
        let at = e
            .span()
            .map_or(String::new(), |s| format!("第 {} 行", line(text, s.start)));
        Invalid(format!(
            "覆盖文件 {OVERRIDES} 不是合法的 TOML（{at}）：{}",
            e.message().trim()
        ))
    })?;
    let mut entries: Vec<_> = table.get_ref().iter().collect();
    entries.sort_by_key(|(code, _)| code.span().start);
    let mut found = Overrides::new();
    for (n, (code, entry)) in entries.into_iter().enumerate() {
        let at = line(text, code.span().start);
        let code: &str = code.get_ref();
        let place = format!("覆盖文件 {OVERRIDES} 的第 {} 项 [\"{code}\"]（第 {at} 行）", n + 1);
        found.insert(code.to_string(), entry_of(&place, code, entry.get_ref())?);
    }
    Ok(found)
}

/// One entry's override, checked in the order Python checks it.
fn entry_of(place: &str, code: &str, entry: &DeValue) -> Result<Override, Invalid> {
    let wrong = |what: String| Invalid(format!("{place}：{what}"));
    if !is_code(code) {
        return Err(wrong(format!("\"{code}\" 不是 600000.SH 这样的代码")));
    }
    let DeValue::Table(table) = entry else {
        return Err(wrong("要写成一张表，有且只有 kind、evidence、source 三个字段".into()));
    };
    let keys: Vec<&str> = table.keys().map(|k| k.get_ref().as_ref()).collect();
    if keys.len() != FIELDS.len() || FIELDS.iter().any(|f| !keys.contains(f)) {
        let missing: Vec<&str> = FIELDS.iter().copied().filter(|f| !keys.contains(f)).collect();
        let extra: Vec<&str> = keys.iter().copied().filter(|k| !FIELDS.contains(k)).collect();
        let mut what = String::from("要有且只有 kind、evidence、source 三个字段");
        if !missing.is_empty() {
            what += &format!("，缺少 {}", missing.join("、"));
        }
        if !extra.is_empty() {
            what += &format!("，多了 {}", extra.join("、"));
        }
        return Err(wrong(what));
    }
    let text = |field: &str| match table.iter().find(|(k, _)| k.get_ref().as_ref() == field) {
        Some((_, value)) => match value.get_ref() {
            DeValue::String(s) => Some(s.to_string()),
            _ => None,
        },
        None => None,
    };
    let kind = text("kind");
    if !kind.as_deref().is_some_and(|k| KINDS[..3].contains(&k)) {
        let given = kind.map_or("不是文字".to_string(), |k| format!("是 \"{k}\""));
        return Err(wrong(format!("kind {given}，只能是 forced、merger 或 suspension")));
    }
    for field in FIELDS {
        if !text(field).is_some_and(|t| !t.trim().is_empty()) {
            return Err(wrong(format!("{field} 要是不为空的文字")));
        }
    }
    let [kind, evidence, source] = FIELDS.map(|f| text(f).expect("checked above"));
    Ok(Override { kind, evidence, source })
}

/// A wequant code: six digits, a dot and SH, SZ or BJ.
fn is_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 9 && b[..6].iter().all(u8::is_ascii_digit) && matches!(&b[6..], b".SH" | b".SZ" | b".BJ")
}

/// The 1-based line of a byte offset.
fn line(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

/// A data directory's overrides file: the digest a version records of it, and its overrides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub digest: Option<String>,
    pub overrides: Overrides,
}

impl Loaded {
    /// The overrides file under root, read and checked.
    pub fn read(root: &Path) -> Result<Loaded, Invalid> {
        let bytes =
            delistings::overrides_bytes(root).map_err(|e| Invalid(format!("读不了覆盖文件 {OVERRIDES}：{e}")))?;
        Ok(Loaded {
            digest: delistings::digest(bytes.as_deref()),
            overrides: parse(bytes.as_deref())?,
        })
    }

    /// Each code's entry, in the codes' order.
    pub fn columns(&self, codes: &[String]) -> Vec<Option<Override>> {
        codes.iter().map(|code| self.overrides.get(code).cloned()).collect()
    }
}
