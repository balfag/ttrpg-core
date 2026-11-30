//! The page editor: a page's blocks edited in place. Text is typed as markup
//! and drawn styled; Enter splits a block, Backspace at its start joins it to
//! the one above, `/` in an empty block opens the list of blocks, and
//! Markdown-like starts (`# `, `- `, `1. `, `[] `, `> `, `---`, ```` ``` ````)
//! turn a paragraph into another block.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Frame, Galley, Id, Key, KeyboardShortcut,
    Margin, Modifiers, PopupCloseBehavior, Rect, RectAlign, Response, RichText, Sense, Stroke,
    TextBuffer, TextEdit, Ui, pos2,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    text_edit::TextEditState,
    vec2,
};

use crate::i18n::{Key as T, Lang, tr};
use crate::theme::{color, family};
use crate::wiki::doc::{Block, Cell, DEFAULT_EMOJI, Item, ListKind, Node};
use crate::wiki::inline::{self, Piece};
use crate::wiki::net::{MentionHit, RefInfo};

/// Room left of a block for its "+" and "⋮⋮"; blocks inside others have
/// only the "⋮⋮".
const GUTTER: f32 = 44.0;
const NESTED_GUTTER: f32 = 20.0;
const BODY: f32 = 15.0;
const ROW: f32 = 24.0;

/// Where the caret goes: a text block by its key, at a character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub key: u64,
    pub at: usize,
}

/// Puts the caret into a page's block on the next frame.
pub fn focus(ctx: &egui::Context, page_id: &str, focus: Focus) {
    ctx.data_mut(|d| d.insert_temp(focus_id(page_id), focus));
    ctx.request_repaint();
}

fn focus_id(page_id: &str) -> Id {
    Id::unique(("wiki-focus", page_id))
}

/// What the editor needs from the wiki and tells it, about mentions and
/// rolls.
#[derive(Debug, Default)]
pub struct Env {
    /// Mentioned objects by "kind:id", as the server named them.
    pub refs: std::collections::HashMap<String, RefInfo>,
    /// The `@` menu's last answer, and the query it is for.
    pub hits: Vec<MentionHit>,
    pub hits_for: Option<String>,
    /// Out: what is typed after `@`, while its menu is open.
    pub search: Option<String>,
    /// Out: a mention clicked, as kind and id.
    pub follow: Option<(String, String)>,
    /// Out: a roll clicked, as formula and visibility.
    pub roll: Option<(String, String)>,
    /// Out: blocks to show to players.
    pub handout: Option<Vec<Node>>,
}

impl Env {
    fn gone(&self) -> std::collections::HashSet<String> {
        self.refs
            .iter()
            .filter(|(_, r)| !r.exists)
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// The `@` menu of a block: where its `@` is, and the highlighted entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mention {
    key: u64,
    /// The byte of the `@`.
    start: usize,
    selected: usize,
    rect: Option<Rect>,
}

/// The longest text after `@` the menu searches for.
const MAX_MENTION_QUERY: usize = 40;

/// The "/" menu of a block: which block, and the highlighted entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slash {
    key: u64,
    selected: usize,
    /// Where the menu was drawn last frame, for clicks into it.
    rect: Option<Rect>,
}

struct Editor {
    lang: Lang,
    /// The caret asked for this frame.
    focus: Option<Focus>,
    /// The caret to put next frame.
    next: Option<Focus>,
    changed: bool,
    slash: Option<Slash>,
    mention: Option<Mention>,
    env: Env,
    /// Mentions whose objects are gone, by "kind:id".
    gone: Arc<std::collections::HashSet<String>>,
    /// How many lists of blocks deep the drawing is: 1 is the page's.
    depth: usize,
}

impl Editor {
    fn go(&mut self, key: u64, at: usize) {
        self.next = Some(Focus { key, at });
    }
}

/// Draws and edits the blocks; whether anything changed. `env` carries
/// mentions and rolls both ways.
pub fn show(ui: &mut Ui, lang: Lang, page_id: &str, blocks: &mut Vec<Node>, env: &mut Env) -> bool {
    let fid = focus_id(page_id);
    let sid = Id::unique(("wiki-slash", page_id));
    let mid = Id::unique(("wiki-mention", page_id));
    let gone = Arc::new(env.gone());
    // The outputs are this frame's only.
    env.search = None;
    env.follow = None;
    env.roll = None;
    env.handout = None;
    let mut ed = Editor {
        lang,
        focus: ui.data_mut(|d| d.remove_temp::<Focus>(fid)),
        next: None,
        changed: false,
        slash: ui.data(|d| d.get_temp::<Slash>(sid)),
        mention: ui.data(|d| d.get_temp::<Mention>(mid)),
        env: std::mem::take(env),
        gone,
        depth: 0,
    };
    if blocks.is_empty() {
        *blocks = crate::wiki::doc::empty();
        ed.changed = true;
    }
    // Edges of the page: nowhere further to go.
    let _ = list(ui, &mut ed, blocks, 0);

    // A click under the last block writes on: into an empty paragraph there.
    let rest = ui.available_height().clamp(48.0, 160.0);
    let (rect, below) = ui.allocate_exact_size(vec2(ui.available_width(), rest), Sense::click());
    if below.clicked() {
        let ends_empty =
            matches!(blocks.last().map(|n| &n.block), Some(Block::Paragraph(t)) if t.is_empty());
        if !ends_empty {
            blocks.push(Node::new(Block::Paragraph(String::new())));
            ed.changed = true;
        }
        if let Some(last) = blocks.last() {
            ed.go(last.key, 0);
        }
    }
    let _ = rect;

    if let Some(f) = ed.next {
        focus(ui.ctx(), page_id, f);
    }
    ui.data_mut(|d| match ed.slash {
        Some(s) => {
            d.insert_temp(sid, s);
        }
        None => {
            d.remove::<Slash>(sid);
        }
    });
    ui.data_mut(|d| match ed.mention {
        Some(m) => {
            d.insert_temp(mid, m);
        }
        None => {
            d.remove::<Mention>(mid);
        }
    });
    *env = ed.env;
    ed.changed
}

/// What a block asks of the list it is in.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    /// Enter: the text after the caret goes into a new paragraph below.
    Split(String),
    /// Enter at the start of text: an empty paragraph above.
    Above,
    /// Backspace at the start.
    Merge,
    /// The caret leaves upwards or downwards.
    Prev,
    Next,
    /// Another block in its place; `then` a paragraph after it to write on.
    Replace {
        block: Block,
        then: bool,
    },
    Remove,
    MoveUp,
    MoveDown,
    AddBelow,
    /// A list item `index` leaves the list as a paragraph.
    Lift(usize),
}

/// The blocks of `nodes` from `start` on; the act that leaves the list.
fn list(ui: &mut Ui, ed: &mut Editor, nodes: &mut Vec<Node>, start: usize) -> Option<Act> {
    let mut act = None;
    ed.depth += 1;
    for (i, node) in nodes.iter_mut().enumerate().skip(start) {
        if let Some(a) = block(ui, ed, node) {
            act = Some((i, a));
        }
    }
    ed.depth -= 1;
    let (i, a) = act?;
    ed.changed = true;
    apply(ed, nodes, start, i, a)
}

fn apply(ed: &mut Editor, nodes: &mut Vec<Node>, start: usize, i: usize, act: Act) -> Option<Act> {
    match act {
        Act::Split(rest) => {
            let node = Node::new(Block::Paragraph(rest));
            ed.go(node.key, 0);
            nodes.insert(i + 1, node);
        }
        Act::Above => {
            nodes.insert(i, Node::new(Block::Paragraph(String::new())));
            ed.go(nodes[i + 1].key, 0);
        }
        Act::Merge => {
            // A heading becomes text first, as in other editors.
            if let Block::Heading { text, .. } = &mut nodes[i].block {
                let text = std::mem::take(text);
                nodes[i].block = Block::Paragraph(text);
                ed.go(nodes[i].key, 0);
                return None;
            }
            if i == start {
                return Some(Act::Merge);
            }
            let text = text_of(&nodes[i].block).unwrap_or_default();
            let prev = &mut nodes[i - 1];
            let solid = matches!(prev.block, Block::Rule | Block::Image { .. });
            match last_text(prev) {
                Some((key, prev_text)) => {
                    let (joined, at) = inline::join(prev_text, &text);
                    *prev_text = joined;
                    ed.go(key, at);
                    nodes.remove(i);
                }
                None if solid => {
                    nodes.remove(i - 1);
                    ed.go(nodes[i - 1].key, 0);
                }
                None if text.is_empty() => {
                    nodes.remove(i);
                    ed.go(last_key(&nodes[i - 1]), usize::MAX);
                }
                None => ed.go(last_key(&nodes[i - 1]), usize::MAX),
            }
        }
        Act::Prev => {
            if i == start {
                return Some(Act::Prev);
            }
            ed.go(last_key(&nodes[i - 1]), usize::MAX);
        }
        Act::Next => {
            if i + 1 >= nodes.len() {
                return Some(Act::Next);
            }
            ed.go(first_key(&nodes[i + 1]), 0);
        }
        Act::Replace { block, then } => {
            nodes[i].block = block;
            if then {
                let node = Node::new(Block::Paragraph(String::new()));
                ed.go(node.key, 0);
                nodes.insert(i + 1, node);
            } else {
                ed.go(first_key(&nodes[i]), 0);
            }
        }
        Act::Remove => {
            nodes.remove(i);
            if nodes.len() <= start {
                nodes.push(Node::new(Block::Paragraph(String::new())));
            }
            let at = i.min(nodes.len() - 1).max(start);
            ed.go(first_key(&nodes[at]), 0);
        }
        Act::MoveUp if i > start => nodes.swap(i, i - 1),
        Act::MoveDown if i + 1 < nodes.len() => nodes.swap(i, i + 1),
        Act::MoveUp | Act::MoveDown => {}
        Act::AddBelow => {
            let node = Node::new(Block::Paragraph(String::new()));
            ed.go(node.key, 0);
            nodes.insert(i + 1, node);
        }
        Act::Lift(index) => {
            let Block::List { kind, items } = &mut nodes[i].block else {
                return None;
            };
            let kind = *kind;
            let after: Vec<Item> = items.split_off(index + 1);
            let item = items.pop()?;
            let mut out = Vec::new();
            if !items.is_empty() {
                out.push(Node {
                    key: nodes[i].key,
                    block: nodes[i].block.clone(),
                });
            }
            let mut lifted = item.blocks;
            if !matches!(lifted.first().map(|n| &n.block), Some(Block::Paragraph(_))) {
                lifted.insert(0, Node::new(Block::Paragraph(String::new())));
            }
            ed.go(lifted[0].key, 0);
            out.extend(lifted);
            if !after.is_empty() {
                let kind = match kind {
                    ListKind::Ordered(s) => ListKind::Ordered(s + index as u32 + 1),
                    k => k,
                };
                out.push(Node::new(Block::List { kind, items: after }));
            }
            nodes.splice(i..=i, out);
        }
    }
    None
}

/// The text a block holds as a line: a paragraph's or a heading's.
fn text_of(block: &Block) -> Option<String> {
    match block {
        Block::Paragraph(t) | Block::Heading { text: t, .. } => Some(t.clone()),
        _ => None,
    }
}

/// The last line of text in a block, to join text into.
fn last_text(node: &mut Node) -> Option<(u64, &mut String)> {
    let key = node.key;
    match &mut node.block {
        Block::Paragraph(t) | Block::Heading { text: t, .. } => Some((key, t)),
        Block::List { items, .. } => {
            let first = items.last_mut()?.blocks.first_mut()?;
            let key = first.key;
            match &mut first.block {
                Block::Paragraph(t) => Some((key, t)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The key of the first place to write in a block.
fn first_key(node: &Node) -> u64 {
    match &node.block {
        Block::List { items, .. } => items
            .first()
            .and_then(|i| i.blocks.first())
            .map_or(node.key, first_key),
        Block::Quote(b) | Block::Callout { blocks: b, .. } => b.first().map_or(node.key, first_key),
        Block::Table(rows) => rows
            .first()
            .and_then(|r| r.first())
            .and_then(|c| c.blocks.first())
            .map_or(node.key, first_key),
        _ => node.key,
    }
}

/// The key of the last place to write in a block.
fn last_key(node: &Node) -> u64 {
    match &node.block {
        Block::List { items, .. } => items
            .last()
            .and_then(|i| i.blocks.last())
            .map_or(node.key, last_key),
        Block::Quote(b) | Block::Callout { blocks: b, .. } => b.last().map_or(node.key, last_key),
        Block::Details {
            open: true, blocks, ..
        } => blocks.last().map_or(node.key, last_key),
        Block::Table(rows) => rows
            .last()
            .and_then(|r| r.last())
            .and_then(|c| c.blocks.last())
            .map_or(node.key, last_key),
        _ => node.key,
    }
}

/// The kinds of block the GM can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    H1,
    H2,
    H3,
    Bullet,
    Numbered,
    Task,
    Quote,
    Callout,
    Details,
    Code,
    Table,
    Rule,
}

const KINDS: [Kind; 13] = [
    Kind::Text,
    Kind::H1,
    Kind::H2,
    Kind::H3,
    Kind::Bullet,
    Kind::Numbered,
    Kind::Task,
    Kind::Quote,
    Kind::Callout,
    Kind::Details,
    Kind::Code,
    Kind::Table,
    Kind::Rule,
];

impl Kind {
    fn name(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                Kind::Text => T::BlockText,
                Kind::H1 => T::BlockH1,
                Kind::H2 => T::BlockH2,
                Kind::H3 => T::BlockH3,
                Kind::Bullet => T::BlockBullet,
                Kind::Numbered => T::BlockNumbered,
                Kind::Task => T::BlockTask,
                Kind::Quote => T::BlockQuote,
                Kind::Callout => T::BlockCallout,
                Kind::Details => T::BlockDetails,
                Kind::Code => T::BlockCode,
                Kind::Table => T::BlockTable,
                Kind::Rule => T::BlockRule,
            },
        )
    }

    /// Words that find it in the "/" menu besides its name.
    fn aliases(self) -> &'static str {
        match self {
            Kind::Text => "text paragraph p текст абзац",
            Kind::H1 => "h1 # heading заголовок",
            Kind::H2 => "h2 ## heading заголовок",
            Kind::H3 => "h3 ### heading заголовок",
            Kind::Bullet => "ul - bullet list список",
            Kind::Numbered => "ol 1. numbered list список",
            Kind::Task => "todo task checkbox [] задачи чекбокс",
            Kind::Quote => "> quote цитата",
            Kind::Callout => "callout note info выноска заметка",
            Kind::Details => "toggle details spoiler раскрывающийся спойлер",
            Kind::Code => "``` code код",
            Kind::Table => "table таблица",
            Kind::Rule => "--- hr divider rule разделитель линия",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::Text => "¶",
            Kind::H1 => "H1",
            Kind::H2 => "H2",
            Kind::H3 => "H3",
            Kind::Bullet => "•",
            Kind::Numbered => "1.",
            Kind::Task => "☑",
            Kind::Quote => "❝",
            Kind::Callout => "💡",
            Kind::Details => "▸",
            Kind::Code => "</>",
            Kind::Table => "▦",
            Kind::Rule => "—",
        }
    }

    /// A block of this kind holding `text`.
    pub fn make(self, text: String) -> Block {
        let para = |t: String| vec![Node::new(Block::Paragraph(t))];
        match self {
            Kind::Text => Block::Paragraph(text),
            Kind::H1 => Block::Heading { level: 1, text },
            Kind::H2 => Block::Heading { level: 2, text },
            Kind::H3 => Block::Heading { level: 3, text },
            Kind::Bullet => Block::List {
                kind: ListKind::Bullet,
                items: vec![Item::new(text)],
            },
            Kind::Numbered => Block::List {
                kind: ListKind::Ordered(1),
                items: vec![Item::new(text)],
            },
            Kind::Task => Block::List {
                kind: ListKind::Task,
                items: vec![Item::new(text)],
            },
            Kind::Quote => Block::Quote(para(text)),
            Kind::Callout => Block::Callout {
                emoji: DEFAULT_EMOJI.to_owned(),
                blocks: para(text),
            },
            Kind::Details => Block::Details {
                open: true,
                summary: text,
                blocks: para(String::new()),
            },
            Kind::Code => Block::Code {
                language: String::new(),
                text: inline::plain(&text),
            },
            Kind::Table => Block::Table(vec![
                vec![Cell::new(true), Cell::new(true)],
                vec![Cell::new(false), Cell::new(false)],
            ]),
            Kind::Rule => Block::Rule,
        }
    }

    /// The kinds the "/" menu shows for what was typed after the slash.
    fn matching(query: &str, lang: Lang) -> Vec<Kind> {
        let q = query.trim().to_lowercase();
        KINDS
            .into_iter()
            .filter(|k| {
                q.is_empty()
                    || k.name(lang).to_lowercase().contains(&q)
                    || k.aliases().split(' ').any(|a| a.starts_with(&q))
            })
            .collect()
    }
}

/// The block a paragraph's Markdown-like start turns it into.
pub fn shortcut(text: &str) -> Option<(Kind, String)> {
    if text == "---" {
        return Some((Kind::Rule, String::new()));
    }
    if text == "```" {
        return Some((Kind::Code, String::new()));
    }
    const STARTS: [(&str, Kind); 10] = [
        ("### ", Kind::H3),
        ("## ", Kind::H2),
        ("# ", Kind::H1),
        ("- ", Kind::Bullet),
        ("* ", Kind::Bullet),
        ("1. ", Kind::Numbered),
        ("[] ", Kind::Task),
        ("[ ] ", Kind::Task),
        ("> ", Kind::Quote),
        ("\" ", Kind::Quote),
    ];
    STARTS
        .iter()
        .find_map(|(p, k)| text.strip_prefix(p).map(|rest| (*k, rest.to_owned())))
}

/// The text of a block, to carry into another kind.
fn carried(block: &Block) -> String {
    match block {
        Block::Paragraph(t) | Block::Heading { text: t, .. } => t.clone(),
        Block::Details { summary, .. } => summary.clone(),
        Block::Code { text, .. } => text.replace('\n', " "),
        Block::List { items, .. } => items
            .first()
            .and_then(|i| i.blocks.first())
            .and_then(|n| text_of(&n.block))
            .unwrap_or_default(),
        Block::Quote(b) | Block::Callout { blocks: b, .. } => b
            .first()
            .and_then(|n| text_of(&n.block))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// A block with its handle in the gutter.
fn block(ui: &mut Ui, ed: &mut Editor, node: &mut Node) -> Option<Act> {
    let mut act = None;
    let gutter = if ed.depth <= 1 { GUTTER } else { NESTED_GUTTER };
    let top = ui.cursor().min;
    let width = ui.available_width();
    let inner = (width - gutter).max(40.0);
    let content = ui
        .scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                pos2(top.x + gutter, top.y),
                vec2(inner, f32::INFINITY),
            )),
            |ui| {
                ui.set_width(inner);
                act = body(ui, ed, node);
            },
        )
        .response
        .rect;
    let row = Rect::from_min_max(top, pos2(top.x + width, content.bottom()));
    // The handle first: placing its buttons moves the cursor back up, and
    // the row then takes it to the bottom again.
    if let Some(a) = handle(ui, ed, node, row, gutter) {
        act = Some(a);
    }
    ui.allocate_rect(row, Sense::hover());
    let gap = match node.block {
        Block::Heading { .. } => 8.0,
        _ => 4.0,
    };
    ui.add_space(gap);
    act
}

/// The "+" and "⋮⋮" buttons left of a block, seen on hover.
fn handle(ui: &mut Ui, ed: &mut Editor, node: &Node, row: Rect, gutter: f32) -> Option<Act> {
    let lang = ed.lang;
    let shown = ui.rect_contains_pointer(row.expand2(vec2(0.0, 2.0)));
    let tint = if shown {
        color::TEXT_MUTED
    } else {
        Color32::TRANSPARENT
    };
    let size = vec2(NESTED_GUTTER, ROW);
    let dots = Rect::from_min_size(
        pos2(row.min.x + gutter - NESTED_GUTTER - 2.0, row.min.y),
        size,
    );
    let mut act = None;
    if gutter > NESTED_GUTTER {
        let plus = Rect::from_min_size(row.min, size);
        let add = ui
            .put(
                plus,
                egui::Button::new(RichText::new("+").color(tint).size(16.0)).frame(false),
            )
            .on_hover_text(tr(lang, T::BlockAddBelow));
        if add.clicked() {
            act = Some(Act::AddBelow);
        }
    }
    let menu = ui
        .put(
            dots,
            egui::Button::new(RichText::new("⋮⋮").color(tint).size(13.0)).frame(false),
        )
        .on_hover_text(tr(lang, T::BlockMenu));
    egui::Popup::menu(&menu)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(190.0);
            ui.menu_button(tr(lang, T::BlockTurnInto), |ui| {
                ui.set_min_width(200.0);
                for k in KINDS {
                    if ui
                        .button(format!("{}  {}", k.icon(), k.name(lang)))
                        .clicked()
                    {
                        let then = k == Kind::Rule;
                        act = Some(Act::Replace {
                            block: k.make(carried(&node.block)),
                            then,
                        });
                        ui.close();
                    }
                }
            });
            if let Block::Table(rows) = &node.block {
                ui.separator();
                let cols = rows.first().map_or(0, Vec::len);
                let mut table = rows.clone();
                let mut edit = |change: &mut dyn FnMut(&mut Vec<Vec<Cell>>)| {
                    change(&mut table);
                    Some(Act::Replace {
                        block: Block::Table(table.clone()),
                        then: false,
                    })
                };
                if ui.button(tr(lang, T::TableAddRow)).clicked() {
                    act = edit(&mut |t| t.push((0..cols).map(|_| Cell::new(false)).collect()));
                }
                if ui.button(tr(lang, T::TableAddColumn)).clicked() {
                    act = edit(&mut |t| {
                        for (r, row) in t.iter_mut().enumerate() {
                            let header = r == 0 && row.first().is_some_and(|c| c.header);
                            row.push(Cell::new(header));
                        }
                    });
                }
                if rows.len() > 1 && ui.button(tr(lang, T::TableRemoveRow)).clicked() {
                    act = edit(&mut |t| {
                        t.pop();
                    });
                }
                if cols > 1 && ui.button(tr(lang, T::TableRemoveColumn)).clicked() {
                    act = edit(&mut |t| {
                        for row in t.iter_mut() {
                            row.pop();
                        }
                    });
                }
                let header = rows
                    .first()
                    .is_some_and(|r| r.first().is_some_and(|c| c.header));
                let mut on = header;
                if ui.checkbox(&mut on, tr(lang, T::TableHeader)).changed() {
                    act = edit(&mut |t| {
                        if let Some(row) = t.first_mut() {
                            for c in row {
                                c.header = on;
                            }
                        }
                    });
                }
            }
            ui.separator();
            if ui
                .button(format!("📜  {}", tr(lang, T::HandoutShow)))
                .clicked()
            {
                ed.env.handout = Some(vec![node.clone()]);
                ui.close();
            }
            if ui.button(tr(lang, T::BlockMoveUp)).clicked() {
                act = Some(Act::MoveUp);
            }
            if ui.button(tr(lang, T::BlockMoveDown)).clicked() {
                act = Some(Act::MoveDown);
            }
            if ui
                .button(RichText::new(tr(lang, T::BlockDelete)).color(color::DANGER))
                .clicked()
            {
                act = Some(Act::Remove);
            }
            if act.is_some() {
                ui.close();
            }
        });
    act
}

/// A block's content.
fn body(ui: &mut Ui, ed: &mut Editor, node: &mut Node) -> Option<Act> {
    let key = node.key;
    let lang = ed.lang;
    match &mut node.block {
        Block::Paragraph(text) => paragraph(ui, ed, key, text),
        Block::Heading { level, text } => {
            let size = match level {
                1 => 28.0,
                2 => 22.0,
                _ => 18.0,
            };
            if *level == 1 {
                ui.add_space(6.0);
            }
            let hint = match level {
                1 => T::BlockH1,
                2 => T::BlockH2,
                _ => T::BlockH3,
            };
            let font = FontId::new(size, FontFamily::Name(family::SEMIBOLD.into()));
            let line = text_line(ui, ed, key, text, font, tr(lang, hint), false);
            line_act(line.event, text)
        }
        Block::List { kind, items } => list_block(ui, ed, *kind, items),
        Block::Quote(blocks) => {
            let shown = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    ..Margin::ZERO
                })
                .show(ui, |ui| list(ui, ed, blocks, 0));
            let r = shown.response.rect;
            ui.painter().line_segment(
                [
                    pos2(r.left() + 1.5, r.top()),
                    pos2(r.left() + 1.5, r.bottom()),
                ],
                Stroke::new(3.0, color::BORDER_STRONG),
            );
            shown.inner
        }
        Block::Callout { emoji, blocks } => {
            let mut act = None;
            Frame::NONE
                .fill(color::CARD)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let icon = ui.add(
                            egui::Button::new(RichText::new(emoji.as_str()).size(18.0))
                                .frame(false),
                        );
                        if let Some(e) = emoji_menu(lang, &icon, false) {
                            *emoji = e.unwrap_or_else(|| DEFAULT_EMOJI.to_owned());
                            ed.changed = true;
                        }
                        ui.vertical(|ui| act = list(ui, ed, blocks, 0));
                    });
                });
            act
        }
        Block::Rule => {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            ui.painter().line_segment(
                [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
                Stroke::new(1.0, color::BORDER_STRONG),
            );
            None
        }
        Block::Code { language, text } => code(ui, ed, key, language, text),
        Block::Table(rows) => table(ui, ed, rows),
        Block::Image { asset_id, alt } => {
            Frame::NONE
                .fill(color::CARD)
                .stroke(Stroke::new(1.0, color::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let name = if alt.is_empty() {
                        asset_id.as_str()
                    } else {
                        alt
                    };
                    ui.label(RichText::new(format!("🖼  {}", name)).color(color::TEXT_MUTED));
                });
            None
        }
        Block::Details {
            open,
            summary,
            blocks,
        } => {
            let mut act = None;
            ui.horizontal_top(|ui| {
                let arrow = if *open { "▾" } else { "▸" };
                let toggle = ui.add(
                    egui::Button::new(RichText::new(arrow).color(color::TEXT_MUTED).size(15.0))
                        .frame(false),
                );
                if toggle.clicked() {
                    *open = !*open;
                    ed.changed = true;
                }
                let font = FontId::new(BODY, FontFamily::Name(family::MEDIUM.into()));
                let line = text_line(ui, ed, key, summary, font, tr(lang, T::DetailsHint), false);
                act = match &line.event {
                    Some(Event::Enter(_)) if *open => {
                        ed.go(first_key_of(blocks), 0);
                        None
                    }
                    Some(Event::Enter(_)) => Some(Act::AddBelow),
                    Some(Event::Down) if *open => {
                        ed.go(first_key_of(blocks), 0);
                        None
                    }
                    _ => line_act(line.event, summary),
                };
            });
            if *open {
                Frame::NONE
                    .inner_margin(Margin {
                        left: 22,
                        ..Margin::ZERO
                    })
                    .show(ui, |ui| match list(ui, ed, blocks, 0) {
                        Some(Act::Prev) => ed.go(key, usize::MAX),
                        Some(Act::Next) => act = Some(Act::Next),
                        _ => {}
                    });
            }
            act
        }
    }
}

fn first_key_of(blocks: &[Node]) -> u64 {
    blocks.first().map_or(0, first_key)
}

/// A paragraph with its "/" menu and shortcuts.
fn paragraph(ui: &mut Ui, ed: &mut Editor, key: u64, text: &mut String) -> Option<Act> {
    let lang = ed.lang;
    let font = FontId::new(BODY, FontFamily::Proportional);
    let line = text_line(ui, ed, key, text, font, tr(lang, T::WikiTypeHint), false);
    if line.changed {
        if let Some((kind, rest)) = shortcut(text) {
            ed.slash = None;
            return Some(Act::Replace {
                block: kind.make(rest),
                then: kind == Kind::Rule,
            });
        }
        if text == "/" {
            ed.slash = Some(Slash {
                key,
                selected: 0,
                rect: None,
            });
        }
    }
    let open = ed.slash.is_some_and(|s| s.key == key);
    if open && !text.starts_with('/') {
        ed.slash = None;
    }
    if !ed.slash.is_some_and(|s| s.key == key) {
        return line_act(line.event, text);
    }
    let kinds = Kind::matching(&text[1..], lang);
    let mut slash = ed.slash.unwrap_or(Slash {
        key,
        selected: 0,
        rect: None,
    });
    slash.selected = slash.selected.min(kinds.len().saturating_sub(1));
    let mut chosen = None;
    match line.event {
        Some(Event::Enter(_)) => chosen = kinds.get(slash.selected).copied(),
        Some(Event::Up) | Some(Event::UpInside) => {
            slash.selected = slash.selected.saturating_sub(1);
        }
        Some(Event::Down) | Some(Event::DownInside) => {
            slash.selected = (slash.selected + 1).min(kinds.len().saturating_sub(1));
        }
        Some(Event::Escape) => {
            ed.slash = None;
            return None;
        }
        _ => {}
    }
    // A click into the menu takes the focus from the text first; a click
    // anywhere else closes the menu.
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let in_menu = slash.rect.zip(pointer).is_some_and(|(r, p)| r.contains(p));
    let clicked = ui.input(|i| i.pointer.any_pressed());
    if !line.focused && !in_menu && (line.lost_focus || clicked) {
        ed.slash = None;
        return None;
    }
    let shown = egui::Popup::from_response(&line.response)
        .id(Id::unique(("wiki-slash-menu", key)))
        .open(true)
        .align(RectAlign::BOTTOM_START)
        .close_behavior(PopupCloseBehavior::IgnoreClicks)
        .width(240.0)
        .show(|ui| {
            if kinds.is_empty() {
                ui.label(RichText::new(tr(lang, T::BlockNoMatch)).color(color::TEXT_MUTED));
            }
            for (i, k) in kinds.iter().enumerate() {
                let label = format!("{}   {}", k.icon(), k.name(lang));
                let b = ui.add(
                    egui::Button::selectable(i == slash.selected, label)
                        .min_size(vec2(ui.available_width(), 26.0)),
                );
                if b.clicked() {
                    chosen = Some(*k);
                }
            }
        });
    slash.rect = shown.map(|s| s.response.rect);
    ed.slash = Some(slash);
    let kind = chosen?;
    ed.slash = None;
    Some(Act::Replace {
        block: kind.make(String::new()),
        then: kind == Kind::Rule,
    })
}

/// A key the text line saw that is the editor's, not the text's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// Enter at a byte of the text.
    Enter(usize),
    /// Backspace with the caret at the start.
    BackAtStart,
    /// Up or Down with the caret at the start or the end, leaving the block.
    Up,
    Down,
    /// Up or Down that moved inside the text.
    UpInside,
    DownInside,
    Escape,
}

struct Line {
    response: Response,
    changed: bool,
    focused: bool,
    lost_focus: bool,
    event: Option<Event>,
}

/// The `@` menu under a line: what it finds for the text after `@`, picked
/// with the arrows and Enter or a click.
fn mention_menu(
    ui: &Ui,
    ed: &mut Editor,
    key: u64,
    text: &mut String,
    caret: Option<usize>,
    response: &Response,
    keys: Option<(bool, bool, bool, bool)>,
) {
    let Some(mut m) = ed.mention.filter(|m| m.key == key) else {
        return;
    };
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let in_menu = m.rect.zip(pointer).is_some_and(|(r, p)| r.contains(p));
    let clicked = ui.input(|i| i.pointer.any_pressed());
    // The query: from after `@` to the caret, on one line.
    let query = caret
        .filter(|c| *c > m.start && text.get(m.start..m.start + 1) == Some("@"))
        .and_then(|c| text.get(m.start + 1..c))
        .filter(|q| !q.contains('\n') && q.chars().count() <= MAX_MENTION_QUERY)
        .map(str::to_owned);
    let (up, down, enter, escape) = keys.unwrap_or_default();
    let lost = !response.has_focus() && !in_menu && (response.lost_focus() || clicked);
    let Some(query) = query.filter(|_| !escape && !lost) else {
        ed.mention = None;
        return;
    };
    ed.env.search = Some(query.clone());
    let hits = ed.env.hits.clone();
    let fresh = ed.env.hits_for.as_deref() == Some(query.trim());
    m.selected = m.selected.min(hits.len().saturating_sub(1));
    if up {
        m.selected = m.selected.saturating_sub(1);
    }
    if down {
        m.selected = (m.selected + 1).min(hits.len().saturating_sub(1));
    }
    let mut chosen = enter.then(|| hits.get(m.selected).cloned()).flatten();
    let lang = ed.lang;
    let shown = egui::Popup::from_response(response)
        .id(Id::unique(("wiki-mention-menu", key)))
        .open(true)
        .align(RectAlign::BOTTOM_START)
        .close_behavior(PopupCloseBehavior::IgnoreClicks)
        .width(300.0)
        .show(|ui| {
            if hits.is_empty() {
                let note = if fresh {
                    tr(lang, T::WikiMentionNothing)
                } else {
                    tr(lang, T::WikiLoading)
                };
                ui.label(RichText::new(note).color(color::TEXT_MUTED));
            }
            for (i, h) in hits.iter().enumerate() {
                let (icon, kind) = match h.kind.as_str() {
                    "scene" => ("🗺", T::WikiMentionScene),
                    "token" => ("⬤", T::WikiMentionToken),
                    _ => ("📄", T::WikiMentionPage),
                };
                let detail = if h.detail.is_empty() {
                    tr(lang, kind).to_owned()
                } else {
                    h.detail.clone()
                };
                let mut job = LayoutJob::default();
                job.append(
                    &format!("{icon}  {}", h.label),
                    0.0,
                    TextFormat {
                        font_id: FontId::new(14.0, FontFamily::Proportional),
                        color: color::TEXT,
                        ..Default::default()
                    },
                );
                job.append(
                    &format!("   {detail}"),
                    0.0,
                    TextFormat {
                        font_id: FontId::new(12.0, FontFamily::Proportional),
                        color: color::TEXT_MUTED,
                        ..Default::default()
                    },
                );
                let b = ui.add(
                    egui::Button::selectable(i == m.selected, job)
                        .min_size(vec2(ui.available_width(), 26.0)),
                );
                if b.clicked() {
                    chosen = Some(h.clone());
                }
            }
        });
    m.rect = shown.map(|s| s.response.rect);
    ed.mention = Some(m);
    let (Some(hit), Some(end)) = (chosen, caret) else {
        return;
    };
    // `@query` becomes the mention and a space to write on.
    let markup = format!("{} ", inline::mention(&hit.label, &hit.kind, &hit.id));
    text.replace_range(m.start..end, &markup);
    let at = text[..m.start + markup.len()].chars().count();
    ed.go(key, at);
    ed.changed = true;
    ed.mention = None;
}

/// A click on a mention follows it; on a roll, rolls it for the GM. A
/// right click on a roll offers to roll it openly or blind. A line being
/// edited takes clicks as caret moves.
fn clicks(
    ed: &mut Editor,
    text: &str,
    galley: &Galley,
    galley_pos: egui::Pos2,
    response: &Response,
    editing: bool,
) {
    let pressed = if response.clicked() && !editing {
        Some(false)
    } else if response.secondary_clicked() {
        Some(true)
    } else {
        None
    };
    if let Some(secondary) = pressed
        && let Some(pos) = response.interact_pointer_pos()
    {
        let chars = galley.cursor_from_pos(pos - galley_pos).index.0;
        let byte = byte_at(text, chars);
        let piece = inline::parse(text)
            .into_iter()
            .find(|p| p.range().contains(&byte));
        let menu_id = response.id.with("roll-menu");
        match piece {
            Some(Piece::Mention { kind, id, .. }) if !secondary => {
                ed.env.follow = Some((kind, id));
            }
            Some(Piece::Roll { formula, .. }) => {
                if secondary {
                    response.ctx.data_mut(|d| d.insert_temp(menu_id, formula));
                } else {
                    ed.env.roll = Some((formula, "gm".into()));
                }
            }
            _ if secondary => response.ctx.data_mut(|d| d.remove::<String>(menu_id)),
            _ => {}
        }
    }
    // Hovering a mention or a roll says what a click does.
    if let Some(pos) = response.hover_pos().filter(|_| !editing) {
        let chars = galley.cursor_from_pos(pos - galley_pos).index.0;
        let byte = byte_at(text, chars);
        let hint = match inline::parse(text)
            .into_iter()
            .find(|p| p.range().contains(&byte))
        {
            Some(Piece::Mention { kind, id, .. }) => {
                response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                ed.gone
                    .contains(&format!("{kind}:{id}"))
                    .then(|| tr(ed.lang, T::WikiMentionDeleted))
            }
            Some(Piece::Roll { .. }) => {
                response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                Some(tr(ed.lang, T::WikiRollHint))
            }
            _ => None,
        };
        if let Some(hint) = hint {
            response.clone().on_hover_text_at_pointer(hint);
        }
    }
    let menu_id = response.id.with("roll-menu");
    let formula: Option<String> = response.ctx.data(|d| d.get_temp(menu_id));
    let lang = ed.lang;
    let mut picked = None;
    response.context_menu(|ui| {
        let Some(f) = &formula else {
            ui.close();
            return;
        };
        ui.label(RichText::new(format!("🎲 {f}")).color(color::TEXT_MUTED));
        if ui.button(tr(lang, T::WikiRollOpen)).clicked() {
            picked = Some((f.clone(), "public".to_owned()));
            ui.close();
        }
        if ui.button(tr(lang, T::WikiRollBlind)).clicked() {
            picked = Some((f.clone(), "blind".to_owned()));
            ui.close();
        }
    });
    if picked.is_some() {
        ed.env.roll = picked;
    }
}

/// What a text block's keys mean for its list.
fn line_act(event: Option<Event>, text: &mut String) -> Option<Act> {
    match event? {
        Event::Enter(at) => {
            if at == 0 && !text.is_empty() {
                return Some(Act::Above);
            }
            let (keep, rest) = inline::split(text, at);
            *text = keep;
            Some(Act::Split(rest))
        }
        Event::BackAtStart => Some(Act::Merge),
        Event::Up => Some(Act::Prev),
        Event::Down => Some(Act::Next),
        _ => None,
    }
}

/// Moves the caret into a text widget when it is asked for.
fn take_focus(ui: &Ui, ed: &mut Editor, key: u64, id: Id, text: &str) {
    let Some(f) = ed.focus.filter(|f| f.key == key) else {
        return;
    };
    ed.focus = None;
    ui.memory_mut(|m| m.request_focus(id));
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let at = f.at.min(text.chars().count());
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ui.ctx(), id);
}

/// A line of markup: drawn styled, with the markup shown faint while the
/// caret is in it.
fn text_line(
    ui: &mut Ui,
    ed: &mut Editor,
    key: u64,
    text: &mut String,
    font: FontId,
    hint: &str,
    muted: bool,
) -> Line {
    let id = Id::unique(("wiki-text", key));
    take_focus(ui, ed, key, id, text);
    let focused = ui.memory(|m| m.has_focus(id));
    // The open `@` menu takes the arrows, Enter and Escape from the text.
    let menu_keys = (focused && ed.mention.is_some_and(|m| m.key == key)).then(|| {
        ui.input_mut(|i| {
            let none = Modifiers::NONE;
            (
                i.consume_key(none, Key::ArrowUp),
                i.consume_key(none, Key::ArrowDown),
                i.consume_key(none, Key::Enter) | i.consume_key(none, Key::Tab),
                i.consume_key(none, Key::Escape),
            )
        })
    });
    let before = TextEditState::load(ui.ctx(), id)
        .and_then(|s| s.cursor.char_range())
        .filter(|_| focused);
    let caret = before.map(|r| (r.primary.index.0, r.primary == r.secondary));
    let len = text.chars().count();
    let (enter, back, up, down, escape) = if focused {
        ui.input(|i| {
            (
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift)
                }),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Escape),
            )
        })
    } else {
        (false, false, false, false, false)
    };
    // egui counts a Backspace with nothing to delete as a change.
    let old = back.then(|| text.clone());
    let base = font.clone();
    let gone = ed.gone.clone();
    let mut layouter = move |ui: &Ui, buf: &dyn TextBuffer, wrap: f32| -> Arc<Galley> {
        let mut job = styled(buf.as_str(), &base, focused, muted, &gone);
        job.wrap.max_width = wrap;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let out = TextEdit::multiline(text)
        .id(id)
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(f32::INFINITY)
        .desired_rows(1)
        .font(font)
        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
        .hint_text(if focused { hint } else { "" })
        .layouter(&mut layouter)
        .show(ui);
    let response = out.response.response;
    let changed = response.changed() && old.as_ref().is_none_or(|o| o != text);
    if changed {
        ed.changed = true;
    }
    let caret_byte = out
        .cursor_range
        .map(|r| byte_at(text, r.primary.index.0.min(text.chars().count())));
    // `@` typed at a word's start opens the menu.
    if changed
        && let Some(at) = caret_byte
        && at > 0
        && text[..at].ends_with('@')
        && text[..at - 1]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace)
    {
        ed.mention = Some(Mention {
            key,
            start: at - 1,
            selected: 0,
            rect: None,
        });
    }
    if ed.mention.is_some_and(|m| m.key == key) {
        mention_menu(ui, ed, key, text, caret_byte, &response, menu_keys);
    } else {
        clicks(ed, text, &out.galley, out.galley_pos, &response, focused);
    }
    let event = if enter {
        let at = out
            .cursor_range
            .map_or(len, |r| r.primary.index.0)
            .min(text.chars().count());
        Some(Event::Enter(byte_at(text, at)))
    } else if back && !changed && caret == Some((0, true)) {
        Some(Event::BackAtStart)
    } else if up {
        Some(if caret.is_some_and(|(at, _)| at == 0) {
            Event::Up
        } else {
            Event::UpInside
        })
    } else if down {
        Some(if caret.is_some_and(|(at, _)| at == len) {
            Event::Down
        } else {
            Event::DownInside
        })
    } else if escape {
        Some(Event::Escape)
    } else {
        None
    };
    Line {
        lost_focus: response.lost_focus(),
        focused: response.has_focus(),
        response,
        changed,
        event,
    }
}

fn byte_at(s: &str, chars: usize) -> usize {
    s.char_indices().nth(chars).map_or(s.len(), |(b, _)| b)
}

/// The layout of markup: marks drawn, delimiters faint while editing and
/// hidden otherwise.
pub fn styled(
    text: &str,
    base: &FontId,
    editing: bool,
    muted: bool,
    gone: &std::collections::HashSet<String>,
) -> LayoutJob {
    let ink = if muted {
        color::TEXT_MUTED
    } else {
        color::TEXT
    };
    let normal = TextFormat {
        font_id: base.clone(),
        color: ink,
        strikethrough: if muted {
            Stroke::new(1.0, color::TEXT_MUTED)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    };
    let faint = if editing {
        TextFormat {
            font_id: base.clone(),
            color: color::TEXT_MUTED.gamma_multiply(0.55),
            ..Default::default()
        }
    } else {
        TextFormat {
            font_id: FontId::new(0.05, base.family.clone()),
            color: Color32::TRANSPARENT,
            ..Default::default()
        }
    };
    let chip = TextFormat {
        background: color::HOVER,
        ..normal.clone()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for piece in inline::parse(text) {
        let r = piece.range();
        if r.start < at {
            continue;
        }
        if r.start > at {
            job.append(&text[at..r.start], 0.0, normal.clone());
        }
        match &piece {
            Piece::Text { marks, range, .. } => {
                let mut f = normal.clone();
                if marks.bold
                    && !matches!(&base.family, FontFamily::Name(n) if &**n == family::SEMIBOLD)
                {
                    f.font_id.family = FontFamily::Name(family::SEMIBOLD.into());
                }
                f.italics = marks.italic;
                if marks.underline || marks.link.is_some() {
                    f.underline = Stroke::new(1.0, ink);
                }
                if marks.strike {
                    f.strikethrough = Stroke::new(1.0, ink);
                }
                if marks.code {
                    f.font_id = FontId::new(base.size * 0.88, FontFamily::Monospace);
                    f.background = color::HOVER;
                }
                job.append(&text[range.clone()], 0.0, f);
            }
            Piece::Marker { range } => job.append(&text[range.clone()], 0.0, faint.clone()),
            Piece::Break { range } => job.append(&text[range.clone()], 0.0, normal.clone()),
            Piece::Mention {
                range,
                shown,
                kind,
                id,
                ..
            } => {
                // "@" and the label as a chip; "[" and "](kind:id)" faint.
                let f = if gone.contains(&format!("{kind}:{id}")) {
                    TextFormat {
                        color: color::TEXT_MUTED,
                        strikethrough: Stroke::new(1.0, color::TEXT_MUTED),
                        ..chip.clone()
                    }
                } else {
                    TextFormat {
                        color: color::TEXT,
                        ..chip.clone()
                    }
                };
                job.append(&text[shown.start..shown.start + 1], 0.0, f.clone());
                job.append(&text[shown.start + 1..shown.start + 2], 0.0, faint.clone());
                job.append(&text[shown.start + 2..shown.end], 0.0, f);
                job.append(&text[shown.end..range.end], 0.0, faint.clone());
            }
            Piece::Roll { range, .. } => {
                let inner = range.start + 2..range.end - 2;
                job.append(&text[range.start..inner.start], 0.0, faint.clone());
                let roll = TextFormat {
                    font_id: FontId::new(base.size * 0.92, FontFamily::Monospace),
                    ..chip.clone()
                };
                job.append(&text[inner.clone()], 0.0, roll);
                job.append(&text[inner.end..range.end], 0.0, faint.clone());
            }
        }
        at = r.end;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, normal);
    }
    job
}

/// A list: markers, items' text and their nested blocks.
fn list_block(ui: &mut Ui, ed: &mut Editor, kind: ListKind, items: &mut Vec<Item>) -> Option<Act> {
    let lang = ed.lang;
    let mut act: Option<(usize, Act)> = None;
    let mut out = None;
    for (j, item) in items.iter_mut().enumerate() {
        ui.horizontal_top(|ui| {
            let marker = vec2(22.0, ROW - 2.0);
            match kind {
                ListKind::Bullet => {
                    ui.add_sized(marker, egui::Label::new(RichText::new("•").size(18.0)));
                }
                ListKind::Ordered(start) => {
                    let n = start as usize + j;
                    ui.add_sized(
                        marker,
                        egui::Label::new(RichText::new(format!("{n}.")).color(color::TEXT_MUTED)),
                    );
                }
                ListKind::Task => {
                    let r = ui.add_sized(marker, egui::Checkbox::without_text(&mut item.checked));
                    if r.changed() {
                        ed.changed = true;
                    }
                }
            }
            ui.vertical(|ui| {
                let muted = kind == ListKind::Task && item.checked;
                let first = item.blocks.first_mut();
                if let Some(Node {
                    key,
                    block: Block::Paragraph(text),
                }) = first
                {
                    let key = *key;
                    let font = FontId::new(BODY, FontFamily::Proportional);
                    let line =
                        text_line(ui, ed, key, text, font, tr(lang, T::BlockListHint), muted);
                    let a = match line.event {
                        Some(Event::Enter(_)) if text.is_empty() => Some(Act::Lift(j)),
                        Some(Event::Enter(at)) => {
                            let (keep, rest) = inline::split(text, at);
                            *text = keep;
                            Some(Act::Split(rest))
                        }
                        Some(Event::BackAtStart) => Some(Act::Merge),
                        Some(Event::Up) => Some(Act::Prev),
                        Some(Event::Down) if item.blocks.len() > 1 => {
                            ed.go(first_key(&item.blocks[1]), 0);
                            None
                        }
                        Some(Event::Down) => Some(Act::Next),
                        _ => None,
                    };
                    if let Some(a) = a {
                        act = Some((j, a));
                    }
                    if item.blocks.len() > 1 {
                        match list(ui, ed, &mut item.blocks, 1) {
                            Some(Act::Next) => act = Some((j, Act::Next)),
                            Some(Act::Prev) | Some(Act::Merge) => ed.go(key, usize::MAX),
                            _ => {}
                        }
                    }
                } else if let Some(a) = list(ui, ed, &mut item.blocks, 0) {
                    act = Some((j, a));
                }
            });
        });
    }
    let (j, a) = act?;
    ed.changed = true;
    match a {
        Act::Split(rest) => {
            let item = Item::new(rest);
            ed.go(item.blocks[0].key, 0);
            items.insert(j + 1, item);
        }
        Act::Lift(_) => out = Some(Act::Lift(j)),
        Act::Merge if j == 0 => out = Some(Act::Lift(0)),
        Act::Merge => {
            let item = items.remove(j);
            let mut blocks = item.blocks.into_iter();
            let text = match blocks.next().map(|n| n.block) {
                Some(Block::Paragraph(t)) => t,
                _ => String::new(),
            };
            let prev = &mut items[j - 1];
            if let Some(Node {
                key,
                block: Block::Paragraph(prev_text),
            }) = prev.blocks.first_mut()
            {
                let (joined, at) = inline::join(prev_text, &text);
                *prev_text = joined;
                ed.go(*key, at);
            }
            prev.blocks.extend(blocks);
        }
        Act::Prev if j == 0 => out = Some(Act::Prev),
        Act::Prev => ed.go(items[j - 1].blocks.last().map_or(0, last_key), usize::MAX),
        Act::Next if j + 1 >= items.len() => out = Some(Act::Next),
        Act::Next => ed.go(items[j + 1].blocks.first().map_or(0, first_key), 0),
        _ => {}
    }
    out
}

/// A code block: its language and text in a mono font.
fn code(
    ui: &mut Ui,
    ed: &mut Editor,
    key: u64,
    language: &mut String,
    text: &mut String,
) -> Option<Act> {
    let lang = ed.lang;
    let id = Id::unique(("wiki-text", key));
    take_focus(ui, ed, key, id, text);
    Frame::NONE
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let l = ui.add(
                TextEdit::singleline(language)
                    .frame(Frame::NONE)
                    .hint_text(tr(lang, T::CodeLanguage))
                    .font(FontId::new(12.0, FontFamily::Monospace))
                    .text_color(color::TEXT_MUTED)
                    .char_limit(32)
                    .desired_width(160.0),
            );
            let t = ui.add(
                TextEdit::multiline(text)
                    .id(id)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .code_editor()
                    .lock_focus(true)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY),
            );
            if l.changed() || t.changed() {
                ed.changed = true;
            }
        });
    None
}

/// A table: rows of cells with blocks in them.
fn table(ui: &mut Ui, ed: &mut Editor, rows: &mut [Vec<Cell>]) -> Option<Act> {
    let cols = rows.first().map_or(1, Vec::len).max(1);
    let width = ui.available_width();
    let col = (width / cols as f32).floor();
    let top = ui.cursor().min;
    let mut act = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut lines = vec![top.y];
    for row in rows.iter_mut() {
        let y = ui.cursor().min.y;
        let mut bottom = y;
        let header = row.first().is_some_and(|c| c.header);
        for (c, cell) in row.iter_mut().enumerate() {
            let rect =
                Rect::from_min_size(pos2(top.x + c as f32 * col, y), vec2(col, f32::INFINITY));
            let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                let frame = Frame::NONE.inner_margin(Margin::same(8));
                let frame = if header {
                    frame.fill(color::CARD)
                } else {
                    frame
                };
                frame
                    .show(ui, |ui| {
                        ui.set_width(col - 16.0);
                        list(ui, ed, &mut cell.blocks, 0)
                    })
                    .inner
            });
            if let Some(Act::Next | Act::Prev) = act {
            } else if let Some(a) = shown.inner {
                act = Some(a);
            }
            bottom = bottom.max(shown.response.rect.bottom());
        }
        ui.allocate_rect(
            Rect::from_min_max(pos2(top.x, y), pos2(top.x + col * cols as f32, bottom)),
            Sense::hover(),
        );
        lines.push(bottom);
    }
    let p = ui.painter();
    let stroke = Stroke::new(1.0, color::BORDER_STRONG);
    let right = top.x + col * cols as f32;
    let bottom = *lines.last().unwrap_or(&top.y);
    for y in &lines {
        p.line_segment([pos2(top.x, *y), pos2(right, *y)], stroke);
    }
    for c in 0..=cols {
        let x = top.x + c as f32 * col;
        p.line_segment([pos2(x, top.y), pos2(x, bottom)], stroke);
    }
    ui.add_space(4.0);
    // Moving between cells is the mouse's; the caret leaves the table only
    // from its edges.
    match act {
        Some(Act::Prev) => Some(Act::Prev),
        Some(Act::Next) => Some(Act::Next),
        _ => None,
    }
}

/// Emojis for page icons and callouts.
pub const EMOJIS: [&str; 32] = [
    "📜", "🗺", "🏰", "🏠", "🌲", "🌊", "🔥", "⭐", "🌙", "☀", "💀", "👑", "🐉", "🐺", "🦉", "🐍",
    "🧙", "🧝", "🗡", "🛡", "🏹", "💎", "💰", "🗝", "📖", "🕯", "🍺", "⚓", "🎲", "❓", "❗", "💡",
];

/// A grid of emojis under `button`: `Some(Some(e))` when one is chosen,
/// `Some(None)` for "remove" when `removable`.
pub fn emoji_menu(lang: Lang, button: &Response, removable: bool) -> Option<Option<String>> {
    let mut chosen = None;
    egui::Popup::menu(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(8.0 * 34.0)
        .show(|ui| {
            egui::Grid::new(button.id.with("emojis"))
                .spacing(vec2(2.0, 2.0))
                .show(ui, |ui| {
                    for (i, e) in EMOJIS.iter().enumerate() {
                        let b = ui.add(
                            egui::Button::new(RichText::new(*e).size(18.0))
                                .frame(false)
                                .min_size(vec2(32.0, 32.0)),
                        );
                        if b.clicked() {
                            chosen = Some(Some((*e).to_owned()));
                            ui.close();
                        }
                        if i % 8 == 7 {
                            ui.end_row();
                        }
                    }
                });
            if removable {
                ui.separator();
                if ui.button(tr(lang, T::WikiRemoveIcon)).clicked() {
                    chosen = Some(None);
                    ui.close();
                }
            }
        });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(t: &str) -> Node {
        Node::new(Block::Paragraph(t.into()))
    }

    fn texts(nodes: &[Node]) -> Vec<String> {
        nodes
            .iter()
            .map(|n| text_of(&n.block).unwrap_or_else(|| format!("{:?}", n.block)))
            .collect()
    }

    fn ed() -> Editor {
        Editor {
            lang: Lang::Ru,
            focus: None,
            next: None,
            changed: false,
            slash: None,
            mention: None,
            env: Env::default(),
            gone: Default::default(),
            depth: 1,
        }
    }

    #[test]
    fn markdown_starts_make_blocks() {
        assert_eq!(shortcut("# Таверна"), Some((Kind::H1, "Таверна".into())));
        assert_eq!(shortcut("### x"), Some((Kind::H3, "x".into())));
        assert_eq!(shortcut("- a"), Some((Kind::Bullet, "a".into())));
        assert_eq!(shortcut("1. a"), Some((Kind::Numbered, "a".into())));
        assert_eq!(shortcut("[] a"), Some((Kind::Task, "a".into())));
        assert_eq!(shortcut("> a"), Some((Kind::Quote, "a".into())));
        assert_eq!(shortcut("---"), Some((Kind::Rule, String::new())));
        assert_eq!(shortcut("```"), Some((Kind::Code, String::new())));
        assert_eq!(shortcut("*italic*"), None);
        assert_eq!(shortcut("#hashtag"), None);
    }

    #[test]
    fn the_slash_menu_finds_blocks_by_name_and_alias() {
        assert_eq!(Kind::matching("", Lang::Ru).len(), KINDS.len());
        assert_eq!(Kind::matching("h2", Lang::Ru), [Kind::H2]);
        assert!(Kind::matching("табл", Lang::Ru).contains(&Kind::Table));
        assert!(Kind::matching("todo", Lang::En).contains(&Kind::Task));
        assert!(Kind::matching("zzz", Lang::Ru).is_empty());
    }

    #[test]
    fn enter_splits_and_backspace_joins() {
        let mut ed = ed();
        let mut nodes = vec![para("**жир**ный"), para("второй")];
        let mut text = "**жир**ный".to_owned();

        let Some(Act::Split(rest)) = line_act(Some(Event::Enter(6)), &mut text) else {
            panic!()
        };
        assert_eq!((text.as_str(), rest.as_str()), ("**жи**", "**р**ный"));
        nodes[0].block = Block::Paragraph(text);
        apply(&mut ed, &mut nodes, 0, 0, Act::Split(rest));
        assert_eq!(texts(&nodes), ["**жи**", "**р**ный", "второй"]);
        assert_eq!(ed.next.unwrap().key, nodes[1].key);
        apply(&mut ed, &mut nodes, 0, 1, Act::Merge);
        assert_eq!(texts(&nodes), ["**жир**ный", "второй"]);
        assert_eq!(
            ed.next.unwrap(),
            Focus {
                key: nodes[0].key,
                at: 4
            }
        );
        // At the top there is nothing to join to: the list's parent decides.
        assert_eq!(
            apply(&mut ed, &mut nodes, 0, 0, Act::Merge),
            Some(Act::Merge)
        );
    }

    #[test]
    fn a_heading_turns_into_text_before_joining() {
        let mut ed = ed();
        let mut nodes = vec![
            para("a"),
            Node::new(Block::Heading {
                level: 2,
                text: "b".into(),
            }),
        ];
        apply(&mut ed, &mut nodes, 0, 1, Act::Merge);
        assert_eq!(nodes[1].block, Block::Paragraph("b".into()));
        apply(&mut ed, &mut nodes, 0, 1, Act::Merge);
        assert_eq!(texts(&nodes), ["ab"]);
    }

    #[test]
    fn backspace_under_a_rule_removes_the_rule() {
        let mut ed = ed();
        let mut nodes = vec![para("a"), Node::new(Block::Rule), para("b")];
        apply(&mut ed, &mut nodes, 0, 2, Act::Merge);
        assert_eq!(texts(&nodes), ["a", "b"]);
    }

    #[test]
    fn an_item_lifted_out_splits_the_list() {
        let mut ed = ed();
        let items = vec![
            Item::new("a".into()),
            Item::new(String::new()),
            Item::new("c".into()),
        ];
        let mut nodes = vec![Node::new(Block::List {
            kind: ListKind::Ordered(1),
            items,
        })];
        apply(&mut ed, &mut nodes, 0, 0, Act::Lift(1));
        assert_eq!(nodes.len(), 3);
        assert!(matches!(&nodes[0].block, Block::List { items, .. } if items.len() == 1));
        assert_eq!(nodes[1].block, Block::Paragraph(String::new()));
        assert!(
            matches!(&nodes[2].block, Block::List { kind: ListKind::Ordered(3), items } if items.len() == 1)
        );
        assert_eq!(ed.next.unwrap().key, nodes[1].key);
    }

    #[test]
    fn removing_the_last_block_leaves_an_empty_one() {
        let mut ed = ed();
        let mut nodes = vec![para("a")];
        apply(&mut ed, &mut nodes, 0, 0, Act::Remove);
        assert_eq!(texts(&nodes), [""]);
    }

    #[test]
    fn text_carries_over_to_another_kind() {
        let quote = Kind::Quote.make("слова".into());
        assert_eq!(carried(&quote), "слова");
        let list = Kind::Task.make(carried(&quote));
        assert_eq!(carried(&list), "слова");
        assert_eq!(carried(&Kind::H1.make("x".into())), "x");
    }

    #[test]
    fn markup_is_hidden_unless_editing() {
        let font = FontId::new(15.0, FontFamily::Proportional);
        let job = styled("a **b**", &font, false, false, &Default::default());
        let hidden: Vec<&str> = job
            .sections
            .iter()
            .filter(|s| s.format.color == Color32::TRANSPARENT)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(hidden, ["**", "**"]);
        let editing = styled("a **b**", &font, true, false, &Default::default());
        assert!(
            editing
                .sections
                .iter()
                .all(|s| s.format.color != Color32::TRANSPARENT)
        );
        assert_eq!(editing.text, "a **b**");
    }

    /// Draws the editor headless for a frame with these input events.
    fn frame(ctx: &egui::Context, blocks: &mut Vec<Node>, events: Vec<egui::Event>) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut changed = false;
        let mut out = ctx.run_ui(input, |ui| {
            changed |= show(ui, Lang::Ru, "p", blocks, &mut Env::default());
        });
        out.textures_delta.clear();
        changed
    }

    fn frame_env(
        ctx: &egui::Context,
        blocks: &mut Vec<Node>,
        env: &mut Env,
        events: Vec<egui::Event>,
    ) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut changed = false;
        let mut out = ctx.run_ui(input, |ui| {
            changed |= show(ui, Lang::Ru, "p", blocks, env);
        });
        out.textures_delta.clear();
        changed
    }

    #[test]
    fn at_finds_and_inserts_a_mention() {
        let ctx = egui::Context::default();
        let mut blocks = vec![para("Встреча с ")];
        let mut env = Env::default();
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        focus(
            &ctx,
            "p",
            Focus {
                key: blocks[0].key,
                at: usize::MAX,
            },
        );
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        frame_env(&ctx, &mut blocks, &mut env, vec![text("@")]);
        frame_env(&ctx, &mut blocks, &mut env, vec![text("ба")]);
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        assert_eq!(env.search.as_deref(), Some("ба"));
        // The answer comes; Enter takes the first hit.
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        env.hits = vec![MentionHit {
            kind: "token".into(),
            id: id.into(),
            label: "Барон".into(),
            detail: String::new(),
        }];
        env.hits_for = Some("ба".into());
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        frame_env(
            &ctx,
            &mut blocks,
            &mut env,
            vec![key(Key::Enter, Modifiers::NONE)],
        );
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        assert_eq!(texts(&blocks), [format!("Встреча с @[Барон](token:{id}) ")]);
        assert_eq!(env.search, None, "the menu closed");
        // An `@` inside a word is just a letter.
        frame_env(&ctx, &mut blocks, &mut env, vec![text("a@b")]);
        frame_env(&ctx, &mut blocks, &mut env, vec![]);
        assert_eq!(env.search, None);
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn text(t: &str) -> egui::Event {
        egui::Event::Text(t.into())
    }

    #[test]
    fn typing_in_the_editor() {
        let ctx = egui::Context::default();
        let mut blocks = vec![para("Привет")];
        frame(&ctx, &mut blocks, vec![]);
        focus(
            &ctx,
            "p",
            Focus {
                key: blocks[0].key,
                at: usize::MAX,
            },
        );
        frame(&ctx, &mut blocks, vec![]);
        frame(&ctx, &mut blocks, vec![]);
        // Enter at the end: a new block, written in.
        assert!(frame(
            &ctx,
            &mut blocks,
            vec![key(Key::Enter, Modifiers::NONE)]
        ));
        frame(&ctx, &mut blocks, vec![]);
        assert!(frame(&ctx, &mut blocks, vec![text("мир")]));
        assert_eq!(texts(&blocks), ["Привет", "мир"]);
        // Shift+Enter breaks the line inside the block.
        frame(&ctx, &mut blocks, vec![key(Key::Enter, Modifiers::SHIFT)]);
        assert_eq!(
            texts(&blocks),
            [
                "Привет",
                "мир
"
            ]
        );
        frame(
            &ctx,
            &mut blocks,
            vec![key(Key::Backspace, Modifiers::NONE)],
        );
        // A Markdown start turns it into a heading.
        frame(&ctx, &mut blocks, vec![key(Key::Enter, Modifiers::NONE)]);
        frame(&ctx, &mut blocks, vec![]);
        frame(&ctx, &mut blocks, vec![text("#"), text(" ")]);
        assert_eq!(
            blocks[2].block,
            Block::Heading {
                level: 1,
                text: String::new()
            }
        );
        frame(&ctx, &mut blocks, vec![]);
        frame(&ctx, &mut blocks, vec![text("Глава")]);
        assert_eq!(texts(&blocks)[2], "Глава");
        // Backspace at the start: text first, then joined to the block above.
        frame(&ctx, &mut blocks, vec![key(Key::Home, Modifiers::NONE)]);
        frame(
            &ctx,
            &mut blocks,
            vec![key(Key::Backspace, Modifiers::NONE)],
        );
        assert_eq!(blocks[2].block, Block::Paragraph("Глава".into()));
        frame(&ctx, &mut blocks, vec![]);
        frame(
            &ctx,
            &mut blocks,
            vec![key(Key::Backspace, Modifiers::NONE)],
        );
        assert_eq!(texts(&blocks), ["Привет", "мирГлава"]);
        // "/" opens the menu; Down and Enter choose its second block.
        frame(&ctx, &mut blocks, vec![]);
        frame(&ctx, &mut blocks, vec![key(Key::End, Modifiers::NONE)]);
        frame(&ctx, &mut blocks, vec![key(Key::Enter, Modifiers::NONE)]);
        frame(&ctx, &mut blocks, vec![]);
        frame(&ctx, &mut blocks, vec![text("/")]);
        frame(
            &ctx,
            &mut blocks,
            vec![key(Key::ArrowDown, Modifiers::NONE)],
        );
        frame(&ctx, &mut blocks, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(
            blocks[2].block,
            Block::Heading {
                level: 1,
                text: String::new()
            }
        );
    }
}
