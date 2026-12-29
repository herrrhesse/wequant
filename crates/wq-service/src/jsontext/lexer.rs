//! The text's tokens (jsontext/syntax.py _Lexer): a slip the reading can step over is kept, and the token read as what
//! it means.

use wq_store::pytext::quoted;
use wq_store::pyunicode::{decimal, is_space};

use super::places::line_end;
use super::{Slip, Span, Word, number};
use crate::pyfmt::is_word;
use crate::pyjson::{PyValue, dumps_scalar};

/// The characters of an escape such as \u4e2d.
pub(super) const UNICODE_ESCAPE: usize = 6;

/// Full-width punctuation and the ASCII it is read as.
const WIDE: &[(char, char)] = &[
    ('，', ','),
    ('：', ':'),
    ('［', '['),
    ('］', ']'),
    ('｛', '{'),
    ('｝', '}'),
    ('、', ','),
];
/// Full-width, no-break and other wide spaces.
const WIDE_SPACES: &str = "\u{3000}\u{a0}\u{2002}\u{2003}\u{2009}\u{feff}";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// One of { } [ ] : and the comma.
    Mark(char),
    /// A string, a number, true, false or null.
    Value(PyValue),
    End,
    /// Where a slip ended the reading.
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Token {
    pub kind: Kind,
    pub span: Span,
}

/// A text's tokens, the last one End, or Stop at a slip the reading cannot step over.
#[derive(Debug, Default)]
pub(super) struct Tokens {
    pub found: Vec<Token>,
    /// The slips stepped over.
    pub slips: Vec<Slip>,
    /// The slip that stopped the reading.
    pub stop: Option<Slip>,
}

pub(super) fn tokens(text: &[char]) -> Tokens {
    let mut lexer = Lexer {
        text,
        tokens: Vec::new(),
        slips: Vec::new(),
    };
    let stop = lexer.run().err();
    let (kind, span) = match &stop {
        Some(slip) => (Kind::Stop, slip.span),
        None => (Kind::End, (text.len(), text.len())),
    };
    lexer.add(kind, span);
    Tokens {
        found: lexer.tokens,
        slips: lexer.slips,
        stop,
    }
}

struct Lexer<'t> {
    text: &'t [char],
    tokens: Vec<Token>,
    slips: Vec<Slip>,
}

/// The offset after what was read, or the slip that ends the reading.
type Next = Result<usize, Slip>;

impl Lexer<'_> {
    fn run(&mut self) -> Result<(), Slip> {
        let mut at = usize::from(self.text.first() == Some(&'\u{feff}')); // a byte order mark reads as nothing
        while at < self.text.len() {
            let next = self.token(at)?;
            assert!(next > at, "the lexer moves on"); // else it would add tokens until the memory is full
            at = next;
        }
        Ok(())
    }

    fn add(&mut self, kind: Kind, span: Span) {
        self.tokens.push(Token { kind, span });
    }

    fn starts_with(&self, at: usize, word: &str) -> bool {
        word.chars().enumerate().all(|(i, c)| self.text.get(at + i) == Some(&c))
    }

    fn slice(&self, span: Span) -> String {
        self.text[span.0..span.1].iter().collect()
    }

    /// The offset of the first character from at on that is not one of blanks.
    fn after(&self, at: usize, blanks: &[char]) -> usize {
        self.text[at..]
            .iter()
            .position(|c| !blanks.contains(c))
            .map_or(self.text.len(), |n| at + n)
    }

    /// The token or slip at at.
    fn token(&mut self, at: usize) -> Next {
        let here = (at, at + 1);
        match self.text[at] {
            ' ' | '\t' | '\n' | '\r' => return Ok(at + 1),
            c @ ('{' | '}' | '[' | ']' | ':' | ',') => {
                self.add(Kind::Mark(c), here);
                return Ok(at + 1);
            }
            '`' => {
                if let Some(end) = self.fence(at) {
                    return Ok(end);
                }
            }
            '/' if self.starts_with(at, "//") || self.starts_with(at, "/*") => return Ok(self.comment(at)),
            '"' => return self.string(at),
            c @ ('“' | '‘' | '”' | '’' | '\'') => return self.quoted(at, c),
            c if WIDE_SPACES.contains(c) => {
                self.slips
                    .push(Slip::new("json_wide_space", here).with("char", c).fixed(" "));
                return Ok(at + 1);
            }
            c => {
                if let Some(&(_, ascii)) = WIDE.iter().find(|(wide, _)| *wide == c) {
                    self.slips.push(wide(at, c, ascii));
                    self.add(Kind::Mark(ascii), here);
                    return Ok(at + 1);
                }
            }
        }
        if let Some(end) = number::end(self.text, at) {
            return Ok(self.number((at, end)));
        }
        let negative = self.text[at] == '-';
        match self.word_end(at + usize::from(negative)) {
            Some(end) if !negative => Ok(self.word(at, end)),
            Some(end) if literal(&self.slice((at + 1, end))).is_some() => Ok(self.word(at, end)),
            _ => Err(Slip::new("json_unexpected", here)
                .with("char", self.text[at])
                .with("wanted", Word::None)),
        }
    }

    /// The rest of a line that starts with a chat's code fence at at.
    fn fence(&mut self, at: usize) -> Option<usize> {
        let blanks = self.text[..at]
            .iter()
            .rev()
            .take_while(|c| [' ', '\t'].contains(c))
            .count();
        let starts_line = at == blanks || ['\n', '\r'].contains(&self.text[at - blanks - 1]);
        if !starts_line || !self.starts_with(at, "```") {
            return None;
        }
        let end = line_end(self.text, at);
        let kept = self.text[at..end]
            .iter()
            .rposition(|&c| !is_space(c))
            .map_or(at, |n| at + n + 1);
        let fence = Slip::new("json_code_fence", (at, kept)).with("fence", self.slice((at, kept)));
        self.slips.push(fence.fixed(""));
        Some(end)
    }

    fn comment(&mut self, at: usize) -> usize {
        let end = if self.text[at + 1] == '/' {
            line_end(self.text, at)
        } else {
            (at + 2..self.text.len())
                .find(|&i| self.starts_with(i, "*/"))
                .map_or(self.text.len(), |i| i + 2)
        };
        self.slips.push(Slip::new("json_comment", (at, end)).fixed(""));
        end
    }

    /// A double-quoted string with raw line breaks, control characters or bad escapes, each a slip.
    fn string(&mut self, at: usize) -> Next {
        let unclosed = || Slip::new("json_unclosed_string", (at, at + 1));
        let (mut value, mut i) = (String::new(), at + 1);
        loop {
            match *self.text.get(i).ok_or_else(unclosed)? {
                '"' => break,
                '\\' => {
                    i = self.escape(i, &mut value);
                    continue;
                }
                c @ ('\r' | '\n') => {
                    let end = i + if c == '\r' && self.text.get(i + 1) == Some(&'\n') {
                        2
                    } else {
                        1
                    };
                    if self.starts_member(end) {
                        return Err(unclosed()); // the next line starts a member: this string was never closed
                    }
                    self.slips.push(Slip::new("json_raw_newline", (i, end)).fixed("\\n"));
                    value.push('\n');
                    i = end;
                    continue;
                }
                c @ '\0'..'\x20' => {
                    let fixed = quoted(&c.to_string());
                    let slip = Slip::new("json_control_char", (i, i + 1)).with("code", Word::Number(c as usize));
                    self.slips.push(slip.fixed(fixed.trim_matches('"')));
                    value.push(c);
                }
                c => value.push(c),
            }
            i += 1;
        }
        self.add(Kind::Value(PyValue::Str(value)), (at, i + 1));
        Ok(i + 1)
    }

    /// Whether a line starts at at with a key and its colon.
    fn starts_member(&self, at: usize) -> bool {
        let blanks = [' ', '\t'];
        let key = self.after(at, &blanks);
        if self.text.get(key) != Some(&'"') {
            return false;
        }
        let end = self.text[key + 1..].iter().position(|c| ['"', '\r', '\n'].contains(c));
        let Some(end) = end.map(|n| key + 1 + n).filter(|&end| self.text[end] == '"') else {
            return false;
        };
        matches!(self.text.get(self.after(end + 1, &blanks)), Some(':' | '：'))
    }

    /// The escape at i appended to value; the offset after it.
    fn escape(&mut self, i: usize, value: &mut String) -> usize {
        let Some(&next) = self.text.get(i + 1) else {
            return i + 1; // the text ends here, so its string is refused as unclosed
        };
        let meant = match next {
            '"' | '\\' | '/' => Some(next),
            'b' => Some('\x08'),
            'f' => Some('\x0c'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            _ => None,
        };
        if let Some(c) = meant {
            value.push(c);
            return i + 2;
        }
        let Some(unit) = self.code_unit(i) else {
            let slip = Slip::new("json_bad_escape", (i, i + 2));
            self.slips.push(slip.with("escape", self.slice((i, i + 2))));
            value.push(next);
            return i + 2;
        };
        let end = i + UNICODE_ESCAPE;
        let pair = self
            .code_unit(end)
            .and_then(|low| char::decode_utf16([unit, low]).next()?.ok());
        match (char::from_u32(unit.into()), pair) {
            (Some(c), _) => value.push(c),
            (None, Some(c)) => {
                value.push(c);
                return end + UNICODE_ESCAPE;
            }
            (None, None) => {
                let written = self.slice((i, end));
                value.push_str(&written); // as written: two keys of other halves are not the same key
                self.slips
                    .push(Slip::new("json_bad_escape", (i, end)).with("escape", written));
            }
        }
        end
    }

    /// The UTF-16 code unit of an escape \uXXXX at i.
    fn code_unit(&self, i: usize) -> Option<u16> {
        let digits = self.text.get(i + 2..i + UNICODE_ESCAPE)?;
        if !self.starts_with(i, "\\u") || !digits.iter().all(char::is_ascii_hexdigit) {
            return None;
        }
        u16::from_str_radix(&digits.iter().collect::<String>(), 16).ok()
    }

    /// A string in single or full-width quotes, read to its closing quote on the same line.
    fn quoted(&mut self, at: usize, opening: char) -> Next {
        let closers: &[char] = match opening {
            '“' => &['”', '“', '"'],
            '‘' => &['’', '‘', '\''],
            _ => &[opening],
        };
        let line = &self.text[at + 1..line_end(self.text, at)];
        let Some(end) = line.iter().position(|c| closers.contains(c)).map(|n| at + 1 + n) else {
            return Err(Slip::new("json_unclosed_string", (at, at + 1)));
        };
        let content = self.slice((at + 1, end));
        if opening == '\'' {
            self.slips
                .push(Slip::new("json_single_quote", (at, end + 1)).fixed(quoted(&content)));
        } else {
            let wide_ones = [at, end].into_iter().filter(|&i| self.text[i] != '"');
            let slips: Vec<Slip> = wide_ones.map(|i| wide(i, self.text[i], '"')).collect();
            self.slips.extend(slips);
        }
        self.add(Kind::Value(PyValue::Str(content)), (at, end + 1));
        Ok(end + 1)
    }

    /// A number, JSON's or one it writes otherwise (.5, 01, +1, 0x10, 10%), read as what it means.
    fn number(&mut self, span: Span) -> usize {
        let raw = self.slice(span);
        let json = number::is_json(&raw);
        let read = if json {
            Some(number::value(&raw))
        } else {
            number::loose(&raw)
        };
        let endless = matches!(read, Some(PyValue::Float(x)) if !x.is_finite());
        // what runs on after a JSON number is the slip there, not the number
        let runs_on = self
            .text
            .get(span.1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || ['_', '.'].contains(c));
        if !json || (endless && !runs_on) {
            // JSON has no way to write a number too large, 01e999 say
            let fixed = read.as_ref().filter(|_| !json && !endless).map(dumps_scalar);
            let slip = Slip::new("json_bad_number", span)
                .with("number", raw)
                .with("fixed", fixed.clone());
            self.slips.push(Slip {
                replacement: fixed,
                ..slip
            });
        }
        self.add(Kind::Value(read.unwrap_or(PyValue::Null)), span);
        span.1
    }

    /// The offset after the word that starts at at; None when none does.
    fn word_end(&self, at: usize) -> Option<usize> {
        let first = *self.text.get(at)?;
        if !is_word(first) || decimal(first).is_some() {
            return None;
        }
        let rest = self.text[at..].iter().position(|&c| c != '$' && !is_word(c));
        Some(rest.map_or(self.text.len(), |n| at + n))
    }

    /// A word without quotes: a literal, one JSON spells otherwise, or a key or a text that needs quotes.
    fn word(&mut self, at: usize, end: usize) -> usize {
        let (span, spelled) = ((at, end), self.slice((at, end)));
        let own = match spelled.as_str() {
            "true" => Some(PyValue::Bool(true)),
            "false" => Some(PyValue::Bool(false)),
            "null" => Some(PyValue::Null),
            _ => None,
        };
        if let Some(value) = own {
            self.add(Kind::Value(value), span);
            return end;
        }
        if let Some((fixed, value)) = literal(spelled.trim_start_matches('-')) {
            let fixed = fixed.map(str::to_string);
            let slip = Slip::new("json_bad_literal", span)
                .with("word", spelled)
                .with("fixed", fixed.clone());
            self.slips.push(Slip {
                replacement: fixed,
                ..slip
            });
            self.add(Kind::Value(value), span);
            return end;
        }
        let next = self.text.get(self.after(end, &[' ', '\t']));
        let code = match next {
            Some(':' | '：') => "json_unquoted_key",
            _ => "json_unquoted_text",
        };
        self.slips.push(
            Slip::new(code, span)
                .with("word", spelled.clone())
                .fixed(quoted(&spelled)),
        );
        self.add(Kind::Value(PyValue::Str(spelled)), span);
        end
    }
}

/// Full-width punctuation at at, which JSON writes as ascii.
fn wide(at: usize, c: char, ascii: char) -> Slip {
    let slip = Slip::new("json_wide_punctuation", (at, at + 1));
    slip.with("char", c).with("ascii", ascii).fixed(ascii)
}

/// A word JSON lacks: the JSON it means (None when none) and the value read on.
fn literal(word: &str) -> Option<(Option<&'static str>, PyValue)> {
    Some(match word {
        "True" | "TRUE" => (Some("true"), PyValue::Bool(true)),
        "False" | "FALSE" => (Some("false"), PyValue::Bool(false)),
        "None" | "NULL" | "Null" | "undefined" | "nil" => (Some("null"), PyValue::Null),
        "NaN" | "nan" | "Infinity" | "inf" | "Inf" => (None, PyValue::Null),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_offered_as_json_writes_it_unless_it_is_too_large() {
        for (written, offered) in [
            ("01.5", Some("1.5")),
            ("+2", Some("2")),
            ("01e999", None),
            ("-01e999", None),
        ] {
            let text: Vec<char> = format!("[{written}]").chars().collect();
            let slips = tokens(&text).slips;
            let offers: Vec<_> = slips
                .iter()
                .map(|slip| (slip.code, slip.replacement.as_deref()))
                .collect();
            assert_eq!(offers, [("json_bad_number", offered)], "{written}");
        }
    }
}
