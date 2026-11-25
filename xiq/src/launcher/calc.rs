//! The launcher's calculator row: pure arithmetic only (+ - * / ^ and
//! parentheses), like the Quickshell launcher's `evalMath`, but a real
//! parser instead of handing the text to a JavaScript `Function()`.
//!
//! Only text made of digits, operators, parens, dots and spaces, containing
//! at least one digit and one operator, is treated as math — so a bare
//! number or a word never shows a calculator row.

/// Evaluate `q`, or `None` if it isn't (valid, finite) arithmetic.
pub fn eval(q: &str) -> Option<f64> {
    let e = q.trim();
    let allowed = |c: char| c.is_ascii_digit() || "+-*/().^ ".contains(c);
    if e.is_empty() || !e.chars().all(allowed) || !e.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    if !e.chars().any(|c| "+-*/^".contains(c)) {
        return None;
    }
    let chars: Vec<char> = e.chars().collect();
    let mut p = Parser { t: &chars, i: 0 };
    let v = p.expr()?;
    p.skip_ws();
    (p.i == chars.len() && v.is_finite()).then_some(v)
}

/// Format like the QML `fmtNum`: integers as-is, otherwise 10 significant
/// digits with trailing zeros dropped.
pub fn format(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let digits = (10 - 1 - v.abs().log10().floor() as i32).max(0) as usize;
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    s.to_string()
}

struct Parser<'a> {
    t: &'a [char],
    i: usize,
}

impl Parser<'_> {
    /// Spaces separate tokens; they never join two numbers ("2 3" is not 23).
    fn skip_ws(&mut self) {
        while self.t.get(self.i) == Some(&' ') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip_ws();
        self.t.get(self.i).copied()
    }

    // expr := term (('+'|'-') term)*
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }

    // term := unary (('*'|'/') unary)*
    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        while let Some(op @ ('*' | '/')) = self.peek() {
            self.i += 1;
            let r = self.unary()?;
            v = if op == '*' { v * r } else { v / r };
        }
        Some(v)
    }

    // unary := '-' unary | '+' unary | power   (so -2^2 = -4)
    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some('-') => {
                self.i += 1;
                Some(-self.unary()?)
            }
            Some('+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    // power := atom ('^' unary)?   (right-associative)
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.peek() == Some('^') {
            self.i += 1;
            return Some(base.powf(self.unary()?));
        }
        Some(base)
    }

    // atom := number | '(' expr ')'
    fn atom(&mut self) -> Option<f64> {
        if self.peek() == Some('(') {
            self.i += 1;
            let v = self.expr()?;
            if self.peek() != Some(')') {
                return None;
            }
            self.i += 1;
            return Some(v);
        }
        self.skip_ws();
        let start = self.i;
        // Digits and dots only, with no spaces inside a number.
        while self.t.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.i += 1;
        }
        let s: String = self.t[start..self.i].iter().collect();
        s.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        assert_eq!(eval("2+3*4"), Some(14.0));
        assert_eq!(eval("(2+3)*4"), Some(20.0));
        assert_eq!(eval("2^3^2"), Some(512.0), "right-associative");
        assert_eq!(eval("-2^2"), Some(-4.0));
        assert_eq!(eval("10 / 4"), Some(2.5));
        assert_eq!(eval("1.5*2"), Some(3.0));
    }

    #[test]
    fn not_math() {
        assert_eq!(eval("42"), None, "a bare number is not a calculation");
        assert_eq!(eval("firefox"), None);
        assert_eq!(eval("2+"), None);
        assert_eq!(eval("(2+3"), None);
        assert_eq!(eval("1/0"), None, "infinite");
        assert_eq!(eval("2 3 + 4"), None, "juxtaposed numbers");
    }

    #[test]
    fn formatting() {
        assert_eq!(format(14.0), "14");
        assert_eq!(format(2.5), "2.5");
        assert_eq!(format(1.0 / 3.0), "0.3333333333");
        assert_eq!(format(-4.0), "-4");
    }
}
