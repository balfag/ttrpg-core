//! Text inside a block: the markup the GM types, its pieces for drawing, and
//! the schema's inline nodes (`text` with marks, `hardBreak`, `mention`,
//! `inlineRoll`).

use std::ops::Range;

use serde_json::{Value, json};

/// Marks of a run of text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

/// A piece of markup; `range` is its bytes in the markup.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// Text as typed: the range holds exactly `text`.
    Text {
        text: String,
        marks: Marks,
        range: Range<usize>,
    },
    /// A delimiter or an escaping backslash: drawn faint, never stored.
    Marker {
        range: Range<usize>,
    },
    Break {
        range: Range<usize>,
    },
    Mention {
        kind: String,
        id: String,
        label: String,
        range: Range<usize>,
        /// The `@label` part shown; the rest is hidden.
        shown: Range<usize>,
    },
    Roll {
        formula: String,
        range: Range<usize>,
    },
}

impl Piece {
    pub fn range(&self) -> Range<usize> {
        match self {
            Piece::Text { range, .. }
            | Piece::Marker { range }
            | Piece::Break { range }
            | Piece::Mention { range, .. }
            | Piece::Roll { range, .. } => range.clone(),
        }
    }
}

const MENTION_KINDS: [&str; 3] = ["page", "scene", "token"];
const MAX_FORMULA: usize = 200;

/// Characters a backslash escapes.
fn escapable(c: char) -> bool {
    matches!(c, '\\' | '*' | '+' | '~' | '`' | '[' | ']' | '@')
}

/// The end of `[…]` that starts at `open` (the byte after `[`): the index of
/// the `]` before `(`, skipping escaped characters; `None` at a line end.
fn bracket_end(s: &str, open: usize) -> Option<usize> {
    let mut chars = s[open..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '\n' => return None,
            ']' if s[open + i + 1..].starts_with('(') => return Some(open + i),
            _ => {}
        }
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(n) = chars.clone().next()
            && escapable(n)
        {
            out.push(n);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// `[text](href)` at `at`: the link's href and where `](href)` sits.
fn link_at(s: &str, at: usize) -> Option<(String, Range<usize>)> {
    let close = bracket_end(s, at + 1)?;
    let rest = &s[close + 2..];
    let end = rest.find(')')?;
    let href = &rest[..end];
    let ok = !href.is_empty()
        && href.len() <= 2000
        && !href.contains(char::is_whitespace)
        && ["http://", "https://", "mailto:"]
            .iter()
            .any(|p| href.to_ascii_lowercase().starts_with(p));
    ok.then(|| (href.to_owned(), close..close + 2 + end + 1))
}

/// `@[label](kind:ID)` at `at`.
fn mention_at(s: &str, at: usize) -> Option<Piece> {
    let close = bracket_end(s, at + 2)?;
    let rest = &s[close + 2..];
    let end = rest.find(')')?;
    let (kind, id) = rest[..end].split_once(':')?;
    let ulid = id.len() == 26
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || (c.is_ascii_uppercase() && !"ILOU".contains(c)));
    if !MENTION_KINDS.contains(&kind) || !ulid {
        return None;
    }
    Some(Piece::Mention {
        kind: kind.to_owned(),
        id: id.to_owned(),
        label: unescape(&s[at + 2..close]),
        range: at..close + 2 + end + 1,
        shown: at..close,
    })
}

/// `[[formula]]` at `at`.
fn roll_at(s: &str, at: usize) -> Option<Piece> {
    let body = &s[at + 2..];
    let end = body.find("]]")?;
    let formula = &body[..end];
    let ok = !formula.trim().is_empty()
        && formula.chars().count() <= MAX_FORMULA
        && !formula.contains(['\n', '[', ']'])
        // A formula the server cannot roll stays text.
        && super::formula::valid(formula);
    ok.then(|| Piece::Roll {
        formula: formula.trim().to_owned(),
        range: at..at + 2 + end + 2,
    })
}

/// The pieces of markup, in order and covering it whole.
pub fn parse(s: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut marks = Marks::default();
    // Where the open link's `](href)` sits.
    let mut link_close: Option<Range<usize>> = None;
    let mut i = 0;
    let text = |out: &mut Vec<Piece>, marks: &Marks, range: Range<usize>| {
        if let Some(Piece::Text {
            text,
            marks: m,
            range: r,
        }) = out.last_mut()
            && m == marks
            && r.end == range.start
        {
            text.push_str(&s[range.clone()]);
            r.end = range.end;
            return;
        }
        out.push(Piece::Text {
            text: s[range.clone()].to_owned(),
            marks: marks.clone(),
            range,
        });
    };
    while i < s.len() {
        if let Some(close) = link_close.clone()
            && i == close.start
        {
            out.push(Piece::Marker {
                range: close.clone(),
            });
            marks.link = None;
            link_close = None;
            i = close.end;
            continue;
        }
        let rest = &s[i..];
        let c = rest.chars().next().unwrap_or_default();
        let next = rest[c.len_utf8()..].chars().next();
        let one = i..i + c.len_utf8();
        if marks.code {
            match (c, next) {
                ('\\', Some(n)) if n == '`' || n == '\\' => {
                    out.push(Piece::Marker { range: i..i + 1 });
                    text(&mut out, &marks, i + 1..i + 2);
                    i += 2;
                }
                ('`', _) => {
                    out.push(Piece::Marker { range: one.clone() });
                    marks.code = false;
                    i = one.end;
                }
                _ => {
                    text(&mut out, &marks, one.clone());
                    i = one.end;
                }
            }
            continue;
        }
        match (c, next) {
            ('\\', Some(n)) if escapable(n) => {
                out.push(Piece::Marker { range: i..i + 1 });
                text(&mut out, &marks, i + 1..i + 1 + n.len_utf8());
                i += 1 + n.len_utf8();
            }
            ('\n', _) => {
                out.push(Piece::Break { range: one.clone() });
                i = one.end;
            }
            ('*', Some('*')) => {
                out.push(Piece::Marker { range: i..i + 2 });
                marks.bold = !marks.bold;
                i += 2;
            }
            ('*', _) => {
                out.push(Piece::Marker { range: one.clone() });
                marks.italic = !marks.italic;
                i = one.end;
            }
            ('+', Some('+')) => {
                out.push(Piece::Marker { range: i..i + 2 });
                marks.underline = !marks.underline;
                i += 2;
            }
            ('~', Some('~')) => {
                out.push(Piece::Marker { range: i..i + 2 });
                marks.strike = !marks.strike;
                i += 2;
            }
            ('`', _) => {
                out.push(Piece::Marker { range: one.clone() });
                marks.code = true;
                i = one.end;
            }
            ('@', Some('[')) if mention_at(s, i).is_some() => {
                let m = mention_at(s, i).expect("checked");
                i = m.range().end;
                out.push(m);
            }
            ('[', Some('[')) if roll_at(s, i).is_some() => {
                let r = roll_at(s, i).expect("checked");
                i = r.range().end;
                out.push(r);
            }
            ('[', _) if link_close.is_none() && link_at(s, i).is_some() => {
                let (href, close) = link_at(s, i).expect("checked");
                out.push(Piece::Marker { range: one.clone() });
                marks.link = Some(href);
                link_close = Some(close);
                i = one.end;
            }
            _ => {
                text(&mut out, &marks, one.clone());
                i = one.end;
            }
        }
    }
    out
}

/// The text a reader sees: no markup, a mention as its label, a roll as its
/// formula.
pub fn plain(s: &str) -> String {
    parse(s)
        .into_iter()
        .map(|p| match p {
            Piece::Text { text, .. } => text,
            Piece::Break { .. } => "\n".to_owned(),
            Piece::Mention { label, .. } => label,
            Piece::Roll { formula, .. } => formula,
            Piece::Marker { .. } => String::new(),
        })
        .collect()
}

fn marks_json(m: &Marks) -> Vec<Value> {
    let mut out = Vec::new();
    for (on, name) in [
        (m.bold, "bold"),
        (m.italic, "italic"),
        (m.underline, "underline"),
        (m.strike, "strike"),
        (m.code, "code"),
    ] {
        if on {
            out.push(json!({"type": name}));
        }
    }
    if let Some(href) = &m.link {
        out.push(json!({"type": "link", "attrs": {"href": href}}));
    }
    out
}

/// The schema's inline nodes of markup.
pub fn to_json(s: &str) -> Vec<Value> {
    nodes_of(&parse(s))
}

fn nodes_of(pieces: &[Piece]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut run: Option<(String, Marks)> = None;
    let flush = |out: &mut Vec<Value>, run: &mut Option<(String, Marks)>| {
        if let Some((text, marks)) = run.take()
            && !text.is_empty()
        {
            let mut node = json!({"type": "text", "text": text});
            let marks = marks_json(&marks);
            if !marks.is_empty() {
                node["marks"] = Value::Array(marks);
            }
            out.push(node);
        }
    };
    for p in pieces {
        match p {
            Piece::Text { text, marks, .. } => match &mut run {
                Some((t, m)) if m == marks => t.push_str(text),
                _ => {
                    flush(&mut out, &mut run);
                    run = Some((text.clone(), marks.clone()));
                }
            },
            Piece::Marker { .. } => {}
            Piece::Break { .. } => {
                flush(&mut out, &mut run);
                out.push(json!({"type": "hardBreak"}));
            }
            Piece::Mention {
                kind, id, label, ..
            } => {
                flush(&mut out, &mut run);
                out.push(
                    json!({"type": "mention", "attrs": {"id": id, "kind": kind, "label": label}}),
                );
            }
            Piece::Roll { formula, .. } => {
                flush(&mut out, &mut run);
                out.push(json!({"type": "inlineRoll", "attrs": {"formula": formula}}));
            }
        }
    }
    flush(&mut out, &mut run);
    out
}

fn has_mark(node: &Value, name: &str) -> bool {
    node.get("marks")
        .and_then(Value::as_array)
        .is_some_and(|ms| ms.iter().any(|m| m["type"] == name))
}

fn marks_of(node: &Value) -> Marks {
    Marks {
        bold: has_mark(node, "bold"),
        italic: has_mark(node, "italic"),
        underline: has_mark(node, "underline"),
        strike: has_mark(node, "strike"),
        code: has_mark(node, "code"),
        link: node
            .get("marks")
            .and_then(Value::as_array)
            .and_then(|ms| ms.iter().find(|m| m["type"] == "link"))
            .and_then(|m| m["attrs"]["href"].as_str())
            .map(str::to_owned),
    }
}

/// Writes text so that it reads back as itself.
fn escape_text(out: &mut String, text: &str, code: bool) {
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let escape = if code {
            matches!(c, '`' | '\\')
        } else {
            match c {
                '\\' | '*' | '`' | '[' | ']' => true,
                // A pair is a marker; a lone one next to a marker could join it.
                '+' | '~' => {
                    let prev = i.checked_sub(1).map(|p| chars[p]);
                    let next = chars.get(i + 1).copied();
                    prev == Some(c) || next == Some(c) || prev.is_none() || next.is_none()
                }
                _ => false,
            }
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
}

/// The markup of a mention.
pub fn mention(label: &str, kind: &str, id: &str) -> String {
    format!("@[{}]({kind}:{id})", escape_label(label))
}

/// The markup with each mention's label from `name` (by kind and id), where
/// it gives one; the rest is kept as typed.
pub fn relabel(s: &str, name: impl Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut at = 0;
    for piece in parse(s) {
        if let Piece::Mention {
            kind,
            id,
            label,
            range,
            ..
        } = &piece
            && let Some(now) = name(kind, id).filter(|n| n != label && !n.is_empty())
        {
            out.push_str(&s[at..range.start]);
            out.push_str(&mention(&now, kind, id));
            at = range.end;
        }
    }
    out.push_str(&s[at..]);
    out
}

/// The markup with mentions as their labels and rolls as their formulas:
/// what a handout shows, since players cannot follow either.
pub fn flatten(s: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for piece in parse(s) {
        let (range, text) = match &piece {
            Piece::Mention { range, label, .. } => (range.clone(), label.clone()),
            Piece::Roll { range, formula } => (range.clone(), formula.clone()),
            _ => continue,
        };
        out.push_str(&s[at..range.start]);
        escape_text(&mut out, &text, false);
        at = range.end;
    }
    out.push_str(&s[at..]);
    out
}

fn escape_label(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Markup of the schema's inline nodes.
pub fn to_markup(nodes: &[Value]) -> Result<String, String> {
    let mut out = String::new();
    let mut cur = Marks::default();
    let set = |out: &mut String, cur: &mut Marks, want: &Marks| {
        if cur == want {
            return;
        }
        // Inside code nothing else is markup: leave it first, enter it last.
        if cur.code {
            out.push('`');
            cur.code = false;
        }
        if cur.link.is_some() && cur.link != want.link {
            let href = cur.link.take().unwrap_or_default();
            out.push_str("](");
            out.push_str(&href);
            out.push(')');
        }
        for (on, want_on, marker) in [
            (&mut cur.bold, want.bold, "**"),
            (&mut cur.italic, want.italic, "*"),
            (&mut cur.underline, want.underline, "++"),
            (&mut cur.strike, want.strike, "~~"),
        ] {
            if *on != want_on {
                out.push_str(marker);
                *on = want_on;
            }
        }
        if cur.link.is_none() && want.link.is_some() {
            out.push('[');
            cur.link = want.link.clone();
        }
        if want.code {
            out.push('`');
            cur.code = true;
        }
    };
    for n in nodes {
        match n.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                let text = n.get("text").and_then(Value::as_str).unwrap_or("");
                set(&mut out, &mut cur, &marks_of(n));
                escape_text(&mut out, text, cur.code);
            }
            "hardBreak" => {
                set(&mut out, &mut cur, &Marks::default());
                out.push('\n');
            }
            "mention" => {
                set(&mut out, &mut cur, &Marks::default());
                let a = &n["attrs"];
                let s = |k: &str| a[k].as_str().unwrap_or("").to_owned();
                out.push_str(&format!(
                    "@[{}]({}:{})",
                    escape_label(&s("label")),
                    s("kind"),
                    s("id")
                ));
            }
            "inlineRoll" => {
                set(&mut out, &mut cur, &Marks::default());
                let formula = n["attrs"]["formula"].as_str().unwrap_or("");
                out.push_str(&format!("[[{formula}]]"));
            }
            other => return Err(format!("unknown inline node {other:?}")),
        }
    }
    set(&mut out, &mut cur, &Marks::default());
    Ok(out)
}

/// Markup cut at a byte position: each half keeps the marks it had, so
/// `**bo|ld**` gives `**bo**` and `**ld**`. A cut inside a delimiter, a
/// mention or a roll moves to its start.
pub fn split(s: &str, at: usize) -> (String, String) {
    let pieces = parse(s);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for p in pieces {
        let r = p.range();
        if r.end <= at {
            left.push(p);
        } else if r.start >= at {
            right.push(p);
        } else if let Piece::Text { text, marks, range } = p {
            let cut = at - range.start;
            left.push(Piece::Text {
                text: text[..cut].to_owned(),
                marks: marks.clone(),
                range: range.start..at,
            });
            right.push(Piece::Text {
                text: text[cut..].to_owned(),
                marks,
                range: at..range.end,
            });
        } else {
            right.push(p);
        }
    }
    let markup = |ps: &[Piece]| to_markup(&nodes_of(ps)).unwrap_or_default();
    (markup(&left), markup(&right))
}

/// Two blocks' markup joined; the cursor goes to where the second begins.
/// Marks the two share merge, so the place is found by the plain text.
pub fn join(a: &str, b: &str) -> (String, usize) {
    let mut nodes = to_json(a);
    let left = plain(&to_markup(&nodes).unwrap_or_default())
        .chars()
        .count();
    nodes.extend(to_json(b));
    let joined = to_markup(&nodes).unwrap_or_default();
    let at = caret_at(&joined, left);
    (joined, at)
}

/// The character of markup `s` after `n` characters of its plain text,
/// inside the marks of the text before it.
fn caret_at(s: &str, n: usize) -> usize {
    let chars = |b: usize| s[..b].chars().count();
    let mut left = n;
    for p in parse(s) {
        let r = p.range();
        let len = match &p {
            Piece::Text { text, .. } => {
                let len = text.chars().count();
                if left <= len {
                    return chars(r.start) + left;
                }
                len
            }
            Piece::Break { .. } => 1,
            Piece::Mention { label, .. } => label.chars().count(),
            Piece::Roll { formula, .. } => formula.chars().count(),
            Piece::Marker { .. } => 0,
        };
        if left == 0 {
            return chars(r.start);
        }
        if left <= len {
            return chars(r.end);
        }
        left -= len;
    }
    s.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(s: &str) -> String {
        to_markup(&to_json(s)).unwrap()
    }

    #[test]
    fn marks_read_and_write_back() {
        for s in [
            "plain",
            "**bold** and *italic*",
            "++under++ ~~gone~~ `code`",
            "***both***",
            "[a link](https://example.com/a?b=1) after",
            "**[bold link](https://x.org)**",
            "a\nb",
            "hi @[Мирта](page:01HZX3K9M2N4P6Q8R0S1T2V3W4) and [[2d6+3]]",
            "`a*b` stays",
        ] {
            assert_eq!(round(s), s, "{s}");
        }
    }

    #[test]
    fn characters_that_look_like_markup_are_escaped() {
        let text = "5 * 3 = [15] \\ a++ ~~ 1d20+3 +x";
        let nodes = vec![json!({"type": "text", "text": text})];
        let markup = to_markup(&nodes).unwrap();
        assert_eq!(plain(&markup), text);
        assert_eq!(to_json(&markup), nodes);
        // A plus inside a formula stays readable.
        assert!(markup.contains("1d20+3"));
    }

    #[test]
    fn code_hides_other_markup() {
        let nodes = vec![json!({"type": "text", "text": "**x** `y`",
            "marks": [{"type": "bold"}, {"type": "code"}]})];
        let markup = to_markup(&nodes).unwrap();
        assert_eq!(to_json(&markup), nodes);
    }

    #[test]
    fn unfinished_markup_is_text_or_runs_to_the_end() {
        // An unclosed bold runs to the end, as while typing.
        assert_eq!(
            to_json("a **b"),
            vec![
                json!({"type": "text", "text": "a "}),
                json!({"type": "text", "text": "b", "marks": [{"type": "bold"}]})
            ]
        );
        // Not a link, mention or roll: text.
        for s in ["[x](ftp://a)", "[x]", "@[x](page:nope)", "[[]]", "[[1d6"] {
            assert_eq!(plain(s), s, "{s}");
        }
    }

    #[test]
    fn mentions_take_current_names_and_rolls_need_a_formula() {
        let id = "01JABCDEFGHJKMNPQRSTVWXYZ0";
        let s = format!(
            "К {} и [[2d6+3]], но [[огонь]]",
            mention("Старое [имя]", "page", id)
        );
        let now = relabel(&s, |k, i| {
            (k == "page" && i == id).then(|| "Новое".to_owned())
        });
        assert_eq!(
            now,
            format!("К @[Новое](page:{id}) и [[2d6+3]], но [[огонь]]")
        );
        assert_eq!(plain(&now), "К Новое и 2d6+3, но [[огонь]]");
        let rolls = parse(&now)
            .into_iter()
            .filter(|p| matches!(p, Piece::Roll { .. }))
            .count();
        assert_eq!(rolls, 1);
        assert_eq!(plain(&flatten(&s)), "К Старое [имя] и 2d6+3, но [[огонь]]");
        assert!(
            !parse(&flatten(&s))
                .iter()
                .any(|p| matches!(p, Piece::Mention { .. } | Piece::Roll { .. }))
        );
    }

    #[test]
    fn mention_labels_keep_brackets() {
        let nodes = vec![json!({"type": "mention", "attrs": {
            "id": "01HZX3K9M2N4P6Q8R0S1T2V3W4", "kind": "page", "label": "a [b] \\c"}})];
        let markup = to_markup(&nodes).unwrap();
        assert_eq!(to_json(&markup), nodes);
        assert_eq!(plain(&markup), "a [b] \\c");
    }

    #[test]
    fn splitting_keeps_the_marks_on_both_sides() {
        let s = "a **bold** z";
        let at = s.find("ld").unwrap();
        assert_eq!(split(s, at), ("a **bo**".into(), "**ld** z".into()));
        assert_eq!(split(s, 0), (String::new(), s.into()));
        assert_eq!(split(s, s.len()), (s.into(), String::new()));
        // Inside a delimiter: the cut moves before it.
        let (l, r) = split("**b**", 1);
        assert_eq!((l.as_str(), r.as_str()), ("", "**b**"));
    }

    #[test]
    fn joining_puts_the_cursor_between() {
        let (s, at) = join("**a**", "b");
        assert_eq!(s, "**a**b");
        assert_eq!(at, 3);
        // Marks that merge: the caret stays between the two texts.
        let (s, at) = join("**жи**", "**р**ный");
        assert_eq!(s, "**жир**ный");
        assert_eq!(at, 4);
        let (_, at) = join("", "x");
        assert_eq!(at, 0);
        let (s, _) = join("**a**", "**b**");
        assert_eq!(s, "**ab**");
    }

    #[test]
    fn pieces_cover_the_markup() {
        let s = "x **y** \\* [l](https://a.b) @[M](page:01HZX3K9M2N4P6Q8R0S1T2V3W4) [[d4]]\nz";
        let mut at = 0;
        for p in parse(s) {
            assert_eq!(p.range().start, at, "{p:?}");
            at = p.range().end;
        }
        assert_eq!(at, s.len());
    }
}
