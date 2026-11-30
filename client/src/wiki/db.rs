//! Wiki databases: properties, views and records as the server sends them,
//! and what a cell's value means.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::net::Tag;

/// At most this many properties in a database, as the server allows.
pub const MAX_PROPERTIES: usize = 30;
pub const MAX_OPTIONS: usize = 100;
pub const MAX_NAME: usize = 100;
pub const MAX_TEXT: usize = 2000;
pub const MAX_RECORDS: usize = 2000;

/// The colours a select variant can take.
pub const COLORS: [&str; 8] = [
    "gray", "brown", "orange", "yellow", "green", "blue", "purple", "red",
];

/// Property types the client can make; `relation` and `game_link` are
/// shown but not made here yet.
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
fn date(t: &str) -> Option<String> {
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

    #[test]
    fn new_names_do_not_repeat() {
        let mut db = Database::default();
        assert_eq!(db.fresh_name("Текст"), "Текст");
        db.properties.push(prop("text", json!({})));
        db.properties[0].name = "Текст".into();
        assert_eq!(db.fresh_name("Текст"), "Текст 2");
    }
}
