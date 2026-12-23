// SPDX-License-Identifier: GPL-3.0-only
//! Arithmetic typed into number fields: `35+35`, `(1+2)*3`, `2 1/2`.
//!
//! The grammar is a plain recursive descent over decimal numbers with the four operators,
//! unary minus and parentheses; there are no exponents, units or names. A whole number, one
//! space and a fraction (`2 1/2`) is a mixed number, as a tape measure reads.

/// Why a text is not a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArithmeticError {
    /// The text holds nothing but whitespace.
    Empty,
    /// The text is not an expression of the grammar.
    Syntax,
    /// A division or a mixed-number fraction has a denominator of zero.
    DivisionByZero,
    /// The result is infinite or not a number.
    NotFinite,
    /// A whole number was wanted and the result has a fraction or does not fit an `i64`.
    NotWhole,
}

/// The value of the expression typed as `text`.
///
/// Grammar: `expr := term (("+" | "-") term)*`, `term := unary (("*" | "/") unary)*`,
/// `unary := "-" unary | primary`, `primary := number | "(" expr ")"`, with whitespace ignored
/// between tokens. Exactly a whole number, one space and `number "/" number` is a mixed number
/// whose value is the whole number plus the fraction.
pub(crate) fn evaluate(text: &str) -> Result<f64, ArithmeticError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ArithmeticError::Empty);
    }
    let value = match mixed_number(text) {
        Some(result) => result?,
        None => {
            let mut parser = Parser {
                bytes: text.as_bytes(),
                at: 0,
            };
            let value = parser.expr()?;
            parser.skip_space();
            if parser.at != parser.bytes.len() {
                return Err(ArithmeticError::Syntax);
            }
            value
        }
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ArithmeticError::NotFinite)
    }
}

/// The whole number the expression typed as `text` evaluates to. A result with a fraction, or
/// outside the range of an `i64`, is `NotWhole`.
pub(crate) fn evaluate_whole(text: &str) -> Result<i64, ArithmeticError> {
    let value = evaluate(text)?;
    // 2^63 is exactly representable, so the half-open range is exact at both ends.
    let in_range = (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&value);
    if value.fract() == 0.0 && in_range {
        Ok(value as i64)
    } else {
        Err(ArithmeticError::NotWhole)
    }
}

/// The value of `text` when it is exactly a whole number, one space and a fraction of two
/// numbers; `None` when it has another shape.
fn mixed_number(text: &str) -> Option<Result<f64, ArithmeticError>> {
    let (whole, fraction) = text.split_once(' ')?;
    if whole.is_empty() || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (numerator, denominator) = fraction.split_once('/')?;
    let (numerator, denominator) = (plain_number(numerator)?, plain_number(denominator)?);
    if denominator == 0.0 {
        return Some(Err(ArithmeticError::DivisionByZero));
    }
    let whole: f64 = whole.parse().ok()?;
    Some(Ok(whole + numerator / denominator))
}

/// The value of `text` when it is exactly one number of the grammar: digits with an optional
/// point and digits, or a point and digits.
fn plain_number(text: &str) -> Option<f64> {
    if !text.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.number()?;
    (parser.at == text.len()).then_some(value)
}

/// A recursive-descent reader over the bytes of one expression.
struct Parser<'a> {
    /// The text being read.
    bytes: &'a [u8],
    /// The index of the next unread byte.
    at: usize,
}

impl Parser<'_> {
    /// Moves past whitespace.
    fn skip_space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// The next non-whitespace byte, without reading it.
    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.bytes.get(self.at).copied()
    }

    /// `term (("+" | "-") term)*`.
    fn expr(&mut self) -> Result<f64, ArithmeticError> {
        let mut value = self.term()?;
        while let Some(operator @ (b'+' | b'-')) = self.peek() {
            self.at += 1;
            let right = self.term()?;
            value = if operator == b'+' {
                value + right
            } else {
                value - right
            };
        }
        Ok(value)
    }

    /// `unary (("*" | "/") unary)*`.
    fn term(&mut self) -> Result<f64, ArithmeticError> {
        let mut value = self.unary()?;
        while let Some(operator @ (b'*' | b'/')) = self.peek() {
            self.at += 1;
            let right = self.unary()?;
            if operator == b'*' {
                value *= right;
            } else if right == 0.0 {
                return Err(ArithmeticError::DivisionByZero);
            } else {
                value /= right;
            }
        }
        Ok(value)
    }

    /// `"-" unary | primary`.
    fn unary(&mut self) -> Result<f64, ArithmeticError> {
        if self.peek() == Some(b'-') {
            self.at += 1;
            return Ok(-self.unary()?);
        }
        self.primary()
    }

    /// `number | "(" expr ")"`.
    fn primary(&mut self) -> Result<f64, ArithmeticError> {
        if self.peek() == Some(b'(') {
            self.at += 1;
            let value = self.expr()?;
            if self.peek() != Some(b')') {
                return Err(ArithmeticError::Syntax);
            }
            self.at += 1;
            return Ok(value);
        }
        self.number().ok_or(ArithmeticError::Syntax)
    }

    /// `digits ["." digits] | "." digits`, or `None` with nothing read when the next token is
    /// not a number.
    fn number(&mut self) -> Option<f64> {
        self.skip_space();
        let start = self.at;
        let digits = |parser: &mut Self| {
            let before = parser.at;
            while parser.bytes.get(parser.at).is_some_and(u8::is_ascii_digit) {
                parser.at += 1;
            }
            parser.at > before
        };
        let whole = digits(self);
        let valid = if self.bytes.get(self.at) == Some(&b'.') {
            self.at += 1;
            digits(self)
        } else {
            whole
        };
        if !valid {
            self.at = start;
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests;
