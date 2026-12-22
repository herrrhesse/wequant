//! Strategy code (S4.9; wequant/jsontext): strict JSON text read with the place of every key and value, and the slips
//! people make pasting it from a chat named one by one; places as the lines and UTF-16 columns an editor shows.
//!
//! A slip the reading can step over (it knows what was meant) is kept and the reading goes on, so that all of them are
//! reported at once; one it cannot ends the reading. Either way the text is refused: nothing is ever fixed silently.

mod lexer;
mod number;
mod places;
mod reader;

pub use number::{MAX_DIGITS, is_json as is_json_number};
pub use places::{Lines, Part, Place, decoded_offsets, formula_offsets};
pub use reader::parse;

/// The most objects and lists nested in one another.
pub const MAX_DEPTH: usize = 200;

/// Offsets into the text in characters, the end just after the last one.
pub type Span = (usize, usize);

/// A mistake in the text: its code, where it is, the words of its sentence and the text that fixes it (None: no fix to
/// offer; "" takes the text away).
#[derive(Clone, Debug, PartialEq)]
pub struct Slip {
    pub code: &'static str,
    pub span: Span,
    pub words: Vec<(&'static str, Word)>,
    pub replacement: Option<String>,
}

/// A word of a slip's sentence.
#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    None,
    Text(String),
    Number(usize),
    /// An offset into the text, which the sentence gives as its line.
    LineOf(usize),
}

impl From<&str> for Word {
    fn from(text: &str) -> Word {
        Word::Text(text.to_string())
    }
}

impl From<String> for Word {
    fn from(text: String) -> Word {
        Word::Text(text)
    }
}

impl From<char> for Word {
    fn from(c: char) -> Word {
        Word::Text(c.to_string())
    }
}

impl From<Option<String>> for Word {
    fn from(text: Option<String>) -> Word {
        text.map_or(Word::None, Word::Text)
    }
}

impl Slip {
    fn new(code: &'static str, span: Span) -> Slip {
        Slip {
            code,
            span,
            words: Vec::new(),
            replacement: None,
        }
    }

    /// The slip with one more word in its sentence.
    fn with(mut self, name: &'static str, word: impl Into<Word>) -> Slip {
        self.words.push((name, word.into()));
        self
    }

    /// The slip with the text that fixes it.
    fn fixed(mut self, replacement: impl Into<String>) -> Slip {
        self.replacement = Some(replacement.into());
        self
    }

    /// Whether it is half a surrogate pair written as an escape, which only the App names
    /// (app_only::DIFFERENT_ANSWERS, json_bad_escape): Python fails on the text, or passes over it.
    pub fn is_half_character(&self) -> bool {
        self.code == "json_bad_escape" && self.span.1 - self.span.0 == lexer::UNICODE_ESCAPE
    }
}
