//! Wiki databases: properties, views and records as the server sends them,
//! and what a cell's value means.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::net::{RefInfo, Tag};

/// At most this many properties in a database, as the server allows.
pub const MAX_PROPERTIES: usize = 30;
pub const MAX_OPTIONS: usize = 100;
pub const MAX_NAME: usize = 100;
pub const MAX_TEXT: usize = 2000;
pub const MAX_RECORDS: usize = 2000;
pub const MAX_VIEWS: usize = 10;
pub const MAX_FILTERS: usize = 20;
pub const MAX_SORTS: usize = 3;
pub const MAX_FILTER_TEXT: usize = 200;
/// Links in one relation or game link value.
pub const MAX_LINKS: usize = 20;

/// The colours a select variant can take.
pub const COLORS: [&str; 8] = [
    "gray", "brown", "orange", "yellow", "green", "blue", "purple", "red",
];

/// Property types made from the "+" menu as they are; a relation also needs
/// its target database, and `game_link` has a line of its own.
pub const KINDS: [&str; 7] = [
    "text",
    "number",
    "select",
    "multi_select",
    "checkbox",
    "date",
    "url",
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Property {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub options: Value,
}

/// A variant of a select.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Variant {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub color: String,
}

impl Property {
    /// The variants of a select or a multi-select.
    pub fn variants(&self) -> Vec<Variant> {
        serde_json::from_value(self.options["options"].clone()).unwrap_or_default()
    }

    pub fn integer(&self) -> bool {
        self.options["format"] == "integer"
    }
}

/// The options of a select with these variants, as the server takes them.
pub fn variants_json(variants: &[Variant]) -> Value {
    let list: Vec<Value> = variants
        .iter()
        .map(|v| {
            let mut o = json!({ "name": v.name, "color": v.color });
            if !v.id.is_empty() {
                o["id"] = json!(v.id);
            }
            o
        })
        .collect();
    json!({ "options": list })
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct View {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub config: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub props: Map<String, Value>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct Database {
    #[serde(default)]
    pub properties: Vec<Property>,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub records: Vec<Record>,
    /// Names of what relation and game link values point to, by "kind:id".
    #[serde(default)]
    pub refs: HashMap<String, RefInfo>,
}

impl Property {
    /// The database a relation points to.
    pub fn target(&self) -> Option<&str> {
        self.options["targetDatabaseId"].as_str()
    }
}

impl View {
    pub fn config(&self) -> ViewConfig {
        serde_json::from_value(self.config.clone()).unwrap_or_default()
    }
}

/// What a view shows: which records, in what order, with which properties.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ViewConfig {
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub sorts: Vec<Sort>,
    #[serde(default)]
    pub visible: Vec<String>,
    #[serde(default)]
    pub widths: Map<String, Value>,
}

/// A record's built-in field, or one of its properties.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Column {
    #[serde(rename = "propertyId")]
    Property(String),
    #[serde(rename = "field")]
    Field(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    #[serde(flatten)]
    pub on: Column,
    pub op: String,
    /// `None` for operators without a value, and while one is not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    #[serde(flatten)]
    pub on: Column,
    pub dir: String,
}

/// What an operator compares with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    None,
    Text,
    Number,
    Variant,
    Date,
}

/// The filter operators of a property type (or `title`), as the server
/// allows them; the first is the default.
pub fn ops(kind: &str) -> &'static [(&'static str, Operand)] {
    use Operand::*;
    match kind {
        "text" | "url" | "title" => &[("contains", Text), ("empty", None), ("not_empty", None)],
        "number" => &[
            ("eq", Number),
            ("neq", Number),
            ("lt", Number),
            ("lte", Number),
            ("gt", Number),
            ("gte", Number),
            ("empty", None),
        ],
        "select" => &[("eq", Variant), ("neq", Variant), ("empty", None)],
        "multi_select" => &[
            ("contains", Variant),
            ("not_contains", Variant),
            ("empty", None),
        ],
        "checkbox" => &[("checked", None), ("unchecked", None)],
        "date" => &[
            ("eq", Date),
            ("before", Date),
            ("after", Date),
            ("empty", None),
        ],
        "relation" | "game_link" => &[("not_empty", None), ("empty", None)],
        _ => &[],
    }
}

/// The fields records sort by besides their properties.
pub const SORT_FIELDS: [&str; 3] = ["title", "createdAt", "updatedAt"];

impl Filter {
    /// A value operator without its value yet: kept but not applied or sent.
    pub fn complete(&self) -> bool {
        self.value.is_some() || !self.op_needs_value()
    }

    fn op_needs_value(&self) -> bool {
        !matches!(
            self.op.as_str(),
            "empty" | "not_empty" | "checked" | "unchecked"
        )
    }
}

impl ViewConfig {
    /// As the server stores it: drafts of filters are left out.
    pub fn to_json(&self) -> Value {
        let mut c = self.clone();
        c.filters.retain(Filter::complete);
        serde_json::to_value(c).unwrap_or_default()
    }

    pub fn shows(&self, property_id: &str) -> bool {
        self.visible.iter().any(|v| v == property_id)
    }
}

/// The records a view shows, in its order, by index in `db.records`.
pub fn shown(db: &Database, cfg: &ViewConfig) -> Vec<usize> {
    let prop = |c: &Column| match c {
        Column::Property(id) => db.properties.iter().find(|p| &p.id == id),
        Column::Field(_) => None,
    };
    let mut out: Vec<usize> = (0..db.records.len())
        .filter(|&i| {
            cfg.filters
                .iter()
                .filter(|f| f.complete())
                .all(|f| passes(&db.records[i], f, prop(&f.on)))
        })
        .collect();
    for s in cfg.sorts.iter().rev() {
        let p = prop(&s.on);
        if matches!(s.on, Column::Property(_)) && p.is_none() {
            continue;
        }
        // Stable, so earlier keys win; records without a value go last.
        out.sort_by(|&a, &b| {
            let a = key(&db.records[a], &s.on, p);
            let b = key(&db.records[b], &s.on, p);
            match (a, b) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) if s.dir == "desc" => {
                    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
                }
                (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
            }
        });
    }
    out
}

/// A sort key; one column gives keys of one kind.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum SortKey {
    Number(f64),
    Text(String),
}

fn key(r: &Record, on: &Column, p: Option<&Property>) -> Option<SortKey> {
    let Some(p) = p else {
        return match on {
            Column::Field(f) if f == "createdAt" => Some(SortKey::Number(r.created_at as f64)),
            Column::Field(f) if f == "updatedAt" => Some(SortKey::Number(r.updated_at as f64)),
            _ if r.title.trim().is_empty() => None,
            _ => Some(SortKey::Text(r.title.to_lowercase())),
        };
    };
    let v = r.props.get(&p.id)?;
    match p.kind.as_str() {
        "number" => v.as_f64().map(SortKey::Number),
        "checkbox" => Some(SortKey::Number(if v.as_bool()? { 1.0 } else { 0.0 })),
        // Variants sort in the order the GM gave them.
        "select" | "multi_select" => {
            let first = if p.kind == "select" {
                v.as_str()?.to_owned()
            } else {
                ids(v).into_iter().next()?
            };
            let at = p.variants().iter().position(|o| o.id == first)?;
            Some(SortKey::Number(at as f64))
        }
        "relation" | "game_link" => Some(SortKey::Number(v.as_array()?.len() as f64)),
        _ => Some(SortKey::Text(text(p, Some(v)).to_lowercase())),
    }
}

fn passes(r: &Record, f: &Filter, p: Option<&Property>) -> bool {
    let value = match (&f.on, p) {
        (Column::Field(field), _) if field == "title" => {
            (!r.title.trim().is_empty()).then(|| json!(r.title))
        }
        (Column::Property(_), Some(p)) => r.props.get(&p.id).cloned(),
        // A filter on what is gone keeps every record.
        _ => return true,
    };
    let empty = match &value {
        None | Some(Value::Null) => true,
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::String(s)) => s.is_empty(),
        _ => false,
    };
    let want = f.value.as_ref();
    let lower = |v: &Value| v.as_str().unwrap_or_default().to_lowercase();
    let checked = value.as_ref().and_then(Value::as_bool).unwrap_or(false);
    match f.op.as_str() {
        "empty" => empty,
        "not_empty" => !empty,
        "checked" => checked,
        "unchecked" => !checked,
        op if p.is_some_and(|p| p.kind == "multi_select") => {
            let w = want.and_then(Value::as_str).unwrap_or_default();
            let has = value
                .as_ref()
                .is_some_and(|v| ids(v).iter().any(|id| id == w));
            if op == "contains" { has } else { !has }
        }
        "contains" => match (&value, want) {
            (Some(v), Some(w)) => lower(v).contains(&lower(w)),
            _ => false,
        },
        op => {
            let Some(v) = &value else {
                // A missing value differs from any given one, and is no other.
                return op == "neq";
            };
            let ord = match (v.as_f64(), want.and_then(Value::as_f64)) {
                (Some(a), Some(b)) => a.partial_cmp(&b),
                _ => Some(lower(v).cmp(&want.map(lower).unwrap_or_default())),
            };
            match op {
                "eq" => ord == Some(Ordering::Equal),
                "neq" => ord != Some(Ordering::Equal),
                "lt" | "before" => ord == Some(Ordering::Less),
                "lte" => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
                "gt" | "after" => ord == Some(Ordering::Greater),
                "gte" => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
                _ => true,
            }
        }
    }
}

impl Database {
    /// A name for a new property of a kind, not taken yet.
    pub fn fresh_name(&self, base: &str) -> String {
        let taken = |n: &str| self.properties.iter().any(|p| p.name == n);
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .expect("some number is free")
    }
}

/// A value typed into a cell, as the server stores it: `Ok(None)` clears it,
/// `Err` says the text is not a value of this kind.
pub fn parse(p: &Property, text: &str) -> Result<Option<Value>, ()> {
    let t = text.trim();
    match p.kind.as_str() {
        // Text keeps its spaces; an empty text is no value.
        "text" if text.is_empty() => Ok(None),
        "text" if text.chars().count() <= MAX_TEXT => Ok(Some(json!(text))),
        _ if t.is_empty() => Ok(None),
        "number" => {
            let n: f64 = t.replace(',', ".").parse().map_err(|_| ())?;
            if !n.is_finite() || (p.integer() && n.fract() != 0.0) {
                return Err(());
            }
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                Ok(Some(json!(n as i64)))
            } else {
                Ok(Some(json!(n)))
            }
        }
        "date" => date(t).map(|d| Some(json!(d))).ok_or(()),
        "url" if (t.starts_with("http://") || t.starts_with("https://")) && t.len() <= 2000 => {
            Ok(Some(json!(t)))
        }
        _ => Err(()),
    }
}

/// `YYYY-MM-DD`, also from `DD.MM.YYYY`.
pub fn date(t: &str) -> Option<String> {
    let (y, m, d) = if let Some((d, rest)) = t.split_once('.') {
        let (m, y) = rest.split_once('.')?;
        (y, m, d)
    } else {
        let mut it = t.splitn(3, '-');
        (it.next()?, it.next()?, it.next()?)
    };
    let (y, m, d): (i32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    ((1..=9999).contains(&y) && (1..=days).contains(&d)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// A value as a line of text: what a cell shows and starts editing with.
pub fn text(p: &Property, v: Option<&Value>) -> String {
    let Some(v) = v else {
        return String::new();
    };
    match p.kind.as_str() {
        "number" => match v.as_f64() {
            Some(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => format!("{}", n as i64),
            Some(n) => format!("{n}"),
            None => String::new(),
        },
        "select" => {
            let id = v.as_str().unwrap_or_default();
            p.variants()
                .into_iter()
                .find(|o| o.id == id)
                .map(|o| o.name)
                .unwrap_or_default()
        }
        "multi_select" => {
            let all = p.variants();
            ids(v)
                .iter()
                .filter_map(|id| all.iter().find(|o| &o.id == id).map(|o| o.name.clone()))
                .collect::<Vec<_>>()
                .join(", ")
        }
        "checkbox" => String::new(),
        "relation" | "game_link" => v.as_array().map_or(0, Vec::len).to_string(),
        _ => v.as_str().unwrap_or_default().to_owned(),
    }
}

/// The ids in a multi-select's value.
pub fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Puts or removes a value in props.
pub fn set(props: &mut Map<String, Value>, id: &str, value: Option<Value>) {
    match value {
        Some(v) => {
            props.insert(id.to_owned(), v);
        }
        None => {
            props.remove(id);
        }
    }
}

/// One scenario for the server and the preview's fake alike: a database
/// gets properties and a record with values, then loses a property.
#[cfg(test)]
pub fn script(
    campaign_id: &str,
    mut answer: impl FnMut(super::net::Call) -> Vec<super::net::Reply>,
) {
    use super::net::{Call, Reply, Start};
    let database = |replies: &[Reply]| -> Database {
        replies
            .iter()
            .rev()
            .find_map(|r| match r {
                Reply::Database { db, .. } => Some((**db).clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no database in {replies:?}"))
    };
    let replies = answer(Call::Create {
        campaign_id: campaign_id.into(),
        parent_id: None,
        start: Start::Database,
    });
    let Some(Reply::Created(page)) = replies.first() else {
        panic!("{replies:?}");
    };
    assert_eq!(page.kind, "database");
    let db_id = page.id.clone();

    let replies = answer(Call::AddProperty {
        page_id: db_id.clone(),
        name: "Роль".into(),
        kind: "select".into(),
        options: Some(variants_json(&[Variant {
            id: String::new(),
            name: "Враг".into(),
            color: "red".into(),
        }])),
    });
    let db = database(&replies);
    let role = db.properties[0].clone();
    let enemy = role.variants()[0].id.clone();
    assert!(!enemy.is_empty(), "the variant got an id");
    let replies = answer(Call::AddProperty {
        page_id: db_id.clone(),
        name: "Уровень".into(),
        kind: "number".into(),
        options: Some(json!({"format": "integer"})),
    });
    let level = database(&replies).properties[1].clone();
    assert!(level.integer());

    let replies = answer(Call::CreateRecord {
        campaign_id: campaign_id.into(),
        page_id: db_id.clone(),
    });
    let record = database(&replies).records[0].id.clone();
    let Some(Reply::Loaded { tree, .. }) = replies.last() else {
        panic!("{replies:?}");
    };
    assert!(
        tree.iter().all(|n| n.id != record),
        "records stay out of the tree"
    );
    assert_eq!(tree.iter().find(|n| n.id == db_id).unwrap().record_count, 1);

    let mut props = Map::new();
    props.insert(role.id.clone(), json!(enemy));
    props.insert(level.id.clone(), json!(7));
    let replies = answer(Call::SetProps {
        page_id: db_id.clone(),
        record_id: record.clone(),
        props: Value::Object(props),
    });
    let Some(Reply::Props { props, .. }) = replies.first() else {
        panic!("{replies:?}");
    };
    assert_eq!(text(&role, props.get(&role.id)), "Враг");
    assert_eq!(text(&level, props.get(&level.id)), "7");

    let replies = answer(Call::SetProps {
        page_id: db_id.clone(),
        record_id: record.clone(),
        props: json!({ level.id.clone(): null }),
    });
    let Some(Reply::Props { props, .. }) = replies.first() else {
        panic!("{replies:?}");
    };
    assert!(props.get(&level.id).is_none());

    let replies = answer(Call::PatchProperty {
        page_id: db_id.clone(),
        property_id: level.id.clone(),
        name: Some("Ранг".into()),
        options: None,
        position: Some(0),
    });
    assert_eq!(database(&replies).properties[0].name, "Ранг");
    let replies = answer(Call::DeleteProperty {
        page_id: db_id.clone(),
        property_id: role.id.clone(),
    });
    let db = database(&replies);
    assert_eq!(db.properties.len(), 1);
    assert!(db.records[0].props.get(&role.id).is_none());

    // Views: a second one, its filters and sorts, and it goes again.
    let replies = answer(Call::AddView {
        page_id: db_id.clone(),
        name: "Карточки".into(),
        kind: "cards".into(),
    });
    let db = database(&replies);
    let cards = db.views.last().expect("a new view").clone();
    assert_eq!(cards.kind, "cards");
    assert!(
        cards.config().shows(&db.properties[0].id),
        "a new view shows every property"
    );
    let mut cfg = cards.config();
    cfg.sorts.push(Sort {
        on: Column::Field("title".into()),
        dir: "desc".into(),
    });
    cfg.filters.push(Filter {
        on: Column::Property(db.properties[0].id.clone()),
        op: "gte".into(),
        value: Some(json!(2)),
    });
    let replies = answer(Call::PatchView {
        page_id: db_id.clone(),
        view_id: cards.id.clone(),
        name: Some("Сильные".into()),
        config: Some(cfg.to_json()),
        position: None,
    });
    assert!(
        replies.iter().all(|r| !matches!(r, Reply::Failed { .. })),
        "{replies:?}"
    );
    let db = database(&answer(Call::Database {
        page_id: db_id.clone(),
    }));
    let saved = db.views.iter().find(|v| v.id == cards.id).expect("kept");
    assert_eq!(saved.name, "Сильные");
    assert_eq!(saved.config().sorts, cfg.sorts);
    assert_eq!(saved.config().filters, cfg.filters);
    let replies = answer(Call::DeleteView {
        page_id: db_id.clone(),
        view_id: cards.id.clone(),
    });
    assert_eq!(database(&replies).views.len(), 1);

    // A relation to another database names the records it links.
    let replies = answer(Call::Create {
        campaign_id: campaign_id.into(),
        parent_id: None,
        start: Start::Database,
    });
    let Some(Reply::Created(quests)) = replies.first() else {
        panic!("{replies:?}");
    };
    let replies = answer(Call::AddProperty {
        page_id: quests.id.clone(),
        name: "Кто".into(),
        kind: "relation".into(),
        options: Some(json!({ "targetDatabaseId": db_id })),
    });
    let who = database(&replies).properties[0].clone();
    assert_eq!(who.target(), Some(db_id.as_str()));
    let replies = answer(Call::CreateRecord {
        campaign_id: campaign_id.into(),
        page_id: quests.id.clone(),
    });
    let quest = database(&replies).records[0].id.clone();
    let replies = answer(Call::SetProps {
        page_id: quests.id.clone(),
        record_id: quest,
        props: json!({ who.id.clone(): [record.clone()] }),
    });
    assert!(
        matches!(replies.first(), Some(Reply::Props { .. })),
        "{replies:?}"
    );
    let db = database(&answer(Call::Database {
        page_id: quests.id.clone(),
    }));
    let named = db.refs.get(&format!("page:{record}")).expect("named");
    assert!(named.exists);

    let replies = answer(Call::Open {
        page_id: record.clone(),
    });
    let Some(Reply::Opened(page)) = replies.first() else {
        panic!("{replies:?}");
    };
    assert!(page.is_record);
    assert_eq!(page.parent_id.as_deref(), Some(db_id.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(kind: &str, options: Value) -> Property {
        Property {
            id: "p".into(),
            name: "П".into(),
            kind: kind.into(),
            position: 0,
            options,
        }
    }

    #[test]
    fn typed_values_become_server_values() {
        let n = prop("number", json!({"format": "decimal"}));
        assert_eq!(parse(&n, " 3,5 "), Ok(Some(json!(3.5))));
        assert_eq!(parse(&n, "12"), Ok(Some(json!(12))));
        assert_eq!(parse(&n, ""), Ok(None));
        assert_eq!(parse(&n, "много"), Err(()));
        let i = prop("number", json!({"format": "integer"}));
        assert_eq!(parse(&i, "1.5"), Err(()));
        assert_eq!(text(&i, Some(&json!(7))), "7");

        let d = prop("date", json!({}));
        assert_eq!(parse(&d, "2026-11-30"), Ok(Some(json!("2026-11-30"))));
        assert_eq!(parse(&d, "1.2.2027"), Ok(Some(json!("2027-02-01"))));
        assert_eq!(parse(&d, "2026-02-30"), Err(()));
        assert_eq!(parse(&d, "2024-02-29"), Ok(Some(json!("2024-02-29"))));

        let u = prop("url", json!({}));
        assert_eq!(parse(&u, "example.com"), Err(()));
        assert_eq!(
            parse(&u, "https://example.com"),
            Ok(Some(json!("https://example.com")))
        );

        let t = prop("text", json!({}));
        assert_eq!(parse(&t, "  да "), Ok(Some(json!("  да "))));
        assert_eq!(parse(&t, ""), Ok(None));
    }

    #[test]
    fn selects_show_their_variant_names() {
        let s = prop(
            "multi_select",
            json!({"options": [
                {"id": "a", "name": "Друг", "color": "green"},
                {"id": "b", "name": "Враг", "color": "red"}]}),
        );
        assert_eq!(text(&s, Some(&json!(["b", "a", "x"]))), "Враг, Друг");
        let back = variants_json(&s.variants());
        assert_eq!(back["options"][0]["id"], "a");
        let fresh = variants_json(&[Variant {
            id: String::new(),
            name: "Нейтрал".into(),
            color: "gray".into(),
        }]);
        assert!(fresh["options"][0].get("id").is_none());
    }

    fn record(title: &str, props: Value) -> Record {
        Record {
            id: title.into(),
            title: title.into(),
            icon: String::new(),
            props: props.as_object().cloned().unwrap_or_default(),
            tags: Vec::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    /// NPCs with a level, a role and whether they live.
    fn npcs() -> Database {
        let mut level = prop("number", json!({"format": "integer"}));
        level.id = "level".into();
        let mut role = prop(
            "select",
            json!({"options": [
                {"id": "ally", "name": "Союзник", "color": "green"},
                {"id": "foe", "name": "Враг", "color": "red"}]}),
        );
        role.id = "role".into();
        let mut alive = prop("checkbox", json!({}));
        alive.id = "alive".into();
        Database {
            properties: vec![level, role, alive],
            records: vec![
                record("Вдова", json!({"level": 2, "role": "ally", "alive": true})),
                record("Барон", json!({"level": 7, "role": "foe", "alive": true})),
                record("Смотритель", json!({"level": 3, "role": "ally"})),
                record("", json!({})),
            ],
            ..Default::default()
        }
    }

    fn titles(db: &Database, cfg: &ViewConfig) -> Vec<String> {
        shown(db, cfg)
            .into_iter()
            .map(|i| db.records[i].title.clone())
            .collect()
    }

    fn column(on: &str) -> Column {
        if on == "title" {
            Column::Field(on.into())
        } else {
            Column::Property(on.into())
        }
    }

    fn filter(on: &str, op: &str, value: Option<Value>) -> Filter {
        Filter {
            on: column(on),
            op: op.into(),
            value,
        }
    }

    #[test]
    fn views_filter_records() {
        let db = npcs();
        let only = |f: Filter| {
            titles(
                &db,
                &ViewConfig {
                    filters: vec![f],
                    ..Default::default()
                },
            )
        };
        assert_eq!(
            only(filter("level", "gte", Some(json!(3)))),
            ["Барон", "Смотритель"]
        );
        assert_eq!(only(filter("level", "empty", None)), [""]);
        assert_eq!(
            only(filter("level", "neq", Some(json!(2)))),
            ["Барон", "Смотритель", ""]
        );
        assert_eq!(only(filter("role", "eq", Some(json!("foe")))), ["Барон"]);
        assert_eq!(only(filter("alive", "unchecked", None)), ["Смотритель", ""]);
        assert_eq!(
            only(filter("title", "contains", Some(json!("ВДО")))),
            ["Вдова"]
        );
        // A draft without its value filters nothing yet.
        assert_eq!(only(filter("title", "contains", None)).len(), 4);
        // Every filter must pass.
        let both = ViewConfig {
            filters: vec![
                filter("role", "eq", Some(json!("ally"))),
                filter("level", "gt", Some(json!(2))),
            ],
            ..Default::default()
        };
        assert_eq!(titles(&db, &both), ["Смотритель"]);
    }

    #[test]
    fn views_sort_records() {
        let db = npcs();
        let by = |sorts: &[(&str, &str)]| {
            let sorts = sorts
                .iter()
                .map(|(on, dir)| Sort {
                    on: column(on),
                    dir: (*dir).into(),
                })
                .collect();
            titles(
                &db,
                &ViewConfig {
                    sorts,
                    ..Default::default()
                },
            )
        };
        // Records without a value go last either way.
        assert_eq!(
            by(&[("level", "desc")]),
            ["Барон", "Смотритель", "Вдова", ""]
        );
        assert_eq!(
            by(&[("level", "asc")]),
            ["Вдова", "Смотритель", "Барон", ""]
        );
        assert_eq!(
            by(&[("title", "asc")]),
            ["Барон", "Вдова", "Смотритель", ""]
        );
        // Variants sort in their order; the next key breaks ties.
        assert_eq!(
            by(&[("role", "asc"), ("level", "desc")]),
            ["Смотритель", "Вдова", "Барон", ""]
        );
    }

    #[test]
    fn view_configs_read_and_write_the_servers_shape() {
        let raw = json!({
            "filters": [
                {"propertyId": "level", "op": "gt", "value": 2},
                {"field": "title", "op": "empty"}],
            "sorts": [{"field": "createdAt", "dir": "desc"}],
            "visible": ["level"],
            "widths": {}
        });
        let mut cfg: ViewConfig = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(cfg.filters[0].on, Column::Property("level".into()));
        assert!(cfg.shows("level") && !cfg.shows("role"));
        assert_eq!(cfg.to_json(), raw);
        // A draft stays out of what is sent.
        cfg.filters.push(filter("title", "contains", None));
        assert_eq!(cfg.to_json(), raw);
    }

    #[test]
    fn new_names_do_not_repeat() {
        let mut db = Database::default();
        assert_eq!(db.fresh_name("Текст"), "Текст");
        db.properties.push(prop("text", json!({})));
        db.properties[0].name = "Текст".into();
        assert_eq!(db.fresh_name("Текст"), "Текст 2");
    }
}
