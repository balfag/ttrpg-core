//! Whether a dice formula is one the server rolls (docs/systems/vtt.md,
//! "Формулы бросков"): an inline roll with any other text stays text.

/// Longest formula, in characters.
pub const MAX_LEN: usize = 200;
const MAX_TERMS: usize = 20;
const MAX_DICE: u32 = 200;

/// Checks the grammar and the limits a formula can be checked for before
/// rolling: counts, sides, terms and the number of kept dice.
pub fn valid(formula: &str) -> bool {
    if formula.chars().count() > MAX_LEN {
        return false;
    }
    let s: Vec<char> = formula
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let mut p = Parser { s: &s, at: 0 };
    let mut terms = 0;
    let mut dice = 0u32;
    loop {
        terms += 1;
        match p.term() {
            Some(n) => dice += n,
            None => return false,
        }
        if p.at == s.len() {
            break;
        }
        if !p.eat('+') && !p.eat('-') {
            return false;
        }
    }
    terms <= MAX_TERMS && dice <= MAX_DICE
}

struct Parser<'a> {
    s: &'a [char],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn eat_str(&mut self, t: &str) -> bool {
        let n = t.chars().count();
        if self.s.len() >= self.at + n && self.s[self.at..self.at + n].iter().copied().eq(t.chars())
        {
            self.at += n;
            true
        } else {
            false
        }
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        if self.at == start || self.at - start > 6 {
            return None;
        }
        self.s[start..self.at]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    /// A term; how many dice it rolls (0 for a number).
    fn term(&mut self) -> Option<u32> {
        let count = if self.peek() == Some('d') {
            None
        } else {
            Some(self.number()?)
        };
        if !self.eat('d') {
            return count.map(|_| 0);
        }
        let count = count.unwrap_or(1);
        if !(1..=100).contains(&count) {
            return None;
        }
        let sides = if self.eat('%') { 100 } else { self.number()? };
        if !(2..=1000).contains(&sides) {
            return None;
        }
        let mut keep = false;
        loop {
            if self.eat_str("kh") || self.eat_str("kl") || self.eat_str("dh") || self.eat_str("dl")
            {
                if keep {
                    return None;
                }
                keep = true;
                let n = if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.number()?
                } else {
                    1
                };
                if n > count {
                    return None;
                }
            } else if self.eat('r') {
                let cmp = if self.eat_str("<=") {
                    "<="
                } else if self.eat_str(">=") {
                    ">="
                } else if self.eat('<') {
                    "<"
                } else if self.eat('>') {
                    ">"
                } else {
                    "="
                };
                let n = self.number()?;
                // The condition must leave a face that stays.
                let all = match cmp {
                    "<=" => n >= sides,
                    "<" => n > sides,
                    ">=" => n <= 1,
                    ">" => n < 1,
                    _ => sides == 1,
                };
                if all {
                    return None;
                }
            } else if self.eat('!') {
            } else {
                break;
            }
        }
        Some(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_follow_the_servers_grammar() {
        for ok in [
            "2d6+3",
            "d20",
            "2d20kh1 + 5",
            "4d6dl1",
            "1d%",
            "2d6r<=2 + 3",
            "3d6! - 1",
            "8D6",
            "5",
        ] {
            assert!(valid(ok), "{ok}");
        }
        for bad in [
            "",
            "2d",
            "d1",
            "2d6+",
            "2d6kh1kl1",
            "2d6kh3",
            "1d6r<=6",
            "101d6",
            "огонь",
            "2d6 урона",
        ] {
            assert!(!valid(bad), "{bad}");
        }
    }
}
