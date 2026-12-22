//! The App's limit on how deep a formula nests (MAX_NESTING), where Python's recursion gives no answer: read, an
//! operand inside 500 others is refused at its token; compiled, a line whose tree is 501 levels deep is refused at the
//! line. The deepest formulas allowed compile on half the stack the App runs an operation on.

use wq_core::formula::{MAX_NESTING, Span, compile_formula};

fn parens(levels: usize) -> String {
    format!("{}C{}", "(".repeat(levels), ")".repeat(levels))
}

#[test]
fn an_operand_inside_500_others_is_refused_at_its_token() {
    assert!(compile_formula(&parens(MAX_NESTING - 1), "day", None).is_ok());
    let error = compile_formula(&parens(MAX_NESTING), "day", None).unwrap_err();
    assert_eq!(error.code(), "too_deep");
    assert_eq!(error.message(), "the formula nests deeper than 500 levels");
    let wq_core::formula::CompileError::Formula(error) = error else {
        panic!("a located refusal")
    };
    let col = MAX_NESTING + 1; // the C after 500 parentheses
    assert_eq!(
        (error.span, error.token.as_deref()),
        (
            Some(Span {
                line: 1,
                col,
                end_line: 1,
                end_col: col + 1
            }),
            Some("C")
        )
    );
}

#[test]
fn a_line_whose_tree_is_501_levels_deep_is_refused_at_the_line() {
    // 1+1+...+C: constants fold, so only the line's own depth (one level per term) limits it
    let chain = |terms: usize| format!("A:={}C; A>1", "1+".repeat(terms - 1));
    assert!(compile_formula(&chain(MAX_NESTING), "day", None).is_ok());
    let text = chain(MAX_NESTING + 1);
    let error = compile_formula(&text, "day", None).unwrap_err();
    assert_eq!(
        (error.code(), error.message()),
        ("too_deep", "the formula nests deeper than 500 levels")
    );
    let wq_core::formula::CompileError::Formula(error) = error else {
        panic!("a located refusal")
    };
    let end_col = 4 + 2 * MAX_NESTING + 1; // after A:= and the 501 terms
    assert_eq!(
        (error.span, error.token),
        (
            Some(Span {
                line: 1,
                col: 4,
                end_line: 1,
                end_col
            }),
            None
        )
    );
}

#[test]
fn the_deepest_formulas_allowed_compile_on_1_mb() {
    let deepest = [
        parens(MAX_NESTING - 1),
        format!("{}C{}", "ABS(".repeat(MAX_NESTING - 1), ")".repeat(MAX_NESTING - 1)),
        format!("{}C", "-".repeat(MAX_NESTING - 1)),
        format!("{}C>1", "NOT ".repeat(MAX_NESTING - 2)),
        format!("C{}{}", ">(C".repeat(MAX_NESTING - 1), ")".repeat(MAX_NESTING - 1)),
        format!("{}C", "1+".repeat(MAX_NESTING - 1)),
        format!(
            "WEEK({}C{})",
            "MA(".repeat(MAX_NESTING - 2),
            ", 5)".repeat(MAX_NESTING - 2)
        ),
    ];
    let compiled = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            deepest
                .iter()
                .map(|text| compile_formula(text, "day", None).map_err(|e| e.code()))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .join()
        .unwrap();
    // the tree's own limit (256 levels) refuses those that build a level per operand
    let codes: Vec<_> = compiled
        .iter()
        .map(|found| found.as_ref().map(|_| "ok").unwrap_or_else(|code| code))
        .collect();
    assert_eq!(
        codes,
        ["ok", "too_deep", "too_deep", "too_deep", "too_deep", "ok", "too_deep"]
    );
}
