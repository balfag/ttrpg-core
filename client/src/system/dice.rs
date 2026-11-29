//! Dice expressions for system scripts: `d20`, `2d6+3`, `4d6kh3`, `1d8+1d6-1`.
//!
//! An expression is terms joined by `+` and `-`. A term is a whole number or
//! `NdM`, optionally followed by `khK` (keep the K highest) or `klK` (keep
//! the K lowest). Spaces are ignored.

use serde::{Deserialize, Serialize};

/// Upper bounds that keep a script from rolling a million dice.
const MAX_DICE: u32 = 100;
const MAX_SIDES: u32 = 1000;
const MAX_TERMS: usize = 20;

/// Where die results come from.
pub trait DiceSource {
    /// A result from 1 to `sides`.
    fn roll(&mut self, sides: u32) -> Result<u32, String>;
}

/// Fair dice from the operating system's random generator.
pub struct RandomDice;

impl DiceSource for RandomDice {
    fn roll(&mut self, sides: u32) -> Result<u32, String> {
        // Rejection sampling keeps every face equally likely.
        let limit = u32::MAX - u32::MAX % sides;
        loop {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| format!("system randomness: {e}"))?;
            let v = u32::from_le_bytes(b);
            if v < limit {
                return Ok(v % sides + 1);
            }
        }
    }
}

/// Dice with results fixed in advance, for tests: each roll takes the next one.
pub struct ScriptedDice {
    results: std::collections::VecDeque<u32>,
}

impl ScriptedDice {
    pub fn new(results: impl IntoIterator<Item = u32>) -> Self {
        Self {
            results: results.into_iter().collect(),
        }
    }
}

impl DiceSource for ScriptedDice {
    fn roll(&mut self, sides: u32) -> Result<u32, String> {
        let v = self
            .results
            .pop_front()
            .ok_or_else(|| format!("the test gave too few dice results (needed a d{sides})"))?;
        if v == 0 || v > sides {
            return Err(format!("the test gave {v} for a d{sides}"));
        }
        Ok(v)
    }
}

/// One rolled expression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Roll {
    /// The expression as written.
    pub expr: String,
    pub total: i64,
    /// Every die rolled, in order, kept or not.
    pub dice: Vec<Die>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Die {
    pub sides: u32,
    pub value: u32,
    /// False for dice dropped by `kh`/`kl`.
    pub kept: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    All,
    Highest(u32),
    Lowest(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Term {
    Const(i64),
    Dice { count: u32, sides: u32, keep: Keep },
}

/// Rolls `expr` with dice from `source`.
pub fn roll(expr: &str, source: &mut dyn DiceSource) -> Result<Roll, String> {
    let terms = parse(expr)?;
    let mut total = 0i64;
    let mut dice = Vec::new();
    for (sign, term) in terms {
        let value = match term {
            Term::Const(n) => n,
            Term::Dice { count, sides, keep } => {
                let mut rolled = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    rolled.push(source.roll(sides)?);
                }
                let kept = kept_mask(&rolled, keep);
                let mut sum = 0i64;
                for (value, kept) in rolled.into_iter().zip(kept) {
                    if kept {
                        sum += i64::from(value);
                    }
                    dice.push(Die { sides, value, kept });
                }
                sum
            }
        };
        total += sign * value;
    }
    Ok(Roll {
        expr: expr.trim().to_owned(),
        total,
        dice,
    })
}

/// Which dice count toward the sum; ties keep the earlier die.
fn kept_mask(rolled: &[u32], keep: Keep) -> Vec<bool> {
    let n = match keep {
        Keep::All => return vec![true; rolled.len()],
        Keep::Highest(n) | Keep::Lowest(n) => n as usize,
    };
    let mut order: Vec<usize> = (0..rolled.len()).collect();
    match keep {
        Keep::Highest(_) => order.sort_by(|&a, &b| rolled[b].cmp(&rolled[a]).then(a.cmp(&b))),
        _ => order.sort_by(|&a, &b| rolled[a].cmp(&rolled[b]).then(a.cmp(&b))),
    }
    let mut mask = vec![false; rolled.len()];
    for &i in order.iter().take(n) {
        mask[i] = true;
    }
    mask
}

fn parse(expr: &str) -> Result<Vec<(i64, Term)>, String> {
    let text: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let text = text.to_ascii_lowercase();
    if text.is_empty() {
        return Err("empty dice expression".into());
    }
    let mut terms = Vec::new();
    let mut rest = text.as_str();
    let mut sign = 1;
    if let Some(r) = rest.strip_prefix('-') {
        sign = -1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('+') {
        rest = r;
    }
    loop {
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        terms.push((sign, parse_term(&rest[..end], expr)?));
        if terms.len() > MAX_TERMS {
            return Err(format!("too many terms in {expr:?}"));
        }
        if end == rest.len() {
            return Ok(terms);
        }
        sign = if rest.as_bytes()[end] == b'-' { -1 } else { 1 };
        rest = &rest[end + 1..];
    }
}

fn parse_term(term: &str, expr: &str) -> Result<Term, String> {
    let bad = || format!("{expr:?} is not a dice expression (try 1d20+5 or 4d6kh3)");
    if term.is_empty() {
        return Err(bad());
    }
    let Some((count, rest)) = term.split_once('d') else {
        return term.parse().map(Term::Const).map_err(|_| bad());
    };
    let count: u32 = if count.is_empty() {
        1
    } else {
        count.parse().map_err(|_| bad())?
    };
    let (sides, keep) = if let Some((sides, n)) = rest.split_once("kh") {
        (sides, Keep::Highest(n.parse().map_err(|_| bad())?))
    } else if let Some((sides, n)) = rest.split_once("kl") {
        (sides, Keep::Lowest(n.parse().map_err(|_| bad())?))
    } else {
        (rest, Keep::All)
    };
    let sides: u32 = sides.parse().map_err(|_| bad())?;
    if !(1..=MAX_DICE).contains(&count) {
        return Err(format!("roll 1 to {MAX_DICE} dice at once, not {count}"));
    }
    if !(2..=MAX_SIDES).contains(&sides) {
        return Err(format!("a die has 2 to {MAX_SIDES} sides, not {sides}"));
    }
    if let Keep::Highest(n) | Keep::Lowest(n) = keep
        && (n == 0 || n > count)
    {
        return Err(format!("cannot keep {n} of {count} dice"));
    }
    Ok(Term::Dice { count, sides, keep })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripted(expr: &str, dice: &[u32]) -> Result<Roll, String> {
        roll(expr, &mut ScriptedDice::new(dice.iter().copied()))
    }

    #[test]
    fn sums_terms() {
        let r = scripted("2d6 + 3", &[4, 5]).unwrap();
        assert_eq!(r.total, 12);
        assert_eq!(r.dice.len(), 2);
        assert_eq!(scripted("d20-1d4-2", &[15, 3]).unwrap().total, 10);
        assert_eq!(scripted("-3+1d4", &[4]).unwrap().total, 1);
        assert_eq!(scripted("7", &[]).unwrap().total, 7);
    }

    #[test]
    fn keeps_highest_and_lowest() {
        let r = scripted("4d6kh3", &[1, 6, 3, 6]).unwrap();
        assert_eq!(r.total, 15);
        assert_eq!(
            r.dice.iter().map(|d| d.kept).collect::<Vec<_>>(),
            [false, true, true, true]
        );
        assert_eq!(scripted("2d20kl1", &[17, 4]).unwrap().total, 4);
    }

    #[test]
    fn rejects_bad_input() {
        for expr in [
            "", "d", "2d", "1d1", "0d6", "101d6", "1d6kh2", "1d6kh0", "abc", "1d6++2",
        ] {
            assert!(scripted(expr, &[1; 10]).is_err(), "{expr:?}");
        }
        assert!(scripted("1d6", &[7]).is_err());
        assert!(scripted("2d6", &[3]).is_err());
    }

    #[test]
    fn random_dice_stay_in_range() {
        for _ in 0..200 {
            let r = roll("1d6", &mut RandomDice).unwrap();
            assert!((1..=6).contains(&r.total));
        }
    }
}
