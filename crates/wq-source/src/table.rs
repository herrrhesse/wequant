//! A query's answer: field names and rows of text, as BaoStock sent them. Turning text into numbers and dates is
//! wq-data's job.

use std::collections::BTreeMap;

/// Every page of one query: the field names of the first page and the rows of all pages, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub fields: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The position of a field (the first, should a name repeat).
    pub fn column(&self, field: &str) -> Option<usize> {
        self.fields.iter().position(|f| f == field)
    }

    pub fn record(&self, row: usize) -> Option<Record<'_>> {
        self.rows.get(row).map(|values| Record {
            fields: &self.fields,
            values,
        })
    }

    /// Each row, its values looked up by field name.
    pub fn records(&self) -> impl Iterator<Item = Record<'_>> {
        self.rows.iter().map(|values| Record {
            fields: &self.fields,
            values,
        })
    }
}

/// One row: field name to text.
#[derive(Debug, Clone, Copy)]
pub struct Record<'a> {
    fields: &'a [String],
    values: &'a [String],
}

impl<'a> Record<'a> {
    pub fn get(&self, field: &str) -> Option<&'a str> {
        let at = self.fields.iter().position(|f| f == field)?;
        self.values.get(at).map(String::as_str)
    }

    /// (field, value) pairs in field order.
    pub fn iter(&self) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.fields
            .iter()
            .map(String::as_str)
            .zip(self.values.iter().map(String::as_str))
    }

    pub fn to_map(&self) -> BTreeMap<&'a str, &'a str> {
        self.iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_by_name() {
        let table = Table {
            fields: vec!["code".into(), "close".into()],
            rows: vec![
                vec!["sh.600000".into(), "10.0000".into()],
                vec!["sz.000001".into(), String::new()],
            ],
        };
        let closes: Vec<_> = table.records().map(|r| r.get("close").unwrap()).collect();
        assert_eq!(closes, ["10.0000", ""]);
        assert_eq!(table.record(1).unwrap().to_map()["code"], "sz.000001");
        assert_eq!(table.column("close"), Some(1));
        assert!(table.record(0).unwrap().get("open").is_none());
    }
}
