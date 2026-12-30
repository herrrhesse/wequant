//! A CSV file for a spreadsheet: UTF-8 with a BOM, by which Excel knows the encoding, and lines that end in CRLF.

/// A CSV file under way.
pub struct Csv(String);

/// One cell.
pub enum Cell<'a> {
    Text(&'a str),
    /// In full: the shortest digits that read back as the number, without an exponent.
    Number(f64),
    Empty,
}

impl<'a> From<&'a str> for Cell<'a> {
    fn from(text: &'a str) -> Cell<'a> {
        Cell::Text(text)
    }
}

impl From<f64> for Cell<'_> {
    fn from(number: f64) -> Self {
        Cell::Number(number)
    }
}

impl<'a, T: Into<Cell<'a>>> From<Option<T>> for Cell<'a> {
    fn from(cell: Option<T>) -> Cell<'a> {
        cell.map_or(Cell::Empty, Into::into)
    }
}

impl Csv {
    pub fn new<const N: usize>(header: [&str; N]) -> Csv {
        let mut csv = Csv("\u{feff}".into());
        csv.row(header.map(Cell::Text));
        csv
    }

    pub fn row<const N: usize>(&mut self, cells: [Cell; N]) {
        for (i, cell) in cells.into_iter().enumerate() {
            if i > 0 {
                self.0.push(',');
            }
            match cell {
                Cell::Text(text) => self.text(text),
                Cell::Number(number) => self.0.push_str(&number.to_string()),
                Cell::Empty => {}
            }
        }
        self.0.push_str("\r\n");
    }

    /// A spreadsheet takes a text that begins as a formula for one: an apostrophe before it says that it is none.
    fn text(&mut self, text: &str) {
        let guard = if text.starts_with(['=', '+', '-', '@']) {
            "'"
        } else {
            ""
        };
        match text.contains([',', '"', '\r', '\n']) {
            true => self.0.extend(["\"", guard, &text.replace('"', "\"\""), "\""]),
            false => self.0.extend([guard, text]),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_quoted_where_it_must_be_and_is_never_a_formula() {
        let mut csv = Csv::new(["代码", "名称"]);
        csv.row(["*ST 甲".into(), "=1+1".into()]);
        csv.row(["a,\"b\"".into(), "-1,2".into()]);
        csv.row([346_000_000.5.into(), None::<f64>.into()]);
        let expected = "\u{feff}代码,名称\r\n*ST 甲,'=1+1\r\n\"a,\"\"b\"\"\",\"'-1,2\"\r\n346000000.5,\r\n";
        assert_eq!(String::from_utf8(csv.into_bytes()).unwrap(), expected);
    }
}
