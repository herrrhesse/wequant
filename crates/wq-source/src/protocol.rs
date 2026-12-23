//! BaoStock's wire format, as the baostock 0.9.4 Python package speaks it (baostock/common/contants.py,
//! data/messageheader.py, util/socketutil.py and the query modules).
//!
//! A request is one line of UTF-8:
//!
//! ```text
//! 00.9.40 \x01 <type, 2 chars> \x01 <body length, 10 digits> <body> \x01 <CRC32> \n
//! ```
//!
//! The header is 21 characters. The body's fields are separated by \x01; its length counts characters (Python's
//! `len(str)`), not bytes. The CRC32 is the decimal `zlib.crc32` of the UTF-8 bytes of header and body together.
//!
//! A reply is read until the bytes received end with `<![CDATA[]]>\n`. Its first 21 bytes are a header of the same
//! shape. For the message types in [`COMPRESSED_TYPES`] the next `<length>` bytes are a zlib stream holding the body;
//! otherwise the body is the rest of the reply, trailer included, as text. The Python query functions then cut the body
//! differently (see [`reply_body`]) and split it on \x01: field 0 is the error code ("0" for success), field 1 the
//! message, and the data and field names sit at positions that depend on the query.

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::error::{Error, Result};

/// The Python package this client speaks as: the rows it brings say so (baostock@0.9.4).
pub const PACKAGE_VERSION: &str = "0.9.4";
/// `BAOSTOCK_CLIENT_VERSION`: the version every request header carries.
pub const CLIENT_VERSION: &str = "00.9.40";
/// `BAOSTOCK_SERVER_IP`: the server without an API key.
pub const PUBLIC_HOST: &str = "public-api.baostock.com";
/// `BAOSTOCK_VIP_SERVER_IP`: the server for an API key that starts with `bs-`.
pub const VIP_HOST: &str = "vip-api.baostock.com";
/// `BAOSTOCK_SERVER_PORT`, the same for both servers.
pub const PORT: u16 = 10030;
/// `MESSAGE_SPLIT`: the separator of header and body fields.
pub const SPLIT: char = '\x01';
/// `MESSAGE_HEADER_LENGTH`.
pub const HEADER_LEN: usize = 21;
/// `MESSAGE_HEADER_BODYLENGTH`: the body length is zero-padded to this many digits.
pub const LENGTH_DIGITS: usize = 10;
/// What every reply ends with.
pub const TRAILER: &[u8] = b"<![CDATA[]]>\n";
/// `BAOSTOCK_PER_PAGE_COUNT`: rows per page. A page of exactly this many rows means another page may follow.
pub const PAGE_ROWS: usize = 2000;
/// `BSERR_SUCCESS`.
pub const SUCCESS: &str = "0";
/// `BSERR_NO_LOGIN` (用户未登陆): the session is gone, usually because the same account logged in elsewhere.
pub const NOT_LOGGED_IN: &str = "10001001";
/// `COMPRESSED_MESSAGE_TYPE_TUPLE`: reply types whose body is a zlib stream.
pub const COMPRESSED_TYPES: [&str; 4] = [
    msg_type::K_DATA_PLUS_RESPONSE,
    msg_type::DAILY_K_ASTOCK_RESPONSE,
    msg_type::DAILY_K_ETF_RESPONSE,
    msg_type::DAILY_ADJUST_FACTOR_RESPONSE,
];

/// The message types wq-source sends and receives (`MESSAGE_TYPE_*`).
pub mod msg_type {
    pub const LOGIN_REQUEST: &str = "00";
    pub const LOGIN_RESPONSE: &str = "01";
    pub const LOGOUT_REQUEST: &str = "02";
    pub const LOGOUT_RESPONSE: &str = "03";
    pub const EXCEPTION: &str = "04";
    pub const ADJUST_FACTOR_REQUEST: &str = "15";
    pub const ADJUST_FACTOR_RESPONSE: &str = "16";
    pub const TRADE_DATES_REQUEST: &str = "33";
    pub const TRADE_DATES_RESPONSE: &str = "34";
    pub const ALL_STOCK_REQUEST: &str = "35";
    pub const ALL_STOCK_RESPONSE: &str = "36";
    pub const STOCK_BASIC_REQUEST: &str = "45";
    pub const STOCK_BASIC_RESPONSE: &str = "46";
    pub const HS300_REQUEST: &str = "61";
    pub const HS300_RESPONSE: &str = "62";
    pub const ZZ500_REQUEST: &str = "65";
    pub const ZZ500_RESPONSE: &str = "66";
    pub const K_DATA_PLUS_REQUEST: &str = "95";
    pub const K_DATA_PLUS_RESPONSE: &str = "96";
    pub const DAILY_K_ASTOCK_REQUEST: &str = "98";
    pub const DAILY_K_ASTOCK_RESPONSE: &str = "99";
    pub const DAILY_K_ETF_RESPONSE: &str = "9B";
    pub const DAILY_ADJUST_FACTOR_REQUEST: &str = "9C";
    pub const DAILY_ADJUST_FACTOR_RESPONSE: &str = "9D";
}

/// `to_message_header`: version, type and the body length in characters, zero-padded to 10 digits.
pub fn header(msg_type: &str, body: &str) -> String {
    format!(
        "{CLIENT_VERSION}{SPLIT}{msg_type}{SPLIT}{:0width$}",
        body.chars().count(),
        width = LENGTH_DIGITS
    )
}

/// The decimal `zlib.crc32` of `bytes`.
pub fn crc32(bytes: &[u8]) -> String {
    crc32fast::hash(bytes).to_string()
}

/// A request as sent: header, body, \x01, the CRC32 of header and body, \n.
pub fn encode_request(msg_type: &str, body: &str) -> Vec<u8> {
    let head_body = header(msg_type, body) + body;
    let crc = crc32(head_body.as_bytes());
    format!("{head_body}{SPLIT}{crc}\n").into_bytes()
}

/// A reply is complete when the bytes received so far end with the trailer (socketutil.send_msg).
pub fn is_complete(received: &[u8]) -> bool {
    received.ends_with(TRAILER)
}

/// A reply's header fields: version, message type and body length (as text; only compressed replies use it).
pub fn reply_header(frame: &[u8]) -> Result<Vec<&str>> {
    let head = frame
        .get(..HEADER_LEN)
        .ok_or_else(|| Error::protocol(format!("{} bytes, no header", frame.len())))?;
    let head = std::str::from_utf8(head).map_err(|_| Error::protocol("header is not UTF-8"))?;
    let parts: Vec<&str> = head.split(SPLIT).collect();
    if parts.len() < 3 {
        return Err(Error::protocol(format!("header {head:?} has {} fields", parts.len())));
    }
    Ok(parts)
}

/// How a query function cuts the reply text after the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// `receive_data[MESSAGE_HEADER_LENGTH:-1]`: the last character is dropped (most queries and every next page).
    DropLast,
    /// `receive_data[MESSAGE_HEADER_LENGTH:len(receive_data)]`: everything is kept (query_daily_history_k_AStock and
    /// query_daily_adjust_factor).
    Keep,
}

/// A reply's body text, as the Python query function sees it before splitting on \x01.
///
/// Compressed types: the zlib stream in the `length` bytes after the header, decompressed (bytes after the end of
/// the stream are ignored, as `zlib.decompress` ignores them). Other types: the whole reply decoded as UTF-8,
/// trailer included, minus the header. Then `cut` applies.
pub fn reply_body(frame: &[u8], cut: Cut) -> Result<String> {
    let parts = reply_header(frame)?;
    let mut body = if COMPRESSED_TYPES.contains(&parts[1]) {
        let length: usize = parts[2]
            .trim()
            .parse()
            .map_err(|_| Error::protocol(format!("body length {:?}", parts[2])))?;
        let end = HEADER_LEN.saturating_add(length).min(frame.len());
        inflate(&frame[HEADER_LEN..end])?
    } else {
        let text = std::str::from_utf8(frame).map_err(|_| Error::protocol("reply is not UTF-8"))?;
        text[HEADER_LEN..].to_string()
    };
    if cut == Cut::DropLast {
        body.pop();
    }
    Ok(body)
}

/// A zlib stream decompressed into text.
fn inflate(stream: &[u8]) -> Result<String> {
    let mut bytes = Vec::new();
    ZlibDecoder::new(stream)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::protocol(format!("zlib: {e}")))?;
    String::from_utf8(bytes).map_err(|_| Error::protocol("decompressed body is not UTF-8"))
}

/// Python's `str.isspace()`: Rust's White_Space plus the four information separators U+001C..U+001F.
pub fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `str.strip()`.
pub fn py_strip(text: &str) -> &str {
    text.trim_matches(is_py_space)
}

/// ResultData.setFields: the comma-separated field names, each stripped.
pub fn parse_fields(text: &str) -> Vec<String> {
    text.split(',').map(|f| py_strip(f).to_string()).collect()
}

/// ResultData.setData: the rows of the data field. Blank text is no rows. Otherwise every whitespace character is
/// removed first, inside strings too (`"".join(receive_data.split())`), and the rest is JSON whose `record` is a list
/// of rows, each a list of strings.
pub fn parse_rows(text: &str) -> Result<Vec<Vec<String>>> {
    if py_strip(text).is_empty() {
        return Ok(Vec::new());
    }
    let squeezed: String = text.chars().filter(|&c| !is_py_space(c)).collect();
    let value: serde_json::Value =
        serde_json::from_str(&squeezed).map_err(|e| Error::protocol(format!("data is not JSON: {e}")))?;
    let records = value
        .get("record")
        .ok_or_else(|| Error::protocol("data has no record"))?
        .as_array()
        .ok_or_else(|| Error::protocol("record is not a list"))?;
    records
        .iter()
        .map(|row| {
            row.as_array()
                .ok_or_else(|| Error::protocol("a record row is not a list"))?
                .iter()
                .map(|cell| {
                    cell.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| Error::protocol(format!("cell {cell} is not text")))
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    #[test]
    fn requests_match_the_python_client_byte_for_byte() {
        // Expected values from baostock 0.9.4: to_message_header, zlib.crc32 and send_msg's "\n".
        let login = encode_request("00", "login\x01anonymous\x01123456\x010");
        assert_eq!(
            login,
            b"00.9.40\x0100\x010000000024login\x01anonymous\x01123456\x010\x011790200140\n".to_vec()
        );
        // The length counts characters, not bytes.
        assert_eq!(header("45", "a\x01\u{4e2d}"), "00.9.40\x0145\x010000000003");
    }

    #[test]
    fn python_whitespace() {
        let python: Vec<u32> = vec![
            0x9, 0xa, 0xb, 0xc, 0xd, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003,
            0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000,
        ];
        let rust: Vec<u32> = (0..=0x10ffff)
            .filter_map(char::from_u32)
            .filter(|&c| is_py_space(c))
            .map(u32::from)
            .collect();
        assert_eq!(rust, python);
    }

    #[test]
    fn rows_lose_every_whitespace_character_before_json() {
        let text = "{\"record\": [[\"sh.600000\", \"甲 乙\u{3000}丙\", \"\\u3000\"],\n [\"\", \"x\", \"y\"]]}";
        let rows = parse_rows(text).unwrap();
        assert_eq!(rows, vec![vec!["sh.600000", "甲乙丙", "\u{3000}"], vec!["", "x", "y"]]);
        assert!(parse_rows(" \n").unwrap().is_empty());
        assert!(parse_rows("{\"record\":[]}").unwrap().is_empty());
        assert!(matches!(parse_rows("{\"rows\":[]}"), Err(Error::Protocol(_))));
        assert!(matches!(parse_rows("{\"record\":[[1]]}"), Err(Error::Protocol(_))));
        assert_eq!(parse_fields(" date, code ,"), vec!["date", "code", ""]);
        assert_eq!(parse_fields(""), vec![""]);
    }

    fn frame(msg_type: &str, body: &[u8], length: usize) -> Vec<u8> {
        let mut frame = format!("00.9.40\x01{msg_type}\x01{length:010}").into_bytes();
        frame.extend_from_slice(body);
        frame.extend_from_slice(TRAILER);
        frame
    }

    #[test]
    fn bodies_are_cut_as_the_python_query_functions_cut_them() {
        let plain = frame("34", b"0\x01success\x01x", 0);
        assert_eq!(
            reply_body(&plain, Cut::DropLast).unwrap(),
            "0\x01success\x01x<![CDATA[]]>"
        );
        assert_eq!(
            reply_body(&plain, Cut::Keep).unwrap(),
            "0\x01success\x01x<![CDATA[]]>\n"
        );

        let mut zipped = ZlibEncoder::new(Vec::new(), Compression::default());
        zipped.write_all("0\x01成功\x01x\x011234".as_bytes()).unwrap();
        let zipped = zipped.finish().unwrap();
        let packed = frame("96", &zipped, zipped.len());
        assert_eq!(reply_body(&packed, Cut::DropLast).unwrap(), "0\x01成功\x01x\x01123");
        assert_eq!(reply_body(&packed, Cut::Keep).unwrap(), "0\x01成功\x01x\x011234");
        // A length past the stream takes the trailer along, which zlib ignores, as Python's zlib.decompress does.
        let long = frame("96", &zipped, zipped.len() + 5);
        assert_eq!(reply_body(&long, Cut::Keep).unwrap(), "0\x01成功\x01x\x011234");
        // A cut stream is an error.
        let short = frame("96", &zipped, zipped.len() - 3);
        assert!(matches!(reply_body(&short, Cut::Keep), Err(Error::Protocol(_))));
        let garbled = frame("99", b"not zlib", 8);
        assert!(matches!(reply_body(&garbled, Cut::Keep), Err(Error::Protocol(_))));
        assert!(matches!(reply_body(b"00.9.40", Cut::Keep), Err(Error::Protocol(_))));
    }
}
