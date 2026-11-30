//! A wiki page as blocks the editor works with, and its JSON in the server's
//! schema v1 (docs/systems/gm-wiki.md, internal/wiki/doc/schema.go).
//!
//! Text inside a block is kept as markup the GM types and sees styled:
//! `**bold**`, `*italic*`, `++underline++`, `~~strike~~`, `` `code` ``,
//! `[text](https://…)`, `@[label](page:ID)`, `[[2d6+3]]`, a line break as
//! `\n`, and `\` before a character that would start markup.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value, json};

use super::inline;

/// A block with a key that stays with it while blocks move around, for the
/// editor's widgets and focus.
#[derive(Debug, Clone)]
pub struct Node {
    pub key: u64,
    pub block: Block,
}

impl PartialEq for Node {
    /// Keys are the editor's; two documents are equal by their blocks.
    fn eq(&self, other: &Self) -> bool {
        self.block == other.block
    }
}

impl Node {
    pub fn new(block: Block) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            key: NEXT.fetch_add(1, Ordering::Relaxed),
            block,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(String),
    Heading {
        level: u8,
        text: String,
    },
    List {
        kind: ListKind,
        items: Vec<Item>,
    },
    Quote(Vec<Node>),
    Callout {
        emoji: String,
        blocks: Vec<Node>,
    },
    Rule,
    Code {
        language: String,
        text: String,
    },
    Table(Vec<Vec<Cell>>),
    Image {
        asset_id: String,
        alt: String,
    },
    Details {
        open: bool,
        summary: String,
        blocks: Vec<Node>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    /// Numbered from `start`.
    Ordered(u32),
    Task,
}

/// A list item: its first block is a paragraph; `checked` is a task's.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub checked: bool,
    pub blocks: Vec<Node>,
}

impl Item {
    pub fn new(text: String) -> Self {
        Self {
            checked: false,
            blocks: vec![Node::new(Block::Paragraph(text))],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub header: bool,
    pub width: Option<i64>,
    pub blocks: Vec<Node>,
}

impl Cell {
    pub fn new(header: bool) -> Self {
        Self {
            header,
            width: None,
            blocks: vec![Node::new(Block::Paragraph(String::new()))],
        }
    }
}

/// Calls `f` on every text written as markup, nested blocks too; code is
/// not markup.
pub fn each_text(nodes: &mut [Node], f: &mut impl FnMut(&mut String)) {
    for n in nodes {
        match &mut n.block {
            Block::Paragraph(t) | Block::Heading { text: t, .. } => f(t),
            Block::List { items, .. } => {
                for i in items {
                    each_text(&mut i.blocks, f);
                }
            }
            Block::Quote(blocks) | Block::Callout { blocks, .. } => each_text(blocks, f),
            Block::Details {
                summary, blocks, ..
            } => {
                f(summary);
                each_text(blocks, f);
            }
            Block::Table(rows) => {
                for row in rows {
                    for cell in row {
                        each_text(&mut cell.blocks, f);
                    }
                }
            }
            Block::Rule | Block::Code { .. } | Block::Image { .. } => {}
        }
    }
}

/// An empty page: one empty paragraph, as the schema wants at least a block.
pub fn empty() -> Vec<Node> {
    vec![Node::new(Block::Paragraph(String::new()))]
}

/// The blocks of a stored document.
pub fn from_json(doc: &Value) -> Result<Vec<Node>, String> {
    if kind(doc) != "doc" {
        return Err("not a document".into());
    }
    let blocks = blocks(doc)?;
    Ok(if blocks.is_empty() { empty() } else { blocks })
}

/// The document to store.
pub fn to_json(nodes: &[Node]) -> Value {
    let content: Vec<Value> = if nodes.is_empty() {
        vec![json!({"type": "paragraph"})]
    } else {
        nodes.iter().map(block_json).collect()
    };
    json!({"type": "doc", "content": content})
}

fn kind(v: &Value) -> &str {
    v.get("type").and_then(Value::as_str).unwrap_or("")
}

fn content(v: &Value) -> &[Value] {
    v.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn attr<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    v.get("attrs")
        .and_then(|a| a.get(name))
        .filter(|a| !a.is_null())
}

fn attr_str(v: &Value, name: &str) -> String {
    attr(v, name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn attr_bool(v: &Value, name: &str) -> bool {
    attr(v, name).and_then(Value::as_bool).unwrap_or(false)
}

fn blocks(v: &Value) -> Result<Vec<Node>, String> {
    content(v).iter().map(block).collect()
}

fn block(v: &Value) -> Result<Node, String> {
    let b = match kind(v) {
        "paragraph" => Block::Paragraph(inline::to_markup(content(v))?),
        "heading" => Block::Heading {
            level: attr(v, "level")
                .and_then(Value::as_f64)
                .map_or(1, |l| l.clamp(1.0, 3.0) as u8),
            text: inline::to_markup(content(v))?,
        },
        "bulletList" => list(v, ListKind::Bullet)?,
        "orderedList" => {
            let start = attr(v, "start")
                .and_then(Value::as_f64)
                .map_or(1, |s| s.clamp(1.0, 10_000.0) as u32);
            list(v, ListKind::Ordered(start))?
        }
        "taskList" => list(v, ListKind::Task)?,
        "blockquote" => Block::Quote(blocks(v)?),
        "callout" => Block::Callout {
            emoji: Some(attr_str(v, "emoji"))
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| DEFAULT_EMOJI.to_owned()),
            blocks: blocks(v)?,
        },
        "horizontalRule" => Block::Rule,
        "codeBlock" => Block::Code {
            language: attr_str(v, "language"),
            text: content(v)
                .iter()
                .filter_map(|t| t.get("text").and_then(Value::as_str))
                .collect(),
        },
        "table" => Block::Table(
            content(v)
                .iter()
                .map(|row| content(row).iter().map(cell).collect())
                .collect::<Result<_, _>>()?,
        ),
        "image" => Block::Image {
            asset_id: attr_str(v, "assetId"),
            alt: attr_str(v, "alt"),
        },
        "details" => {
            let parts = content(v);
            let summary = parts
                .iter()
                .find(|p| kind(p) == "detailsSummary")
                .map(|s| inline::to_markup(content(s)))
                .transpose()?
                .unwrap_or_default();
            let inner = parts
                .iter()
                .find(|p| kind(p) == "detailsContent")
                .map(blocks)
                .transpose()?
                .unwrap_or_default();
            Block::Details {
                open: attr_bool(v, "open"),
                summary,
                blocks: inner,
            }
        }
        other => return Err(format!("unknown block {other:?}")),
    };
    Ok(Node::new(b))
}

fn list(v: &Value, kind: ListKind) -> Result<Block, String> {
    let items = content(v)
        .iter()
        .map(|item| {
            Ok(Item {
                checked: attr_bool(item, "checked"),
                blocks: blocks(item)?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Block::List { kind, items })
}

fn cell(v: &Value) -> Result<Cell, String> {
    Ok(Cell {
        header: kind(v) == "tableHeader",
        width: attr(v, "colwidth")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_i64),
        blocks: blocks(v)?,
    })
}

/// The emoji of a new callout, as the schema's default.
pub const DEFAULT_EMOJI: &str = "💡";

fn with_content(mut v: Map<String, Value>, children: Vec<Value>) -> Value {
    if !children.is_empty() {
        v.insert("content".into(), Value::Array(children));
    }
    Value::Object(v)
}

fn node(kind: &str, attrs: Option<Value>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("type".into(), json!(kind));
    if let Some(a) = attrs {
        m.insert("attrs".into(), a);
    }
    m
}

/// A container's blocks; the schema wants at least one.
fn children(nodes: &[Node]) -> Vec<Value> {
    if nodes.is_empty() {
        vec![json!({"type": "paragraph"})]
    } else {
        nodes.iter().map(block_json).collect()
    }
}

fn block_json(n: &Node) -> Value {
    match &n.block {
        Block::Paragraph(text) => with_content(node("paragraph", None), inline::to_json(text)),
        Block::Heading { level, text } => with_content(
            node("heading", Some(json!({"level": level}))),
            inline::to_json(text),
        ),
        Block::List { kind, items } => {
            let (name, attrs, item) = match kind {
                ListKind::Bullet => ("bulletList", None, "listItem"),
                ListKind::Ordered(start) => {
                    ("orderedList", Some(json!({"start": start})), "listItem")
                }
                ListKind::Task => ("taskList", None, "taskItem"),
            };
            let items = items
                .iter()
                .map(|i| {
                    let attrs = (*kind == ListKind::Task).then(|| json!({"checked": i.checked}));
                    // An item starts with a paragraph.
                    let mut blocks = children(&i.blocks);
                    if blocks.first().map(kind_of) != Some("paragraph") {
                        blocks.insert(0, json!({"type": "paragraph"}));
                    }
                    with_content(node(item, attrs), blocks)
                })
                .collect();
            with_content(node(name, attrs), items)
        }
        Block::Quote(blocks) => with_content(node("blockquote", None), children(blocks)),
        Block::Callout { emoji, blocks } => with_content(
            node("callout", Some(json!({"emoji": emoji}))),
            children(blocks),
        ),
        Block::Rule => Value::Object(node("horizontalRule", None)),
        Block::Code { language, text } => {
            let body = if text.is_empty() {
                Vec::new()
            } else {
                vec![json!({"type": "text", "text": text})]
            };
            with_content(node("codeBlock", Some(json!({"language": language}))), body)
        }
        Block::Table(rows) => {
            let rows = rows
                .iter()
                .map(|row| {
                    let cells = row
                        .iter()
                        .map(|c| {
                            let name = if c.header { "tableHeader" } else { "tableCell" };
                            let width = c.width.map(|w| json!([w])).unwrap_or(Value::Null);
                            let attrs = json!({"colspan": 1, "colwidth": width, "rowspan": 1});
                            with_content(node(name, Some(attrs)), children(&c.blocks))
                        })
                        .collect();
                    with_content(node("tableRow", None), cells)
                })
                .collect();
            with_content(node("table", None), rows)
        }
        Block::Image { asset_id, alt } => Value::Object(node(
            "image",
            Some(json!({"alt": alt, "assetId": asset_id})),
        )),
        Block::Details {
            open,
            summary,
            blocks,
        } => with_content(
            node("details", Some(json!({"open": open}))),
            vec![
                with_content(node("detailsSummary", None), inline::to_json(summary)),
                with_content(node("detailsContent", None), children(blocks)),
            ],
        ),
    }
}

fn kind_of(v: &Value) -> &str {
    kind(v)
}

/// The plain text of the blocks, for a search snippet or a title.
pub fn plain_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for n in nodes {
        let text = match &n.block {
            Block::Paragraph(t) | Block::Heading { text: t, .. } => inline::plain(t),
            Block::Code { text, .. } => text.clone(),
            _ => continue,
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str = include_str!("../../../internal/wiki/doc/testdata/full.golden.json");

    #[test]
    fn every_block_of_the_schema_comes_back_as_the_server_keeps_it() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        let blocks = from_json(&golden).unwrap();
        assert_eq!(to_json(&blocks), golden);
    }

    #[test]
    fn the_raw_document_reads_like_the_golden_one() {
        let raw: Value = serde_json::from_str(include_str!(
            "../../../internal/wiki/doc/testdata/full.json"
        ))
        .unwrap();
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        assert_eq!(from_json(&raw).unwrap(), from_json(&golden).unwrap());
    }

    #[test]
    fn empty_documents_and_containers_get_a_paragraph() {
        assert_eq!(
            to_json(&[]),
            json!({"type": "doc", "content": [{"type": "paragraph"}]})
        );
        let quote = Node::new(Block::Quote(Vec::new()));
        assert_eq!(
            to_json(&[quote])["content"][0],
            json!({"type": "blockquote", "content": [{"type": "paragraph"}]})
        );
        let doc = json!({"type": "doc", "content": []});
        assert_eq!(from_json(&doc).unwrap().len(), 1);
        assert!(from_json(&json!({"type": "paragraph"})).is_err());
    }

    #[test]
    fn an_item_starts_with_a_paragraph() {
        let item = Item {
            checked: true,
            blocks: vec![Node::new(Block::Rule)],
        };
        let list = Node::new(Block::List {
            kind: ListKind::Task,
            items: vec![item],
        });
        let v = to_json(&[list]);
        let first = &v["content"][0]["content"][0];
        assert_eq!(first["attrs"]["checked"], json!(true));
        assert_eq!(first["content"][0]["type"], json!("paragraph"));
        assert_eq!(first["content"][1]["type"], json!("horizontalRule"));
    }
}
