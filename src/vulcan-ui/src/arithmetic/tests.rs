// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the arithmetic evaluator.

use super::{ArithmeticError, evaluate, evaluate_whole};

#[test]
fn evaluate_reads_the_table() {
    let ok = [
        ("35+35", 70.0),
        ("2 1/2", 2.5),
        ("1/4", 0.25),
        ("-3", -3.0),
        ("-(2+3)*4", -20.0),
        ("(1+2)*3", 9.0),
        ("10/4", 2.5),
        (".5", 0.5),
        ("1.25*2", 2.5),
        (" 7 ", 7.0),
        ("--2", 2.0),
        ("3 -2", 1.0),
        ("2*-3", -6.0),
        ("12 3/4", 12.75),
        ("1.5/0.5", 3.0),
    ];
    for (text, value) in ok {
        assert_eq!(evaluate(text), Ok(value), "{text}");
    }
    let bad = [
        ("", ArithmeticError::Empty),
        ("   ", ArithmeticError::Empty),
        ("abc", ArithmeticError::Syntax),
        ("1+", ArithmeticError::Syntax),
        ("(1+2", ArithmeticError::Syntax),
        ("1e3", ArithmeticError::Syntax),
        ("2 1/2+1", ArithmeticError::Syntax),
        ("2  1/2", ArithmeticError::Syntax),
        ("2 3", ArithmeticError::Syntax),
        ("1/0", ArithmeticError::DivisionByZero),
        ("2 1/0", ArithmeticError::DivisionByZero),
        ("5/(2-2)", ArithmeticError::DivisionByZero),
    ];
    for (text, error) in bad {
        assert_eq!(evaluate(text), Err(error), "{text}");
    }
}

#[test]
fn a_result_that_is_not_finite_is_refused() {
    let huge = "9".repeat(400);
    assert_eq!(evaluate(&huge), Err(ArithmeticError::NotFinite));
}

#[test]
fn a_point_with_no_digits_is_no_number() {
    for text in [".", "1.", "1+.", "()"] {
        assert_eq!(evaluate(text), Err(ArithmeticError::Syntax), "{text}");
    }
}

#[test]
fn evaluate_whole_refuses_a_fraction() {
    assert_eq!(evaluate_whole("6/3"), Ok(2));
    assert_eq!(evaluate_whole("7/2"), Err(ArithmeticError::NotWhole));
    assert_eq!(evaluate_whole("1e3"), Err(ArithmeticError::Syntax));
    assert_eq!(
        evaluate_whole("99999999999999999999"),
        Err(ArithmeticError::NotWhole)
    );
}
