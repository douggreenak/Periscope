//! Which formulas may be written into a workbook. Excel calls a whole file
//! damaged over one it cannot read, so only what is surely well formed goes in.

/// Name, fewest and most arguments.
const FUNCTIONS: &[(&str, usize, usize)] = &[
    ("ABS", 1, 1),
    ("AND", 1, 255),
    ("AVERAGE", 1, 255),
    ("AVERAGEIF", 2, 3),
    ("CEILING", 2, 2),
    ("CONCATENATE", 1, 255),
    ("COUNT", 1, 255),
    ("COUNTA", 1, 255),
    ("COUNTBLANK", 1, 1),
    ("COUNTIF", 2, 2),
    ("DATE", 3, 3),
    ("DAY", 1, 1),
    ("EXP", 1, 1),
    ("FIND", 2, 3),
    ("FLOOR", 2, 2),
    ("HLOOKUP", 3, 4),
    ("IF", 2, 3),
    ("IFERROR", 2, 2),
    ("INDEX", 2, 3),
    ("INT", 1, 1),
    ("LEFT", 1, 2),
    ("LEN", 1, 1),
    ("LN", 1, 1),
    ("LOG", 1, 2),
    ("LOG10", 1, 1),
    ("LOWER", 1, 1),
    ("MATCH", 2, 3),
    ("MAX", 1, 255),
    ("MEDIAN", 1, 255),
    ("MID", 3, 3),
    ("MIN", 1, 255),
    ("MOD", 2, 2),
    ("MONTH", 1, 1),
    ("NOT", 1, 1),
    ("NOW", 0, 0),
    ("OR", 1, 255),
    ("PI", 0, 0),
    ("POWER", 2, 2),
    ("PRODUCT", 1, 255),
    ("RIGHT", 1, 2),
    ("ROUND", 2, 2),
    ("ROUNDDOWN", 2, 2),
    ("ROUNDUP", 2, 2),
    ("SQRT", 1, 1),
    ("STDEV", 1, 255),
    ("SUBSTITUTE", 3, 4),
    ("SUM", 1, 255),
    ("SUMIF", 2, 3),
    ("SUMPRODUCT", 1, 255),
    ("TEXT", 2, 2),
    ("TODAY", 0, 0),
    ("TRIM", 1, 1),
    ("UPPER", 1, 1),
    ("VALUE", 1, 1),
    ("VLOOKUP", 3, 4),
    ("YEAR", 1, 1),
];

struct Reader<'a> {
    left: &'a str,
    depth: usize,
}

/// `text` is the formula without its `=`.
pub fn well_formed(text: &str) -> bool {
    let mut r = Reader {
        left: text,
        depth: 0,
    };
    text.len() <= 8000 && r.expression() && r.left.trim().is_empty()
}

impl<'a> Reader<'a> {
    fn space(&mut self) {
        self.left = self.left.trim_start_matches(' ');
    }

    fn take(&mut self, what: &str) -> bool {
        self.space();
        match self.left.strip_prefix(what) {
            Some(rest) => {
                self.left = rest;
                true
            }
            None => false,
        }
    }

    fn expression(&mut self) -> bool {
        self.depth += 1;
        if self.depth > 32 {
            return false;
        }
        loop {
            while self.take("-") || self.take("+") {}
            if !self.value() {
                return false;
            }
            while self.take("%") {}
            let joined = [
                "<>", "<=", ">=", "+", "-", "*", "/", "^", "&", "=", "<", ">",
            ]
            .iter()
            .any(|op| self.take(op));
            if !joined {
                self.depth -= 1;
                return true;
            }
        }
    }

    fn value(&mut self) -> bool {
        self.space();
        if self.take("(") {
            return self.expression() && self.take(")");
        }
        if let Some(rest) = self.left.strip_prefix('"') {
            // A quote inside is written twice.
            let mut rest = rest;
            loop {
                let Some(end) = rest.find('"') else {
                    return false;
                };
                rest = &rest[end + 1..];
                match rest.strip_prefix('"') {
                    Some(more) => rest = more,
                    None => break,
                }
            }
            self.left = rest;
            return true;
        }
        if self.left.starts_with(|c: char| c.is_ascii_digit()) {
            return self.number_or_rows();
        }
        if let Some(rest) = self.left.strip_prefix('\'') {
            let Some(end) = rest.find("'!") else {
                return false;
            };
            self.left = &rest[end + 2..];
            return self.range();
        }
        let word = self.word();
        if word.is_empty() {
            return false;
        }
        if self.left.starts_with('(') {
            return self.call(word);
        }
        if let Some(rest) = self.left.strip_prefix('!') {
            self.left = rest;
            return self.range();
        }
        if word.eq_ignore_ascii_case("TRUE") || word.eq_ignore_ascii_case("FALSE") {
            return true;
        }
        self.rest_of_range(word)
    }

    fn word(&mut self) -> &'a str {
        let end = self
            .left
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '$' | '_' | '.')))
            .unwrap_or(self.left.len());
        let (word, rest) = self.left.split_at(end);
        self.left = rest;
        word
    }

    fn number_or_rows(&mut self) -> bool {
        let word = self.word();
        if let Some(rest) = self.left.strip_prefix(':') {
            self.left = rest;
            let other = self.word();
            return row(word) && row(other);
        }
        word.parse::<f64>().is_ok()
    }

    fn range(&mut self) -> bool {
        let word = self.word();
        self.rest_of_range(word)
    }

    /// A cell, or a range of cells, columns or rows. Names are not taken: one
    /// that does not exist cannot be told from one that does.
    fn rest_of_range(&mut self, first: &str) -> bool {
        match self.left.strip_prefix(':') {
            Some(rest) => {
                self.left = rest;
                let second = self.word();
                (cell(first) && cell(second))
                    || (column(first) && column(second))
                    || (row(first) && row(second))
            }
            None => cell(first),
        }
    }

    fn call(&mut self, name: &str) -> bool {
        let Some(&(_, least, most)) = FUNCTIONS.iter().find(|f| f.0.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        if !self.take("(") {
            return false;
        }
        let mut given = 0;
        if !self.take(")") {
            loop {
                if !self.expression() {
                    return false;
                }
                given += 1;
                if !self.take(",") {
                    break;
                }
            }
            if !self.take(")") {
                return false;
            }
        }
        (least..=most).contains(&given)
    }
}

fn column(word: &str) -> bool {
    let word = word.strip_prefix('$').unwrap_or(word);
    (1..=3).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_alphabetic())
        && (word.len() < 3 || word.to_ascii_uppercase().as_str() <= "XFD")
}

fn row(word: &str) -> bool {
    let word = word.strip_prefix('$').unwrap_or(word);
    !word.starts_with(['0', '+'])
        && word
            .parse::<u32>()
            .is_ok_and(|n| (1..=1_048_576).contains(&n))
}

fn cell(word: &str) -> bool {
    let body = word.strip_prefix('$').unwrap_or(word);
    let letters = body.find(|c: char| !c.is_ascii_alphabetic());
    letters.is_some_and(|at| column(&body[..at]) && row(&body[at..]))
}
