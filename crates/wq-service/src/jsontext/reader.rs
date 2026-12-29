//! A value from the text's tokens, with the place of each of its parts (jsontext/syntax.py _Reader).

use std::collections::HashMap;

use super::lexer::{Kind, Token, Tokens, tokens};
use super::places::{Parts, Place};
use super::{MAX_DEPTH, Slip, Span, Word};
use crate::pyjson::PyValue;

/// The text read: its value and where each part of it is, or the slips that refuse it, in the text's order.
pub type Parsed = Result<(PyValue, Place), Vec<Slip>>;

/// text read as one JSON value, with every slip found up to the first that ends the reading; refused unread beyond max
/// characters.
pub fn parse(text: &[char], max: usize) -> Parsed {
    if text.len() > max {
        let slip = Slip::new("code_too_long", (0, 0)).with("n", Word::Number(text.len()));
        return Err(vec![slip.with("max", Word::Number(max))]);
    }
    let mut reader = Reader {
        text,
        tokens: tokens(text),
        at: 0,
    };
    let read = reader.read();
    let Tokens { mut slips, stop, .. } = reader.tokens;
    match read {
        Ok(value) if slips.is_empty() && stop.is_none() => return Ok(value),
        Ok(_) => slips.extend(stop),
        Err(stopped) => {
            let Stopped { at, own } = *stopped;
            slips.retain(|slip| slip.span.0 < at);
            slips.extend(own.or(stop));
        }
    }
    slips.sort_by_key(|slip| slip.span);
    Err(slips)
}

/// The reading ended at an offset, at a slip of its own or at the one that stopped the tokens.
struct Stopped {
    at: usize,
    own: Option<Slip>,
}

impl From<Slip> for Box<Stopped> {
    fn from(slip: Slip) -> Box<Stopped> {
        Box::new(Stopped {
            at: slip.span.0,
            own: Some(slip),
        })
    }
}

/// The error is boxed for the stack: a debug build keeps several copies of a result at every level of nesting.
type Reading<T> = Result<T, Box<Stopped>>;

struct Reader<'t> {
    text: &'t [char],
    tokens: Tokens,
    at: usize,
}

impl Reader<'_> {
    fn read(&mut self) -> Reading<(PyValue, Place)> {
        if self.peek().kind == Kind::End && self.tokens.slips.is_empty() {
            return Err(Slip::new("json_empty", (0, self.text.len())).into());
        }
        if self.peek().kind == Kind::End {
            return Ok((PyValue::Null, place(None, (0, 0), Parts::None)));
        }
        let (value, place) = self.value(None, 0)?;
        let extra = self.peek();
        if !matches!(extra.kind, Kind::End | Kind::Stop) {
            let slip = Slip::new("json_extra", extra.span);
            return Err(slip.with("line", Word::LineOf(place.value.1)).into());
        }
        Ok((value, place))
    }

    fn peek(&self) -> &Token {
        &self.tokens.found[self.at]
    }

    fn is_next(&self, mark: char) -> bool {
        self.peek().kind == Kind::Mark(mark)
    }

    /// Whether a value starts here.
    fn starts_value(&self) -> bool {
        matches!(self.peek().kind, Kind::Mark('{' | '[') | Kind::Value(_))
    }

    /// The next token, passed unless it is the last one.
    fn take(&mut self) -> Token {
        let token = self.peek().clone();
        if !matches!(token.kind, Kind::End | Kind::Stop) {
            self.at += 1;
        }
        token
    }

    fn value(&mut self, key: Option<Span>, depth: usize) -> Reading<(PyValue, Place)> {
        let token = self.take();
        let (value, parts) = match token.kind {
            Kind::Mark('{' | '[') if depth >= MAX_DEPTH => return Err(too_deep(token.span)),
            Kind::Mark('{') => self.object(token.span, depth)?,
            Kind::Mark('[') => self.array(token.span, depth)?,
            Kind::Value(value) => (value, Parts::None),
            _ => return Err(self.unexpected(&token, "value")),
        };
        let end = self.tokens.found[self.at - 1].span.1;
        Ok((value, place(key, (token.span.0, end), parts)))
    }

    fn object(&mut self, opening: Span, depth: usize) -> Reading<(PyValue, Parts)> {
        let mut pairs: Vec<(String, PyValue)> = Vec::new();
        let mut places: HashMap<String, Place> = HashMap::new();
        while !self.is_next('}') {
            let (name, key) = self.key(opening, &places)?;
            let (value, place) = self.value(Some(key), depth + 1)?;
            places.entry(name.clone()).or_insert(place); // a repeated key is a slip that names the first
            pairs.push((name, value));
            if !self.goes_on(('{', opening))? {
                return Ok((PyValue::Dict(pairs), Parts::Members(places)));
            }
        }
        self.take();
        Ok((PyValue::Dict(pairs), Parts::Members(places)))
    }

    /// The next member's key and its colon; places: those of the members before it. A function of its own, as a debug
    /// build would hold its variables once per level.
    fn key(&mut self, opening: Span, places: &HashMap<String, Place>) -> Reading<(String, Span)> {
        let name = match &self.peek().kind {
            Kind::Value(PyValue::Str(name)) => name.clone(),
            _ => return Err(self.not_followed(('{', opening), "key")),
        };
        let key = self.take().span;
        if let Some(first) = places.get(&name).and_then(|place| place.key) {
            let slip = Slip::new("json_duplicate_key", key).with("key", name.clone());
            self.tokens.slips.push(slip.with("first_line", Word::LineOf(first.0)));
        }
        if self.is_next(':') {
            self.take();
        } else if self.starts_value() {
            let slip = Slip::new("json_missing_colon", key).with("key", name.clone());
            self.tokens.slips.push(slip);
        } else {
            return Err(self.unexpected(self.peek(), "colon"));
        }
        Ok((name, key))
    }

    fn array(&mut self, opening: Span, depth: usize) -> Reading<(PyValue, Parts)> {
        let (mut items, mut places) = (Vec::new(), Vec::new());
        if self.is_next(']') {
            self.take();
            return Ok((PyValue::List(items), Parts::Items(places)));
        }
        loop {
            if !self.starts_value() {
                return Err(self.not_followed(('[', opening), "value"));
            }
            let (item, place) = self.value(None, depth + 1)?;
            items.push(item);
            places.push(place);
            if !self.goes_on(('[', opening))? {
                return Ok((PyValue::List(items), Parts::Items(places)));
            }
        }
    }

    /// After a member or an item of the bracket opened: true when another follows, false once its closer is taken.
    fn goes_on(&mut self, opened: (char, Span)) -> Reading<bool> {
        let closer = closer(opened.0);
        if self.is_next(',') {
            let comma = self.take().span;
            let trailing = self.is_next(closer);
            if trailing {
                self.tokens
                    .slips
                    .push(Slip::new("json_trailing_comma", comma).fixed(""));
                self.take();
            }
            return Ok(!trailing);
        }
        if self.is_next(closer) {
            self.take();
            return Ok(false);
        }
        if self.starts_value() {
            self.tokens
                .slips
                .push(Slip::new("json_missing_comma", self.peek().span));
            return Ok(true);
        }
        Err(self.not_followed(opened, "comma"))
    }

    /// The end at a token that is not what an object or a list goes on with: its end, the wrong bracket or else.
    fn not_followed(&self, (bracket, opening): (char, Span), wanted: &str) -> Box<Stopped> {
        let (token, closer) = (self.peek(), closer(bracket));
        match token.kind {
            Kind::End => {
                let slip = Slip::new("json_unclosed", opening).with("bracket", bracket);
                slip.with("closer", closer).into()
            }
            Kind::Mark(found @ ('}' | ']')) => {
                let slip = Slip::new("json_mismatched", token.span).with("bracket", bracket);
                let slip = slip.with("closer", closer).with("found", found);
                slip.with("line", Word::LineOf(opening.0)).fixed(closer).into()
            }
            _ => self.unexpected(token, wanted),
        }
    }

    fn unexpected(&self, token: &Token, wanted: &str) -> Box<Stopped> {
        match token.kind {
            Kind::Stop => Box::new(Stopped {
                at: token.span.0,
                own: None,
            }),
            Kind::End => Slip::new("json_unfinished", token.span).with("wanted", wanted).into(),
            _ => {
                let written: String = self.text[token.span.0..token.span.1].iter().collect();
                let slip = Slip::new("json_unexpected", token.span).with("char", written);
                slip.with("wanted", wanted).into()
            }
        }
    }
}

fn too_deep(bracket: Span) -> Box<Stopped> {
    let slip = Slip::new("json_too_deep", bracket);
    slip.with("max", Word::Number(MAX_DEPTH)).into()
}

fn place(key: Option<Span>, value: Span, parts: Parts) -> Place {
    Place { key, value, parts }
}

fn closer(bracket: char) -> char {
    if bracket == '{' { '}' } else { ']' }
}
