//! TDX-style formula text read into statements (wequant/formula/syntax.py): tokens with their place in the text, then
//! a tree of each line (S4.1).
//!
//! A formula is statements separated by semicolons: NAME := expr (a variable), NAME : expr (an output line, drawing
//! styles after a comma ignored) or a bare expr. {braces} are comments; case does not matter; full-width punctuation
//! reads as its ASCII twin.
//!
//! The trees sit in one arena, so a long chain such as C+C+...+C is neither read nor dropped by recursion. Reading
//! recurses once per level of parentheses, calls and signs, and stops past MAX_NESTING levels with too_deep, where the
//! Python version, which recurses at least twice per level, has already hit its recursion limit (about 494 levels).

use std::ops::Range;

use wq_store::pytext::repr_str;
use wq_store::pyunicode::{decimal, is_space};

/// The most levels a formula may nest: as read, operands inside operands (each parenthesis, call and prefix operator
/// holds one), and as compiled, the levels of each line's tree. Python's own recursion stops sooner (at about 330 to
/// 495 levels, by their kind) with an internal error, so the App refuses only what Python cannot answer.
pub const MAX_NESTING: usize = 500;

/// Where text sits in the formula: 1-based lines and columns, the end column just after its last character; columns
/// count UTF-16 code units, as the editor's JS strings do (S4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

impl Span {
    pub fn to(self, other: Span) -> Span {
        Span {
            end_line: other.end_line,
            end_col: other.end_col,
            ..self
        }
    }
}

/// Text a formula cannot be: a stable code, an English message, where it is and the token at fault.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaError {
    pub code: &'static str,
    pub message: String,
    pub span: Option<Span>,
    pub token: Option<String>,
}

impl FormulaError {
    pub fn new(
        code: &'static str,
        message: impl Into<String>,
        span: Option<Span>,
        token: Option<&str>,
    ) -> FormulaError {
        FormulaError {
            code,
            message: message.into(),
            span,
            token: token.map(str::to_string),
        }
    }

    /// too_deep for a formula nesting deeper than MAX_NESTING levels, at span; Python's recursion fails sooner.
    pub(crate) fn too_nested(span: Span, token: Option<&str>) -> FormulaError {
        FormulaError::new("too_deep", too_nested_message(), Some(span), token)
    }

    /// Whether it is too_nested's error, which only the App gives (a tree deeper than 256 levels is too_deep too).
    pub fn is_too_nested(&self) -> bool {
        self.code == "too_deep" && self.message == too_nested_message()
    }
}

fn too_nested_message() -> String {
    format!("the formula nests deeper than {MAX_NESTING} levels")
}

impl std::fmt::Display for FormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FormulaError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Number,
    Name,
    Text,
    Op,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// Names upper-cased, operators in their canonical spelling.
    pub text: String,
    pub span: Span,
    /// Which characters of the formula it is.
    pub chars: Range<usize>,
}

impl Token {
    /// The number a Number token writes, in whatever digits.
    pub fn number(&self) -> f64 {
        let digit = |c| decimal(c).and_then(|digit| char::from_digit(digit, 10)).unwrap_or(c);
        let ascii: String = self.text.chars().map(digit).collect();
        ascii.parse().expect("a number token reads as a float")
    }
}

/// A node's place in [`Formula::nodes`].
pub type Id = usize;

/// A node of a line's tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Syntax {
    Num {
        value: f64,
        span: Span,
    },
    Name {
        name: String,
        span: Span,
    },
    Text {
        value: String,
        span: Span,
    },
    /// span: the name and its parentheses.
    Call {
        name: String,
        args: Vec<Id>,
        span: Span,
        name_span: Span,
    },
    /// op: NOT or -.
    Unary {
        op: &'static str,
        operand: Id,
        span: Span,
    },
    /// span: the operator; whole: the whole expression.
    Binary {
        op: String,
        left: Id,
        right: Id,
        span: Span,
        whole: Span,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatementKind {
    /// NAME := expr
    Variable,
    /// NAME : expr
    Output,
    /// expr
    Bare,
}

/// One line of the formula; name is None for a bare line.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub kind: StatementKind,
    pub name: Option<String>,
    pub expr: Id,
    /// The name, or the expression of a bare line.
    pub span: Span,
}

/// A formula read: its statements and the nodes of their trees.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Formula {
    pub nodes: Vec<Syntax>,
    pub statements: Vec<Statement>,
}

impl Formula {
    /// The span of a whole expression.
    pub fn whole(&self, id: Id) -> Span {
        match &self.nodes[id] {
            Syntax::Binary { whole, .. } => *whole,
            Syntax::Num { span, .. }
            | Syntax::Name { span, .. }
            | Syntax::Text { span, .. }
            | Syntax::Call { span, .. }
            | Syntax::Unary { span, .. } => *span,
        }
    }

    /// The levels of the tree at id, counted without recursion.
    pub fn depth(&self, id: Id) -> usize {
        let mut deepest = 0;
        let mut todo = vec![(id, 1)];
        while let Some((id, level)) = todo.pop() {
            deepest = deepest.max(level);
            match &self.nodes[id] {
                Syntax::Call { args, .. } => todo.extend(args.iter().map(|&arg| (arg, level + 1))),
                Syntax::Unary { operand, .. } => todo.push((*operand, level + 1)),
                Syntax::Binary { left, right, .. } => todo.extend([(*left, level + 1), (*right, level + 1)]),
                Syntax::Num { .. } | Syntax::Name { .. } | Syntax::Text { .. } => {}
            }
        }
        deepest
    }
}

/// Full-width punctuation and its ASCII twin.
const WIDE: &[(char, char)] = &[
    ('（', '('),
    ('）', ')'),
    ('；', ';'),
    ('，', ','),
    ('：', ':'),
    ('＝', '='),
    ('＜', '<'),
    ('＞', '>'),
    ('＋', '+'),
    ('－', '-'),
    ('＊', '*'),
    ('／', '/'),
    ('｛', '{'),
    ('｝', '}'),
    ('＇', '\''),
    ('＂', '"'),
];

/// Binary operators and how tightly each binds.
const BINARY: &[(&str, u8)] = &[
    ("OR", 1),
    ("AND", 2),
    ("=", 3),
    ("<>", 3),
    (">", 3),
    ("<", 3),
    (">=", 3),
    ("<=", 3),
    ("+", 4),
    ("-", 4),
    ("*", 5),
    ("/", 5),
];

/// NOT and the minus sign bind tighter than any binary operator.
const PREFIX: u8 = 6;

/// Two-character operators, before the one-character ones (as the token pattern tries them).
const PAIRS: &[&str] = &[":=", ">=", "<=", "<>", "!=", "&&", "||"];
const SINGLES: &str = "-+*/(),;:=<>";

/// The drawing styles an output line may name after a comma (STYLE, case ignored): a word, or a word and digits.
const STYLE_WORDS: &[&str] = &[
    "NODRAW",
    "NOTEXT",
    "NOFRAME",
    "NOTITLE",
    "DOTLINE",
    "CIRCLEDOT",
    "CROSSDOT",
    "POINTDOT",
    "STICK",
    "VOLSTICK",
    "COLORSTICK",
    "LINESTICK",
    "DRAWABOVE",
    "NOTMIXED",
    "NOKLINE",
    "DRAWNULL",
];
const STYLE_NUMBERED: &[&str] = &["LINETHICK", "LAYER", "ALIGN", "VALIGN", "MOVE"];

/// A name token's text is a drawing style (STYLE.fullmatch): COLOR and any word characters, a numbered style and
/// ASCII digits, or a style word. A name token holds only word characters and ASCII digits.
fn is_style(text: &str) -> bool {
    text.starts_with("COLOR")
        || STYLE_WORDS.contains(&text)
        || STYLE_NUMBERED.iter().any(|style| {
            text.strip_prefix(style)
                .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
        })
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || ('\u{4e00}'..='\u{9fff}').contains(&c)
}

pub(super) fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit()
}

/// The text as tokens are read from it: full-width punctuation made ASCII, each character's place in UTF-16 units.
struct Text {
    chars: Vec<char>,
    /// units[i]: UTF-16 code units before chars[i].
    units: Vec<usize>,
}

impl Text {
    fn new(text: &str) -> Text {
        let chars: Vec<char> = text
            .chars()
            .map(|c| WIDE.iter().find(|(wide, _)| *wide == c).map_or(c, |&(_, ascii)| ascii))
            .collect();
        let mut units = Vec::with_capacity(chars.len() + 1);
        let mut total = 0;
        units.push(0);
        for c in &chars {
            total += c.len_utf16();
            units.push(total);
        }
        Text { chars, units }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.chars.get(i).copied()
    }

    fn slice(&self, begin: usize, end: usize) -> String {
        self.chars[begin..end].iter().collect()
    }

    /// The span of chars[begin..end], begin on line whose first character is at start.
    fn span(&self, begin: usize, end: usize, line: usize, start: usize) -> Span {
        let breaks: Vec<usize> = (begin..end).filter(|&i| self.chars[i] == '\n').collect();
        let last_start = breaks.last().map_or(start, |&i| i + 1);
        Span {
            line,
            col: self.units[begin] - self.units[start] + 1,
            end_line: line + breaks.len(),
            end_col: self.units[end] - self.units[last_start] + 1,
        }
    }

    /// The end of the token pattern's match at `at`, and its kind (None for space and comments); None when no token
    /// starts there, Err for a comment never closed.
    fn token_end(&self, at: usize) -> Option<Result<(usize, Option<TokenKind>), ()>> {
        let c = self.at(at)?;
        let run = |from: usize, keep: &dyn Fn(char) -> bool| {
            (from..self.chars.len())
                .find(|&i| !keep(self.chars[i]))
                .unwrap_or(self.chars.len())
        };
        let digit = |i: usize| self.at(i).is_some_and(|c| decimal(c).is_some());
        if is_space(c) {
            return Some(Ok((run(at, &is_space), None)));
        }
        if c == '{' {
            return Some(match (at + 1..self.chars.len()).find(|&i| self.chars[i] == '}') {
                Some(close) => Ok((close + 1, None)),
                None => Err(()),
            });
        }
        if digit(at) || (c == '.' && digit(at + 1)) {
            let is_digit = |c: char| decimal(c).is_some();
            let mut end = if digit(at) { run(at, &is_digit) } else { at };
            if self.at(end) == Some('.') {
                end = run(end + 1, &is_digit);
            }
            if matches!(self.at(end), Some('e' | 'E')) {
                let sign = usize::from(matches!(self.at(end + 1), Some('+' | '-')));
                if digit(end + 1 + sign) {
                    end = run(end + 1 + sign, &is_digit);
                }
            }
            return Some(Ok((end, Some(TokenKind::Number))));
        }
        if is_name_start(c) {
            return Some(Ok((run(at + 1, &is_name_char), Some(TokenKind::Name))));
        }
        if c == '\'' || c == '"' {
            let close = (at + 1..self.chars.len()).find(|&i| self.chars[i] == c || self.chars[i] == '\n');
            if let Some(close) = close.filter(|&i| self.chars[i] == c) {
                return Some(Ok((close + 1, Some(TokenKind::Text))));
            }
        }
        let next = self.at(at + 1);
        if PAIRS.iter().any(|pair| {
            let mut p = pair.chars();
            p.next() == Some(c) && p.next() == next
        }) {
            return Some(Ok((at + 2, Some(TokenKind::Op))));
        }
        SINGLES.contains(c).then_some(Ok((at + 1, Some(TokenKind::Op))))
    }
}

/// The formula's tokens, then an end token; formula_syntax at a character no token starts with.
pub fn tokens(text: &str) -> Result<Vec<Token>, FormulaError> {
    let text = Text::new(text);
    let (mut found, mut at, mut line, mut start) = (Vec::new(), 0, 1, 0);
    while at < text.chars.len() {
        let (end, kind) = match text.token_end(at) {
            Some(Ok(found)) => found,
            Some(Err(())) => {
                let span = text.span(at, at + 1, line, start);
                let message = "a comment opened with { is never closed by }";
                return Err(FormulaError::new("formula_syntax", message, Some(span), Some("{")));
            }
            None => {
                let span = text.span(at, at + 1, line, start);
                let c = text.slice(at, at + 1);
                let message = format!("unexpected character {}", repr_str(&c));
                return Err(FormulaError::new("formula_syntax", message, Some(span), Some(&c)));
            }
        };
        if let Some(kind) = kind {
            let raw = text.slice(at, end);
            let word = if kind == TokenKind::Name {
                raw.to_ascii_uppercase()
            } else {
                raw
            };
            let word = match word.as_str() {
                "&&" => "AND".to_string(),
                "||" => "OR".to_string(),
                "!=" => "<>".to_string(),
                _ => word,
            };
            found.push(Token {
                kind,
                text: word,
                span: text.span(at, end, line, start),
                chars: at..end,
            });
        }
        for (i, c) in text.chars.iter().enumerate().take(end).skip(at) {
            if *c == '\n' {
                (line, start) = (line + 1, i + 1);
            }
        }
        at = end;
    }
    let span = text.span(at, at, line, start);
    found.push(Token {
        kind: TokenKind::End,
        text: String::new(),
        span,
        chars: at..at,
    });
    Ok(found)
}

/// A Pratt parser over the formula's tokens, which it names by their place. The functions that recur (expression,
/// prefix, call) keep their frames small: a debug build gives every local a slot, and a formula nests MAX_NESTING
/// levels on the App's 2 MB stack.
struct Parser {
    tokens: Vec<Token>,
    at: usize,
    nodes: Vec<Syntax>,
    /// Operands being read, each inside the one before (MAX_NESTING).
    nesting: usize,
}

type Parsed<T> = Result<T, Box<FormulaError>>;

/// What a token starts where an operand belongs.
enum Start {
    Unary,
    Paren,
    Call,
    Leaf,
}

/// The formula's statements; formula_syntax where the text breaks the grammar, too_deep where it nests deeper than
/// MAX_NESTING levels.
pub fn parse(text: &str) -> Result<Formula, FormulaError> {
    let mut parser = Parser {
        tokens: tokens(text)?,
        at: 0,
        nodes: Vec::new(),
        nesting: 0,
    };
    let statements = parser.statements().map_err(|error| *error)?;
    Ok(Formula {
        nodes: parser.nodes,
        statements,
    })
}

impl Parser {
    fn statements(&mut self) -> Parsed<Vec<Statement>> {
        let mut found = Vec::new();
        while self.peek(0).kind != TokenKind::End {
            found.push(self.statement()?);
            if self.peek(0).text == ";" {
                self.skip();
            } else if self.peek(0).kind != TokenKind::End {
                let message = format!("expected ; before {}", repr_str(&self.peek(0).text));
                return Err(self.error_at(self.at, message));
            }
        }
        Ok(found)
    }

    fn statement(&mut self) -> Parsed<Statement> {
        let (first, second) = (self.peek(0).clone(), self.peek(1).text.clone());
        if first.kind == TokenKind::Name && (second == ":=" || second == ":") {
            self.at += 2;
            let kind = if second == ":=" {
                StatementKind::Variable
            } else {
                StatementKind::Output
            };
            let expr = self.expression(0)?;
            if kind == StatementKind::Output {
                self.styles()?;
            }
            return Ok(Statement {
                kind,
                name: Some(first.text),
                expr,
                span: first.span,
            });
        }
        let expr = self.expression(0)?;
        self.styles()?;
        let span = self.whole(expr);
        Ok(Statement {
            kind: StatementKind::Bare,
            name: None,
            expr,
            span,
        })
    }

    /// Skip the drawing styles after an output: , COLORRED, LINETHICK2, NODRAW and the like.
    fn styles(&mut self) -> Parsed<()> {
        while self.peek(0).text == "," {
            self.skip();
            let at = self.skip();
            let token = &self.tokens[at];
            if token.kind != TokenKind::Name || !is_style(&token.text) {
                let message = format!("{} is not a drawing style", repr_str(&token.text));
                return Err(self.error_at(at, message));
            }
        }
        Ok(())
    }

    fn expression(&mut self, floor: u8) -> Parsed<Id> {
        let mut left = self.prefix()?;
        while let Some(power) = self.binary_power(floor) {
            let op = self.skip();
            let right = self.expression(power)?;
            left = self.binary(op, left, right);
        }
        Ok(left)
    }

    /// An operand, one level deeper than the one it is in (the only way the parser nests past the binary operators'
    /// few powers).
    fn prefix(&mut self) -> Parsed<Id> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(self.too_deep());
        }
        let at = self.skip();
        let found = match self.start(at) {
            Start::Unary => {
                let operand = self.expression(PREFIX)?;
                self.unary(at, operand)
            }
            Start::Paren => {
                let inner = self.expression(0)?;
                self.expect(")", at)?;
                inner
            }
            Start::Call => self.call(at)?,
            Start::Leaf => self.leaf(at)?,
        };
        self.nesting -= 1;
        Ok(found)
    }

    fn call(&mut self, name: usize) -> Parsed<Id> {
        let opening = self.skip();
        let mut args = Vec::new();
        if self.peek(0).text != ")" {
            args.push(self.expression(0)?);
            while self.peek(0).text == "," {
                self.skip();
                args.push(self.expression(0)?);
            }
        }
        let closing = self.expect(")", opening)?;
        Ok(self.call_node(name, args, closing))
    }

    // ------------------------------------------------------------ the parts that do not recur

    fn start(&self, at: usize) -> Start {
        let token = &self.tokens[at];
        match token.text.as_str() {
            "NOT" | "-" | "+" => Start::Unary,
            "(" if token.kind == TokenKind::Op => Start::Paren,
            _ if token.kind == TokenKind::Name && self.peek(0).text == "(" => Start::Call,
            _ => Start::Leaf,
        }
    }

    /// The binding power of the binary operator next, when it binds tighter than floor.
    fn binary_power(&self, floor: u8) -> Option<u8> {
        let token = self.peek(0);
        if token.kind != TokenKind::Op && token.text != "AND" && token.text != "OR" {
            return None;
        }
        let &(_, power) = BINARY.iter().find(|(op, _)| *op == token.text)?;
        (power > floor).then_some(power)
    }

    fn binary(&mut self, op: usize, left: Id, right: Id) -> Id {
        let whole = self.whole(left).to(self.whole(right));
        let token = &self.tokens[op];
        let node = Syntax::Binary {
            op: token.text.clone(),
            left,
            right,
            span: token.span,
            whole,
        };
        self.add(node)
    }

    /// NOT x, -x, or +x (which is x).
    fn unary(&mut self, at: usize, operand: Id) -> Id {
        let token = &self.tokens[at];
        let op = match token.text.as_str() {
            "+" => return operand,
            "NOT" => "NOT",
            _ => "-",
        };
        let span = token.span.to(self.whole(operand));
        self.add(Syntax::Unary { op, operand, span })
    }

    fn call_node(&mut self, name: usize, args: Vec<Id>, closing: usize) -> Id {
        let (name, closing) = (&self.tokens[name], &self.tokens[closing]);
        let node = Syntax::Call {
            name: name.text.clone(),
            args,
            span: name.span.to(closing.span),
            name_span: name.span,
        };
        self.add(node)
    }

    /// A number, a quoted name or a name; else the error of a token no operand starts with.
    fn leaf(&mut self, at: usize) -> Parsed<Id> {
        let token = &self.tokens[at];
        let node = match token.kind {
            TokenKind::Number => Syntax::Num {
                value: token.number(),
                span: token.span,
            },
            TokenKind::Text => {
                let inner = token.text.chars().count() - 2;
                Syntax::Text {
                    value: token.text.chars().skip(1).take(inner).collect(),
                    span: token.span,
                }
            }
            TokenKind::Name => Syntax::Name {
                name: token.text.clone(),
                span: token.span,
            },
            TokenKind::End => {
                let message = "the formula ends where an expression should follow";
                return Err(Box::new(FormulaError::new(
                    "formula_syntax",
                    message,
                    Some(token.span),
                    None,
                )));
            }
            TokenKind::Op => {
                let message = format!("unexpected {}", repr_str(&token.text));
                return Err(self.error_at(at, message));
            }
        };
        Ok(self.add(node))
    }

    /// The place of the token text, the one next; else formula_syntax for a token that does not close opening.
    fn expect(&mut self, text: &str, opening: usize) -> Parsed<usize> {
        let at = self.skip();
        let token = &self.tokens[at];
        if token.text == text {
            return Ok(at);
        }
        let opening = &self.tokens[opening];
        let message = format!(
            "expected {} to close the {} at line {}, col {}",
            repr_str(text),
            repr_str(&opening.text),
            opening.span.line,
            opening.span.col
        );
        let found = (!token.text.is_empty()).then_some(token.text.as_str());
        Err(Box::new(FormulaError::new(
            "formula_syntax",
            message,
            Some(token.span),
            found,
        )))
    }

    fn too_deep(&self) -> Box<FormulaError> {
        let token = self.peek(0);
        let text = (!token.text.is_empty()).then_some(token.text.as_str());
        Box::new(FormulaError::too_nested(token.span, text))
    }

    /// formula_syntax at the token at at, naming it.
    fn error_at(&self, at: usize, message: String) -> Box<FormulaError> {
        let token = &self.tokens[at];
        Box::new(FormulaError::new(
            "formula_syntax",
            message,
            Some(token.span),
            Some(&token.text),
        ))
    }

    fn peek(&self, ahead: usize) -> &Token {
        &self.tokens[(self.at + ahead).min(self.tokens.len() - 1)]
    }

    /// The place of the token next, which the parser moves past (it stays on the end).
    fn skip(&mut self) -> usize {
        let at = self.at.min(self.tokens.len() - 1);
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        at
    }

    fn add(&mut self, node: Syntax) -> Id {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn whole(&self, id: Id) -> Span {
        match &self.nodes[id] {
            Syntax::Binary { whole, .. } => *whole,
            Syntax::Num { span, .. }
            | Syntax::Name { span, .. }
            | Syntax::Text { span, .. }
            | Syntax::Call { span, .. }
            | Syntax::Unary { span, .. } => *span,
        }
    }
}
