//! A formula compiled into one expression tree (wequant/formula/compile.py): variables inlined, constants folded and
//! TDX names mapped onto the expression fields and operators, every refusal located in the text (S4.1).
//!
//! TDX's habits hold: a comparison is 1/0; a number where a condition belongs is true when it is not 0 (NOT(x = 0)); a
//! condition in arithmetic is its 1/0.

use std::collections::{HashMap, HashSet};

use wq_store::pytext::{repr_float, repr_str};

use super::difflib::close_match;
use super::names::{
    DRAWING, FAMILY_FUNCTIONS, FIELD_NAMES, FUTURE_NAMES, INDICATORS, INTERNAL, NO_DATA, PERIOD_FUNCTIONS, Reads,
    UNSUPPORTED, field_name, function, known, refused_field,
};
use super::syntax::{Formula, FormulaError, Id, MAX_NESTING, Span, Statement, StatementKind, Syntax, parse};
use crate::expr::vocab::{CROSS_SECTIONAL, PERIOD_FIELDS, Role, of_index_bars, signature};
use crate::expr::{Arg, Expr, ExprError, Input, Kind, Node, Value, fields};

/// Characters: a formula far longer than any written by hand is refused before it is read.
pub const MAX_TEXT: usize = 20_000;
pub const PERIODS: &[&str] = &["day", "week", "month"];
/// The roles whose formula must be a condition.
pub const CONDITION_ROLES: &[&str] = &["condition", "universe", "sell", "keep", MARKET];
/// The role of a formula on an index's bars.
pub const MARKET: &str = "market";

/// The back-adjusted price levels.
const LEVELS: &[&str] = &["adj_open", "adj_high", "adj_low", "adj_close", "adj_preclose"];
/// The operators whose result is on the level of their series.
const SAME_LEVEL: &[&str] = &[
    "REF",
    "MA",
    "EMA",
    "SMA",
    "WMA",
    "HHV",
    "LLV",
    "MAX",
    "MIN",
    "IF",
    "VALUEWHEN",
    "ADD",
    "SUB",
];

/// Why a formula does not compile: a refusal located in its text, or a rule of a tree built outside any place.
#[derive(Clone, Debug, PartialEq)]
pub enum CompileError {
    Formula(FormulaError),
    Expr(ExprError),
}

impl CompileError {
    pub fn code(&self) -> &'static str {
        match self {
            CompileError::Formula(error) => error.code,
            CompileError::Expr(error) => error.code,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            CompileError::Formula(error) => &error.message,
            CompileError::Expr(error) => &error.message,
        }
    }
}

impl From<FormulaError> for CompileError {
    fn from(error: FormulaError) -> CompileError {
        CompileError::Formula(error)
    }
}

impl From<ExprError> for CompileError {
    fn from(error: ExprError) -> CompileError {
        CompileError::Expr(error)
    }
}

type Compiling<T> = Result<T, Box<CompileError>>;

fn refuse<T>(code: &'static str, message: impl Into<String>, span: Option<Span>, token: Option<&str>) -> Compiling<T> {
    Err(Box::new(CompileError::Formula(FormulaError::new(
        code, message, span, token,
    ))))
}

/// The first thing expr reads or does that only stocks have, as a formula writes it; an index has its own bars alone.
pub fn of_stocks_alone(expr: &Expr) -> Option<String> {
    match expr.node() {
        Node::Codes(_) => Some("CODES".into()),
        Node::Field { name, .. } => (!of_index_bars(name)).then(|| written(name)),
        Node::Op { name, .. } if CROSS_SECTIONAL.contains(name) => Some((*name).into()),
        Node::Op { args, .. } => args.iter().find_map(|arg| match arg {
            Arg::Expr(child) => of_stocks_alone(child),
            _ => None,
        }),
    }
}

/// A field as a formula writes it: HSL for turn, BOARD for board@main.
fn written(field: &str) -> String {
    let named = FIELD_NAMES
        .iter()
        .find(|(_, reads)| matches!(reads, Reads::Field(of) if *of == field));
    let family = field.split('@').next().unwrap_or(field);
    named.map_or_else(|| family.to_uppercase(), |(name, _)| (*name).into())
}

pub(crate) fn not_on_index(what: &str) -> String {
    format!("{what} is of stocks: an index has only its own bars")
}

/// A step of computing a node's value: read it, combine its parts' values, or check a call's argument just read.
#[derive(Clone, Copy)]
enum Task {
    Visit(Id),
    Combine(Id),
    Argument(Id, &'static str, &'static [Role]),
}

/// A call as its name and arguments' count say: done (a family or CODES), a period's, or an operator's.
enum Callee {
    Done(Expr),
    Period(&'static str),
    Op(&'static str, &'static [Role]),
}

/// What a line or a node compiles to: a tree, a number, or a quoted name.
#[derive(Clone, Debug)]
pub enum Term {
    Tree(Expr),
    Num(f64),
    Text(String),
}

impl Term {
    fn repr(&self) -> String {
        match self {
            Term::Tree(expr) => expr.to_string(),
            Term::Num(x) => repr_float(*x),
            Term::Text(s) => repr_str(s),
        }
    }
}

/// A named line, or an unnamed output (NONAME0, NONAME1, ... as TDX names them).
#[derive(Clone, Debug)]
pub struct Variable {
    pub name: String,
    pub line: usize,
    /// Its tree on the formula's bars, or a constant.
    pub value: Term,
    /// Where that value is written: the expression of its line (a name is defined once).
    pub span: Span,
    pub output: bool,
    pub used: bool,
}

impl Variable {
    /// num, bool or const.
    pub fn kind(&self) -> &'static str {
        match &self.value {
            Term::Tree(expr) => expr.kind().name(),
            Term::Num(_) | Term::Text(_) => "const",
        }
    }
}

/// The formula's tree (under WEEK or MONTH for those periods), its output and variables, and its warnings.
#[derive(Clone, Debug)]
pub struct Compiled {
    pub expr: Expr,
    /// The output line's name; None for an unnamed one.
    pub output: Option<String>,
    pub variables: Vec<Variable>,
    /// adjusted_level and formula_shadows.
    pub warnings: Vec<FormulaError>,
    /// The variables the output line names, in the order it names them.
    pub direct: Vec<String>,
}

/// The formula's tree; a FormulaError (or an ExprError for a rule of the tree itself) located in the text.
pub fn compile_formula(text: &str, period: &'static str, role: Option<&str>) -> Result<Compiled, CompileError> {
    let length = text.chars().count();
    if length > MAX_TEXT {
        let message = format!("the formula has {length} characters, more than {MAX_TEXT}");
        return Err(CompileError::Formula(FormulaError::new(
            "formula_too_long",
            message,
            None,
            None,
        )));
    }
    let formula = parse(text)?;
    let mut compiler = Compiler {
        formula: &formula,
        period,
        on_index: role == Some(MARKET),
        values: Vec::new(),
        index: HashMap::new(),
        used: HashSet::new(),
        later: HashMap::new(),
        refs: Vec::new(),
        warnings: Vec::new(),
    };
    compiler.compile(role).map_err(|error| *error)
}

struct Compiler<'a> {
    formula: &'a Formula,
    /// The period of the bars being compiled for: the formula's, or a WEEK or MONTH's inside.
    period: &'static str,
    /// The bars are an index's, not a stock's.
    on_index: bool,
    /// Each line's value in the order first defined (an unnamed line may take a named one's place).
    values: Vec<(String, Term)>,
    index: HashMap<String, usize>,
    used: HashSet<String>,
    /// Each name's first defining line.
    later: HashMap<String, usize>,
    /// The variables the line being compiled names.
    refs: Vec<String>,
    warnings: Vec<FormulaError>,
}

impl Compiler<'_> {
    fn compile(&mut self, role: Option<&str>) -> Compiling<Compiled> {
        let statements = &self.formula.statements;
        for statement in statements.iter().rev() {
            if let Some(name) = &statement.name {
                self.later.insert(name.clone(), statement.span.line);
            }
        }
        let mut names: Vec<(String, &Statement)> = Vec::new();
        let mut named: HashMap<String, Vec<String>> = HashMap::new();
        let mut unnamed = 0;
        for statement in statements {
            let name = match &statement.name {
                None => {
                    unnamed += 1;
                    format!("NONAME{}", unnamed - 1)
                }
                Some(name) if self.index.contains_key(name) => {
                    return refuse(
                        "formula_redefined",
                        format!("{name} is defined twice"),
                        Some(statement.span),
                        Some(name),
                    );
                }
                Some(name) => {
                    if field_name(name).is_some() {
                        // the user's formula names a line C: from there on C is that line
                        let message = format!("{name} is a built-in name; after this line {name} means this variable");
                        self.warnings.push(FormulaError::new(
                            "formula_shadows",
                            message,
                            Some(statement.span),
                            Some(name),
                        ));
                    }
                    name.clone()
                }
            };
            if self.formula.depth(statement.expr) > MAX_NESTING {
                let error = FormulaError::too_nested(self.formula.whole(statement.expr), None);
                return Err(Box::new(CompileError::Formula(error)));
            }
            self.refs.clear();
            let value = self.value(statement.expr)?;
            self.define(&name, value);
            let mut direct: Vec<String> = Vec::new();
            for name in &self.refs {
                if !direct.contains(name) {
                    direct.push(name.clone());
                }
            }
            named.insert(name.clone(), direct);
            names.push((name, statement));
        }
        let Some((output, statement)) = names.iter().rev().find(|(_, s)| s.kind != StatementKind::Variable) else {
            let message = "the formula has no output line (NAME: expr, or a bare expr)";
            return refuse("formula_no_output", message, statements.last().map(|s| s.span), None);
        };
        let expr = self.series(self.value_of(output).clone(), statement.span)?;
        if let Some(role) = role
            && CONDITION_ROLES.contains(&role)
            && expr.kind() != Kind::Bool
        {
            let message = format!("{output} is a number; a {role} needs a condition");
            return refuse("formula_needs_bool", message, Some(statement.span), Some(output));
        }
        self.used.insert(output.clone());
        let variables = names
            .iter()
            .map(|(name, s)| Variable {
                name: name.clone(),
                line: s.span.line,
                value: self.value_of(name).clone(),
                span: self.formula.whole(s.expr),
                output: s.kind != StatementKind::Variable,
                used: self.used.contains(name),
            })
            .collect();
        let wrapped = match self.period {
            "day" => expr,
            period => self.op(&period.to_uppercase(), statement.span, vec![Input::Expr(expr)], &[])?,
        };
        Ok(Compiled {
            expr: wrapped,
            output: statement.name.clone(),
            variables,
            warnings: std::mem::take(&mut self.warnings),
            direct: named.remove(output).unwrap_or_default(),
        })
    }

    fn define(&mut self, name: &str, value: Term) {
        match self.index.get(name) {
            Some(&at) => self.values[at].1 = value,
            None => {
                self.index.insert(name.to_string(), self.values.len());
                self.values.push((name.to_string(), value));
            }
        }
    }

    fn value_of(&self, name: &str) -> &Term {
        &self.values[self.index[name]].1
    }

    // ------------------------------------------------------------ values

    /// A node's tree, constant or quoted name, computed without recursion (a formula nests MAX_NESTING levels, more
    /// than a debug build's frames fit in the App's 2 MB stack). The parts come in the order Python's recursion reads
    /// them: a call checked before its arguments, each argument checked as soon as it is read.
    fn value(&mut self, root: Id) -> Compiling<Term> {
        let formula = self.formula;
        let mut tasks = vec![Task::Visit(root)];
        let mut values: Vec<Term> = Vec::new();
        let mut inputs: Vec<Vec<Input>> = Vec::new(); // of each call being read
        while let Some(task) = tasks.pop() {
            let node = match task {
                Task::Visit(id) | Task::Combine(id) | Task::Argument(id, ..) => &formula.nodes[id],
            };
            match (task, node) {
                (Task::Visit(_), Syntax::Num { value, .. }) => values.push(Term::Num(*value)),
                (Task::Visit(_), Syntax::Text { value, .. }) => values.push(Term::Text(value.clone())),
                (Task::Visit(_), Syntax::Name { name, span }) => values.push(self.name(name, *span)?),
                (Task::Visit(id), Syntax::Unary { operand, .. }) => {
                    tasks.extend([Task::Combine(id), Task::Visit(*operand)]);
                }
                (Task::Visit(id), Syntax::Binary { left, right, .. }) => {
                    tasks.extend([Task::Combine(id), Task::Visit(*right), Task::Visit(*left)]);
                }
                (
                    Task::Visit(id),
                    Syntax::Call {
                        name,
                        args,
                        span,
                        name_span,
                    },
                ) => match self.callee(name, args, *span, *name_span)? {
                    Callee::Done(expr) => values.push(Term::Tree(expr)),
                    Callee::Period(period) => {
                        self.period = period;
                        tasks.extend([Task::Combine(id), Task::Visit(args[0])]);
                    }
                    Callee::Op(op, _) if args.is_empty() => {
                        values.push(Term::Tree(self.op(op, *name_span, Vec::new(), args)?));
                    }
                    Callee::Op(op, roles) => {
                        inputs.push(Vec::with_capacity(args.len()));
                        tasks.extend([Task::Argument(id, op, roles), Task::Visit(args[0])]);
                    }
                },
                (
                    Task::Argument(id, op, roles),
                    Syntax::Call {
                        name, args, name_span, ..
                    },
                ) => {
                    let value = values.pop().expect("the argument's value");
                    let read = inputs.last_mut().expect("the call's inputs");
                    let at = read.len();
                    read.push(self.argument(roles[at], value, args[at], name)?);
                    if at + 1 < args.len() {
                        tasks.extend([Task::Argument(id, op, roles), Task::Visit(args[at + 1])]);
                    } else {
                        let read = inputs.pop().expect("the call's inputs");
                        values.push(Term::Tree(self.op(op, *name_span, read, args)?));
                    }
                }
                (Task::Combine(_), Syntax::Unary { op, span, .. }) => {
                    let operand = values.pop().expect("the operand's value");
                    values.push(self.unary(op, operand, *span)?);
                }
                (Task::Combine(_), Syntax::Binary { op, span, whole, .. }) => {
                    let right = values.pop().expect("the right side's value");
                    let left = values.pop().expect("the left side's value");
                    values.push(self.binary(op, left, right, *span, *whole)?);
                }
                (Task::Combine(_), Syntax::Call { name, name_span, .. }) => {
                    let value = values.pop().expect("the period's argument");
                    self.period = "day";
                    values.push(Term::Tree(self.periodic(name, value, *name_span)?));
                }
                _ => unreachable!("each task is pushed for its kind of node"),
            }
        }
        Ok(values.pop().expect("the root's value"))
    }

    // ------------------------------------------------------------ the parts that do not recur

    fn name(&mut self, name: &str, span: Span) -> Compiling<Term> {
        if self.index.contains_key(name) {
            self.used.insert(name.to_string());
            self.refs.push(name.to_string());
            return Ok(self.value_of(name).clone());
        }
        if let Some(reads) = field_name(name) {
            let expr = reads.expr();
            self.readable(&expr, span, name)?;
            return Ok(Term::Tree(expr));
        }
        if let Some(field) = refused_field(name) {
            return self.located(Expr::field(field), span, name).map(Term::Tree);
        }
        Err(Box::new(CompileError::Formula(self.unknown(name, span, false))))
    }

    fn unary(&mut self, op: &str, operand: Term, span: Span) -> Compiling<Term> {
        if op == "-" {
            if let Term::Num(x) = operand {
                return Ok(Term::Num(-x));
            }
            let series = self.series(operand, span)?;
            return self
                .op("SUB", span, vec![Input::from(0.0), Input::Expr(series)], &[])
                .map(Term::Tree);
        }
        let condition = self.condition(operand, span)?;
        self.op("NOT", span, vec![Input::Expr(condition)], &[]).map(Term::Tree)
    }

    fn binary(&mut self, op: &str, left: Term, right: Term, span: Span, whole: Span) -> Compiling<Term> {
        let name = match op {
            "<>" => "NE",
            "+" => "ADD",
            "-" => "SUB",
            "*" => "MUL",
            "/" => "DIV",
            ">" => "GT",
            ">=" => "GE",
            "<" => "LT",
            "<=" => "LE",
            "=" => "EQ",
            "AND" => "AND",
            "OR" => "OR",
            _ => unreachable!("the parser reads only these operators"),
        };
        if name == "AND" || name == "OR" {
            let left = self.condition(left, span)?;
            let right = self.condition(right, span)?;
            return self
                .op(name, span, vec![Input::Expr(left), Input::Expr(right)], &[])
                .map(Term::Tree);
        }
        let arithmetic = matches!(name, "ADD" | "SUB" | "MUL" | "DIV");
        if let (Term::Num(a), Term::Num(b)) = (&left, &right) {
            if arithmetic {
                return fold(name, *a, *b, span).map(Term::Num);
            }
            return refuse(
                "needs_series",
                format!("both sides of {op} are constants"),
                Some(span),
                Some(op),
            );
        }
        let (left, right) = (operand(left, span)?, operand(right, span)?);
        if !arithmetic {
            self.level_warning(&left, &right, op, whole);
        }
        if name == "NE" {
            let equal = self.op("EQ", span, vec![left, right], &[])?;
            return self.op("NOT", span, vec![Input::Expr(equal)], &[]).map(Term::Tree);
        }
        self.op(name, span, vec![left, right], &[]).map(Term::Tree)
    }

    /// What a call is, checked before any argument is read.
    fn callee(&mut self, name: &str, args: &[Id], span: Span, name_span: Span) -> Compiling<Callee> {
        if FUTURE_NAMES.contains(&name) {
            let message = format!("{name} is a future function: it reads bars after day t");
            return refuse("future_function", message, Some(name_span), Some(name));
        }
        if let Some(&(_, period)) = PERIOD_FUNCTIONS.iter().find(|(n, _)| *n == name) {
            if self.period != "day" {
                let message = format!("{name} cannot be used in a {}ly formula", self.period);
                return refuse("period_nested", message, Some(name_span), Some(name));
            }
            if args.len() != 1 {
                let message = format!("{name} takes 1 argument, not {}", args.len());
                return refuse("bad_arity", message, Some(name_span), Some(name));
            }
            return Ok(Callee::Period(period));
        }
        if let Some(&(_, family)) = FAMILY_FUNCTIONS.iter().find(|(n, _)| *n == name) {
            return self.family(name, family, args, span, name_span).map(Callee::Done);
        }
        if name == "CODES" {
            return self.codes(args, span, name_span).map(Callee::Done);
        }
        let Some(op) = function(name) else {
            return Err(Box::new(CompileError::Formula(self.unknown(name, name_span, true))));
        };
        if self.on_index && CROSS_SECTIONAL.contains(&op) {
            return self.of_stocks(name_span, name);
        }
        if self.period != "day" && CROSS_SECTIONAL.contains(&op) {
            let message = format!(
                "the cross-sectional {name} cannot be used in a {}ly formula",
                self.period
            );
            return refuse("period_cross_section", message, Some(name_span), Some(name));
        }
        let (_, roles, _) = signature(op).expect("a function calls an operator");
        if args.len() != roles.len() {
            let message = format!("{name} takes {} arguments, not {}", roles.len(), args.len());
            return refuse("bad_arity", message, Some(name_span), Some(name));
        }
        Ok(Callee::Op(op, roles))
    }

    fn periodic(&self, name: &str, value: Term, span: Span) -> Compiling<Expr> {
        let series = self.series(value, span)?;
        self.op(name, span, vec![Input::Expr(series)], &[])
    }

    fn family(&mut self, name: &str, family: &str, args: &[Id], span: Span, name_span: Span) -> Compiling<Expr> {
        let param = match args {
            [arg] => match &self.formula.nodes[*arg] {
                Syntax::Text { value, .. } => Some(value),
                _ => None,
            },
            _ => None,
        };
        let Some(param) = param else {
            let message = format!("{name} takes one quoted name, as in {name}('...')");
            return refuse("bad_arity", message, Some(name_span), Some(name));
        };
        let expr = self.located(Expr::field(&format!("{family}@{param}")), span, name)?;
        self.readable(&expr, name_span, name)?;
        Ok(expr)
    }

    fn codes(&mut self, args: &[Id], span: Span, name_span: Span) -> Compiling<Expr> {
        let texts: Vec<Value> = args
            .iter()
            .map_while(|&arg| match &self.formula.nodes[arg] {
                Syntax::Text { value, .. } => Some(Value::Str(value.clone())),
                _ => None,
            })
            .collect();
        if args.is_empty() || texts.len() != args.len() {
            let message = "CODES takes quoted codes, as in CODES('600000.SH')";
            return refuse("bad_arity", message, Some(name_span), Some("CODES"));
        }
        let expr = self.located(Expr::codes(&texts), span, "CODES")?;
        self.readable(&expr, name_span, "CODES")?;
        Ok(expr)
    }

    // ------------------------------------------------------------ kinds

    fn argument(&self, role: Role, value: Term, node: Id, name: &str) -> Compiling<Input> {
        let span = self.formula.whole(node);
        match (role, value) {
            (_, Term::Text(_)) => refuse(
                "needs_series",
                format!("{name} does not take a quoted name"),
                Some(span),
                None,
            ),
            (Role::C, value) => self.condition(value, span).map(Input::Expr),
            (Role::S, value) => self.series(value, span).map(Input::Expr),
            (Role::X, Term::Tree(expr)) => Ok(Input::Expr(expr)),
            (Role::X, Term::Num(x)) => Ok(Input::from(x)),
            (Role::W | Role::Count(_), Term::Tree(_)) => {
                let token = match &self.formula.nodes[node] {
                    Syntax::Name { name, .. } => Some(name.as_str()),
                    _ => None,
                };
                refuse(
                    "formula_not_constant",
                    format!("{name}'s period must be a constant number"),
                    Some(span),
                    token,
                )
            }
            (Role::W | Role::Count(_), Term::Num(x)) => Ok(Input::Value(integral(x))),
        }
    }

    fn series(&self, value: Term, span: Span) -> Compiling<Expr> {
        match value {
            Term::Tree(expr) => Ok(expr),
            other => {
                let message = format!("a constant {} where a series belongs", other.repr());
                refuse("needs_series", message, Some(span), None)
            }
        }
    }

    fn condition(&self, value: Term, span: Span) -> Compiling<Expr> {
        let expr = self.series(value, span)?;
        if expr.kind() == Kind::Bool {
            return Ok(expr);
        }
        // built outside any place: a refusal here is the tree's own (tree.py's NOT(Op("EQ", expr, 0.0)))
        let unlocated = |error: ExprError| Box::new(CompileError::Expr(error));
        let equal = Expr::op("EQ", vec![Input::Expr(expr), Input::from(0.0)]).map_err(unlocated)?;
        Expr::op("NOT", vec![Input::Expr(equal)]).map_err(unlocated)
    }

    /// Op(name, args); an ExprError located at the argument it names when nodes holds it, else at span.
    fn op(&self, name: &str, span: Span, args: Vec<Input>, nodes: &[Id]) -> Compiling<Expr> {
        Expr::op(name, args).or_else(|error| {
            let place = match error.arg.and_then(|at| nodes.get(at)) {
                Some(&node) => self.formula.whole(node),
                None => span,
            };
            refuse(error.code, error.message, Some(place), Some(name))
        })
    }

    fn located(&self, built: Result<Expr, ExprError>, span: Span, token: &str) -> Compiling<Expr> {
        built.or_else(|error| refuse(error.code, error.message, Some(span), Some(token)))
    }

    // ------------------------------------------------------------ checks

    /// not_on_index for what an index has not.
    fn of_stocks<T>(&self, span: Span, token: &str) -> Compiling<T> {
        refuse("not_on_index", not_on_index(token), Some(span), Some(token))
    }

    /// Whether the formula's bars have what a name reads: not_on_index, or period_field in a week's or a month's.
    fn readable(&self, expr: &Expr, span: Span, token: &str) -> Compiling<()> {
        if self.on_index && of_stocks_alone(expr).is_some() {
            return self.of_stocks(span, token);
        }
        if self.period == "day" {
            return Ok(());
        }
        let readable = match expr.node() {
            Node::Codes(_) => false,
            _ => fields(expr).iter().all(|name| PERIOD_FIELDS.contains(&name.as_str())),
        };
        if readable {
            return Ok(());
        }
        let message = format!(
            "{token} cannot be read in a {}ly formula: its bars have only prices, volume and amount",
            self.period
        );
        refuse("period_field", message, Some(span), Some(token))
    }

    /// adjusted_level: a back-adjusted price level compared with a constant price. An index's points are not adjusted.
    fn level_warning(&mut self, left: &Input, right: &Input, op: &str, whole: Span) {
        if self.on_index {
            return;
        }
        let constant = |input: &Input| match input {
            Input::Value(Value::Float(x)) => Some(*x),
            _ => None,
        };
        let (side, number) = match (constant(left), constant(right)) {
            (_, Some(x)) => (left, x),
            (Some(x), None) => (right, x),
            (None, None) => return,
        };
        if let Input::Expr(side) = side
            && adjusted_level(side)
        {
            let message = format!(
                "a back-adjusted price compared with the constant {}",
                repr_float(number)
            );
            self.warnings
                .push(FormulaError::new("adjusted_level", message, Some(whole), Some(op)));
        }
    }

    /// The error of a name the formula cannot use, saying why.
    fn unknown(&self, name: &str, span: Span, called: bool) -> FormulaError {
        let at = |code: &'static str, message: String| FormulaError::new(code, message, Some(span), Some(name));
        if FUTURE_NAMES.contains(&name) {
            return at(
                "future_function",
                format!("{name} is a future function: it reads bars after day t"),
            );
        }
        if let Some((_, what)) = NO_DATA.iter().find(|(n, _)| *n == name) {
            return at(
                "formula_no_data",
                format!("{name} needs {what}, which the data does not have"),
            );
        }
        if DRAWING.contains(&name) {
            return at(
                "formula_unsupported",
                format!("{name} is a drawing function: it selects nothing"),
            );
        }
        if UNSUPPORTED.contains(&name) {
            return at("formula_unsupported", format!("{name} is not supported"));
        }
        if INDICATORS.contains(&name) {
            return at(
                "formula_unknown_name",
                format!("{name} is an indicator, not a function"),
            );
        }
        if INTERNAL.contains(&name) {
            return at(
                "formula_unknown_name",
                format!("{name} is written as an operator in a formula"),
            );
        }
        let is_function = function(name).is_some()
            || FAMILY_FUNCTIONS.iter().any(|(n, _)| *n == name)
            || PERIOD_FUNCTIONS.iter().any(|(n, _)| *n == name);
        if !called && is_function {
            return at(
                "formula_unknown_name",
                format!("{name} is a function: call it with parentheses"),
            );
        }
        if let Some(line) = self.later.get(name) {
            return at(
                "formula_unknown_name",
                format!("{name} is used before line {line} defines it"),
            );
        }
        let names = known().into_iter().chain(self.values.iter().map(|(n, _)| n.as_str()));
        let close = if name.chars().count() > 2 {
            close_match(name, names, 0.75)
        } else {
            None
        };
        let hint = close.map(|c| format!("; did you mean {c}?")).unwrap_or_default();
        at("formula_unknown_name", format!("unknown name {name}{hint}"))
    }
}

/// A quoted name cannot be computed with; a number or a tree is an operand.
fn operand(value: Term, span: Span) -> Compiling<Input> {
    match value {
        Term::Text(s) => refuse(
            "needs_series",
            format!("a quoted name {} cannot be computed with", repr_str(&s)),
            Some(span),
            None,
        ),
        Term::Num(x) => Ok(Input::from(x)),
        Term::Tree(expr) => Ok(Input::Expr(expr)),
    }
}

/// A count as Python's int(x) gives it when x is integral (its exact value, of any size), else x.
fn integral(x: f64) -> Value {
    if !x.is_finite() || x.fract() != 0.0 {
        return Value::Float(x);
    }
    #[allow(clippy::cast_possible_truncation)] // within i64's range the cast is exact
    if x.abs() < 2f64.powi(63) {
        return Value::Int(x as i64);
    }
    Value::BigInt(exact_digits(x))
}

/// The decimal digits of an integral float beyond i64: its 53-bit mantissa times a power of two, in base 10^9.
fn exact_digits(x: f64) -> String {
    let bits = x.abs().to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0) - 1075;
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    let mut limbs: Vec<u64> = vec![mantissa % 1_000_000_000, mantissa / 1_000_000_000];
    for _ in 0..exponent {
        let mut carry = 0;
        for limb in &mut limbs {
            let doubled = *limb * 2 + carry;
            *limb = doubled % 1_000_000_000;
            carry = doubled / 1_000_000_000;
        }
        if carry > 0 {
            limbs.push(carry);
        }
    }
    while limbs.len() > 1 && limbs.last() == Some(&0) {
        limbs.pop();
    }
    let mut digits = if x < 0.0 { "-".to_string() } else { String::new() };
    let mut parts = limbs.iter().rev();
    digits.push_str(&parts.next().map_or_else(String::new, u64::to_string));
    for limb in parts {
        digits.push_str(&format!("{limb:09}"));
    }
    digits
}

/// The constant left name right.
fn fold(name: &str, left: f64, right: f64, span: Span) -> Compiling<f64> {
    if name == "DIV" && right == 0.0 {
        return refuse("bad_constant", "a constant divided by 0", Some(span), Some("/"));
    }
    Ok(match name {
        "ADD" => left + right,
        "SUB" => left - right,
        "MUL" => left * right,
        _ => left / right,
    })
}

/// expr is a back-adjusted price level: such a field, or an average, extreme, shift or sum of levels.
fn adjusted_level(expr: &Expr) -> bool {
    match expr.node() {
        Node::Field { name, .. } => LEVELS.contains(&name.as_str()),
        Node::Op { name, args, .. } if SAME_LEVEL.contains(name) => {
            let series: Vec<&Expr> = args
                .iter()
                .filter_map(|arg| match arg {
                    Arg::Expr(expr) => Some(expr),
                    _ => None,
                })
                .collect();
            let series = if matches!(*name, "IF" | "VALUEWHEN") {
                series.get(1..).unwrap_or(&[])
            } else {
                &series[..]
            };
            !series.is_empty() && series.iter().all(|e| adjusted_level(e))
        }
        _ => false,
    }
}
