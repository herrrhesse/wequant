//! Where the parts of a text are (jsontext/places.py): offsets as lines and columns an editor shows, columns in UTF-16
//! code units (a JS string's index + 1), and a formula's places carried back to the JSON string it was written in.

use std::collections::HashMap;

use super::Span;
use crate::models::TextPosition;
use crate::types::Loc;

/// A place longer than this many characters has no token: the editor underlines it, it is not quoted.
const MAX_TOKEN: usize = 80;

/// Where a value is, its key when it is an object's member, and where its own parts are.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub key: Option<Span>,
    pub value: Span,
    pub(super) parts: Parts,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Parts {
    None,
    Members(HashMap<String, Place>),
    Items(Vec<Place>),
}

/// The part of a member to underline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Its key and its value.
    Whole,
    Key,
    Value,
}

impl Place {
    fn part(&self, step: &Loc) -> Option<&Place> {
        match (&self.parts, step) {
            (Parts::Members(members), Loc::Key(key)) => members.get(key),
            (Parts::Items(items), Loc::Index(i)) => items.get(usize::try_from(*i).ok()?),
            _ => None,
        }
    }

    /// The place of the part at loc; None when loc is not written.
    pub fn find(&self, loc: &[Loc]) -> Option<&Place> {
        loc.iter().try_fold(self, |place, step| place.part(step))
    }

    /// The nearest written part at or around loc, and how many steps of loc it takes.
    fn nearest(&self, loc: &[Loc]) -> (&Place, usize) {
        let mut place = self;
        for (n, step) in loc.iter().enumerate() {
            match place.part(step) {
                Some(part) => place = part,
                None => return (place, n),
            }
        }
        (place, loc.len())
    }

    fn opening_bracket(&self) -> Span {
        (self.value.0, self.value.0 + 1)
    }

    /// The opening bracket of the object or list at loc, else of the nearest one written around it.
    pub fn opening(&self, loc: &[Loc]) -> Span {
        self.nearest(loc).0.opening_bracket()
    }

    /// Where loc is written. For a loc not written, the key of the nearest ancestor written (the opening bracket of a
    /// list item); the outermost brace when none is.
    pub fn at(&self, loc: &[Loc], part: Part) -> Span {
        let (place, steps) = self.nearest(loc);
        match place.key {
            _ if steps == 0 => place.opening_bracket(),
            Some(key) if steps < loc.len() || part == Part::Key => key,
            None if steps < loc.len() || part == Part::Key => place.opening_bracket(),
            Some(key) if part == Part::Whole => (key.0, place.value.1),
            _ => place.value,
        }
    }
}

/// A text's lines: offsets as (line, column), both from 1, \r\n, \r and \n each one break.
#[derive(Clone, Debug)]
pub struct Lines<'t> {
    text: &'t [char],
    starts: Vec<usize>,
    /// Whether a character takes two UTF-16 code units.
    astral: bool,
}

impl<'t> Lines<'t> {
    pub fn new(text: &'t [char]) -> Lines<'t> {
        let breaks = text.iter().enumerate().filter(|&(i, c)| match c {
            '\n' => true,
            '\r' => text.get(i + 1) != Some(&'\n'),
            _ => false,
        });
        Lines {
            starts: std::iter::once(0).chain(breaks.map(|(i, _)| i + 1)).collect(),
            astral: text.iter().any(|c| c.len_utf16() == 2),
            text,
        }
    }

    /// The line and column of an offset.
    pub fn at(&self, offset: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&start| start <= offset);
        let before = &self.text[self.starts[line - 1]..offset];
        let units = match self.astral {
            true => before.iter().map(|c| c.len_utf16()).sum(),
            false => before.len(),
        };
        (line, units + 1)
    }

    pub fn position(&self, (start, end): Span) -> TextPosition {
        let ((line, col), (end_line, end_col)) = (self.at(start), self.at(end));
        TextPosition {
            line: line as i64,
            col: col as i64,
            end_line: end_line as i64,
            end_col: end_col as i64,
            token: (start < end && end - start <= MAX_TOKEN).then(|| self.text[start..end].iter().collect()),
        }
    }
}

/// The offset of the line break after at, or of the text's end.
pub(super) fn line_end(text: &[char], at: usize) -> usize {
    text[at..]
        .iter()
        .position(|c| ['\n', '\r'].contains(c))
        .map_or(text.len(), |n| at + n)
}

/// For the string literal text[start:end] (quotes included): the offset in text where each character of its value
/// starts, then the closing quote's offset.
pub fn decoded_offsets(text: &[char], (start, end): Span) -> Vec<usize> {
    let is_unit = |i: usize, first: &[char], second: std::ops::RangeInclusive<char>| {
        text[i..end].starts_with(&['\\', 'u'])
            && first.contains(&text[i + 2])
            && second.contains(&text[i + 3].to_ascii_lowercase())
    };
    let (mut found, mut i) = (Vec::new(), start + 1);
    while i < end - 1 {
        found.push(i);
        i += match (text[i], text[i + 1]) {
            ('\\', 'u') if is_unit(i, &['d', 'D'], '8'..='b') && is_unit(i + 6, &['d', 'D'], 'c'..='f') => 12,
            ('\\', 'u') => 6,
            ('\\', _) => 2,
            _ => 1,
        };
    }
    found.push(end - 1);
    found
}

/// The offsets in a formula's text of a place inside it (its lines split at \n, columns in UTF-16 units).
pub fn formula_offsets(formula: &[char], place: &TextPosition) -> Span {
    let breaks = formula.iter().enumerate().filter(|(_, c)| **c == '\n');
    let starts: Vec<usize> = std::iter::once(0).chain(breaks.map(|(i, _)| i + 1)).collect();
    let offset = |line: i64, col: i64| {
        let mut at = starts[(line as usize).min(starts.len()) - 1];
        let mut units = col - 1;
        while units > 0 && formula.get(at).is_some_and(|c| *c != '\n') {
            units -= formula[at].len_utf16() as i64;
            at += 1;
        }
        at
    };
    (offset(place.line, place.col), offset(place.end_line, place.end_col))
}
