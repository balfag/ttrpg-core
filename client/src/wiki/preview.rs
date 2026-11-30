//! A wiki in memory for `--preview`: it answers the calls the server would,
//! with sample pages, so the screens can be seen and tried without a server.

use super::db::{self, Database, Property, View};
use super::doc::{self, Block, Item, ListKind, Node};
use super::inline;
use super::net::{
    Call, Hit, MentionHit, Page, PageRef, RefInfo, Reply, Segment, Start, Tag, TagCount, Template,
    TrashItem, TreeNode,
};

struct Stored {
    page: Page,
    position: i64,
    deleted_at: Option<i64>,
}

/// Scenes and tokens of the preview, for game links: kind, id, name, detail.
const GAME: [(&str, &str, &str, &str); 4] = [
    (
        "scene",
        "SCENEAAAAAAAAAAAAAAAAAAAA1",
        "Таверна «Пьяный гусь»",
        "сцена",
    ),
    (
        "scene",
        "SCENEAAAAAAAAAAAAAAAAAAAA2",
        "Замок на скале",
        "сцена",
    ),
    (
        "token",
        "TOKENAAAAAAAAAAAAAAAAAAAA1",
        "Барон Мирты",
        "фишка · Замок на скале",
    ),
    (
        "token",
        "TOKENAAAAAAAAAAAAAAAAAAAA2",
        "Стражник",
        "фишка · Замок на скале",
    ),
];

pub struct Fake {
    campaign_id: String,
    pages: Vec<Stored>,
    tags: Vec<Tag>,
    templates: Vec<(Template, serde_json::Value)>,
    /// Properties and views of databases by page id; records are pages.
    databases: std::collections::HashMap<String, (Vec<Property>, Vec<View>)>,
    next: u32,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn para(t: &str) -> Node {
    Node::new(Block::Paragraph(t.into()))
}

impl Fake {
    pub fn new(campaign_id: &str) -> Self {
        let mut fake = Self {
            campaign_id: campaign_id.to_owned(),
            pages: Vec::new(),
            tags: Vec::new(),
            templates: Vec::new(),
            databases: std::collections::HashMap::new(),
            next: 0,
        };
        let world = fake.add(None, "Мир", "🗺", vec![
            Node::new(Block::Heading { level: 1, text: "Побережье Туманов".into() }),
            para("Край **рыбацких деревень** и старых маяков. Здесь *никто* не ходит в туман без фонаря."),
            Node::new(Block::Callout {
                emoji: "💡".into(),
                blocks: vec![para("Игроки знают только то, что написано выше черты.")],
            }),
            Node::new(Block::Rule),
            Node::new(Block::List {
                kind: ListKind::Bullet,
                items: vec![
                    Item::new("Мирта — портовый город".into()),
                    Item::new("Солёные болота".into()),
                    Item::new("Остров Колокола".into()),
                ],
            }),
        ]);
        let city = fake.add(
            Some(&world),
            "Город Мирта",
            "🏰",
            vec![
                para("Порт с ++деревянными++ причалами. Стража берёт пошлину `2 серебра`."),
                Node::new(Block::Quote(vec![para(
                    "«В Мирте всё продаётся, кроме тишины».",
                )])),
            ],
        );
        let tavern = fake.add(
            Some(&world),
            "Таверна «Пьяный гусь»",
            "🍺",
            vec![
                Node::new(Block::Heading {
                    level: 2,
                    text: "Хозяйка".into(),
                }),
                para("Вдова Ольса, помнит всех должников."),
                Node::new(Block::List {
                    kind: ListKind::Task,
                    items: vec![
                        Item {
                            checked: true,
                            ..Item::new("Нанять охрану".into())
                        },
                        Item::new("Найти пропавший бочонок".into()),
                    ],
                }),
            ],
        );
        // A mention and a roll, so the preview shows both.
        if let Some(s) = fake.pages.iter_mut().find(|s| s.page.id == world) {
            let mut blocks = doc::from_json(&s.page.content).unwrap_or_default();
            blocks.push(para(&format!(
                "Герои встречаются в {} — драка там идёт на [[1d20+2]].",
                inline::mention("Таверна «Пьяный гусь»", "page", &tavern)
            )));
            s.page.content = doc::to_json(&blocks);
        }
        let people = fake.add(
            None,
            "Персонажи",
            "🧙",
            vec![para("Мастерские персонажи кампании.")],
        );
        fake.add(
            None,
            "Квесты",
            "📜",
            vec![
                Node::new(Block::List {
                    kind: ListKind::Ordered(1),
                    items: vec![
                        Item::new("Свет на Острове Колокола".into()),
                        Item::new("Долг перед гильдией".into()),
                    ],
                }),
                Node::new(Block::Code {
                    language: "dice".into(),
                    text: "2d6+3".into(),
                }),
            ],
        );
        // A database of characters.
        let npcs = fake.add_database(
            Some(&people),
            "НИП",
            vec![
                (
                    "Роль",
                    "select",
                    serde_json::json!({"options": [
                    {"id": "VARAAAAAAAAAAAAAAAAAAAAAA1", "name": "Союзник", "color": "green"},
                    {"id": "VARAAAAAAAAAAAAAAAAAAAAAA2", "name": "Враг", "color": "red"},
                    {"id": "VARAAAAAAAAAAAAAAAAAAAAAA3", "name": "Торговец", "color": "yellow"}]}),
                ),
                (
                    "Уровень",
                    "number",
                    serde_json::json!({"format": "integer"}),
                ),
                ("Жив", "checkbox", serde_json::json!({})),
                ("Где", "text", serde_json::json!({})),
            ],
        );
        let ids: Vec<String> = fake.databases[&npcs]
            .0
            .iter()
            .map(|p| p.id.clone())
            .collect();
        for (title, role, level, alive, place) in [
            (
                "Вдова Ольса",
                "VARAAAAAAAAAAAAAAAAAAAAAA3",
                2,
                true,
                "Таверна «Пьяный гусь»",
            ),
            (
                "Барон Мирты",
                "VARAAAAAAAAAAAAAAAAAAAAAA2",
                7,
                true,
                "Замок на скале",
            ),
            (
                "Смотритель маяка",
                "VARAAAAAAAAAAAAAAAAAAAAAA1",
                3,
                false,
                "Остров Колокола",
            ),
        ] {
            let mut props = serde_json::Map::new();
            props.insert(ids[0].clone(), serde_json::json!(role));
            props.insert(ids[1].clone(), serde_json::json!(level));
            props.insert(ids[2].clone(), serde_json::json!(alive));
            props.insert(ids[3].clone(), serde_json::json!(place));
            fake.add_record(&npcs, title, props);
        }
        // The same records as cards, the strongest first.
        let level = ids[1].clone();
        if let Some((_, views)) = fake.databases.get_mut(&npcs) {
            let mut cards = views[0].clone();
            cards.id = "VIEWAAAAAAAAAAAAAAAAAAAAA2".into();
            cards.name = "Карточки".into();
            cards.kind = "cards".into();
            cards.position = 1;
            cards.config["sorts"] = serde_json::json!([{"propertyId": level, "dir": "desc"}]);
            views.push(cards);
        }
        let quests = fake.add_database(
            Some(&people),
            "Задания",
            vec![
                (
                    "Заказчик",
                    "relation",
                    serde_json::json!({ "targetDatabaseId": npcs }),
                ),
                ("Где", "game_link", serde_json::json!({})),
            ],
        );
        let quest_props: Vec<String> = fake.databases[&quests]
            .0
            .iter()
            .map(|p| p.id.clone())
            .collect();
        let widow = fake.records(&npcs)[0].page.id.clone();
        let mut props = serde_json::Map::new();
        props.insert(quest_props[0].clone(), serde_json::json!([widow]));
        props.insert(
            quest_props[1].clone(),
            serde_json::json!([{"kind": GAME[0].0, "id": GAME[0].1}]),
        );
        fake.add_record(&quests, "Пропавший бочонок", props);
        fake.set_tags(&world, &["Побережье", "Локация"]);
        fake.set_tags(&city, &["Мирта", "Локация"]);
        fake.set_tags(&tavern, &["Мирта", "Локация", "Таверна"]);
        fake.save_template(&tavern, "Заведение");
        fake
    }

    fn add(&mut self, parent: Option<&str>, title: &str, icon: &str, blocks: Vec<Node>) -> String {
        self.add_json(parent, title, icon, doc::to_json(&blocks))
    }

    fn add_json(
        &mut self,
        parent: Option<&str>,
        title: &str,
        icon: &str,
        content: serde_json::Value,
    ) -> String {
        let id = self.id("PAGE");
        let position = self
            .live()
            .filter(|s| s.page.parent_id.as_deref() == parent)
            .count() as i64;
        self.pages.push(Stored {
            page: Page {
                id: id.clone(),
                campaign_id: self.campaign_id.clone(),
                parent_id: parent.map(str::to_owned),
                kind: "page".into(),
                is_record: false,
                title: title.into(),
                icon: icon.into(),
                cover_asset_id: None,
                content,
                tags: Vec::new(),
                refs: Default::default(),
                path: Vec::new(),
                props: None,
                version: 1,
                updated_at: now(),
            },
            position,
            deleted_at: None,
        });
        id
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        // Shaped like a ULID: 26 characters of its alphabet.
        format!("{prefix:A<7}{:019}", self.next)
    }

    /// Names a page's tags; new names make tags.
    fn set_tags(&mut self, page_id: &str, names: &[&str]) -> Vec<Tag> {
        let mut tags: Vec<Tag> = Vec::new();
        for name in names {
            let name = name.trim();
            let key = name.to_lowercase();
            if tags.iter().any(|t| t.name.to_lowercase() == key) {
                continue;
            }
            let tag = match self.tags.iter().find(|t| t.name.to_lowercase() == key) {
                Some(t) => t.clone(),
                None => {
                    let t = Tag {
                        id: self.id("TAG"),
                        name: name.to_owned(),
                    };
                    self.tags.push(t.clone());
                    t
                }
            };
            tags.push(tag);
        }
        tags.sort_by_key(|t| t.name.to_lowercase());
        if let Some(s) = self.find(page_id) {
            s.page.tags = tags.clone();
        }
        tags
    }

    fn save_template(&mut self, page_id: &str, name: &str) {
        let Some(s) = self.live().find(|s| s.page.id == page_id) else {
            return;
        };
        let (icon, content) = (s.page.icon.clone(), s.page.content.clone());
        let t = Template {
            id: self.id("TPL"),
            name: name.to_owned(),
            icon,
        };
        self.templates.push((t, content));
    }

    fn tag_counts(&self) -> Vec<TagCount> {
        let mut out: Vec<TagCount> = self
            .tags
            .iter()
            .map(|t| TagCount {
                id: t.id.clone(),
                name: t.name.clone(),
                page_count: self
                    .live()
                    .filter(|s| s.page.tags.iter().any(|p| p.id == t.id))
                    .count() as i64,
            })
            .collect();
        out.sort_by_key(|t| t.name.to_lowercase());
        out
    }

    fn live(&self) -> impl Iterator<Item = &Stored> {
        self.pages.iter().filter(|s| s.deleted_at.is_none())
    }

    fn find(&mut self, id: &str) -> Option<&mut Stored> {
        self.pages.iter_mut().find(|s| s.page.id == id)
    }

    fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_owned()];
        let mut i = 0;
        while i < out.len() {
            let p = out[i].clone();
            out.extend(
                self.pages
                    .iter()
                    .filter(|s| s.page.parent_id.as_deref() == Some(p.as_str()))
                    .map(|s| s.page.id.clone()),
            );
            i += 1;
        }
        out
    }

    fn path(&self, page: &Page) -> Vec<PageRef> {
        let mut out = Vec::new();
        let mut parent = page.parent_id.clone();
        while let Some(p) = parent {
            let Some(s) = self.pages.iter().find(|s| s.page.id == p) else {
                break;
            };
            out.insert(
                0,
                PageRef {
                    id: s.page.id.clone(),
                    title: s.page.title.clone(),
                    icon: s.page.icon.clone(),
                },
            );
            parent = s.page.parent_id.clone();
        }
        out
    }

    fn loaded(&self) -> Reply {
        // Records are not in the tree; their database counts them.
        let tree = self
            .live()
            .filter(|s| !s.page.is_record)
            .map(|s| TreeNode {
                id: s.page.id.clone(),
                parent_id: s.page.parent_id.clone(),
                kind: s.page.kind.clone(),
                title: s.page.title.clone(),
                icon: s.page.icon.clone(),
                position: s.position,
                record_count: self.records(&s.page.id).len() as i64,
            })
            .collect();
        // Deleted tops: a page whose parent is not deleted with it.
        let trash = self
            .pages
            .iter()
            .filter(|s| {
                s.deleted_at.is_some()
                    && !s.page.parent_id.as_ref().is_some_and(|p| {
                        self.pages
                            .iter()
                            .any(|o| o.page.id == *p && o.deleted_at == s.deleted_at)
                    })
            })
            .map(|s| {
                let deleted = s.deleted_at.unwrap_or_default();
                TrashItem {
                    id: s.page.id.clone(),
                    title: s.page.title.clone(),
                    icon: s.page.icon.clone(),
                    kind: s.page.kind.clone(),
                    deleted_at: deleted,
                    purge_at: deleted + 30 * 86_400_000,
                    page_count: self.subtree(&s.page.id).len() as i64,
                }
            })
            .collect();
        let mut templates: Vec<Template> = self.templates.iter().map(|(t, _)| t.clone()).collect();
        templates.sort_by_key(|t| t.name.to_lowercase());
        Reply::Loaded {
            campaign_id: self.campaign_id.clone(),
            tree,
            trash,
            tags: self.tag_counts(),
            templates,
        }
    }

    /// The current names of what a page mentions: pages by their titles;
    /// the preview's other objects as they were written.
    fn refs(&self, id: &str) -> std::collections::HashMap<String, RefInfo> {
        let mut out = std::collections::HashMap::new();
        let Some(s) = self.pages.iter().find(|s| s.page.id == id) else {
            return out;
        };
        let Ok(mut blocks) = doc::from_json(&s.page.content) else {
            return out;
        };
        doc::each_text(&mut blocks, &mut |t| {
            for piece in inline::parse(t) {
                if let inline::Piece::Mention {
                    kind, id, label, ..
                } = piece
                {
                    let info = if kind == "page" {
                        match self.live().find(|p| p.page.id == id) {
                            Some(p) => RefInfo {
                                label: p.page.title.clone(),
                                exists: true,
                            },
                            None => RefInfo {
                                label: String::new(),
                                exists: false,
                            },
                        }
                    } else {
                        RefInfo {
                            label,
                            exists: true,
                        }
                    };
                    out.insert(format!("{kind}:{id}"), info);
                }
            }
        });
        out
    }

    fn page(&self, id: &str) -> Option<Box<Page>> {
        let s = self.live().find(|s| s.page.id == id)?;
        let mut page = s.page.clone();
        page.refs = self.refs(id);
        page.path = self.path(&page);
        Some(Box::new(page))
    }

    fn records(&self, db: &str) -> Vec<&Stored> {
        let mut out: Vec<&Stored> = self
            .live()
            .filter(|s| s.page.is_record && s.page.parent_id.as_deref() == Some(db))
            .collect();
        out.sort_by_key(|s| s.position);
        out
    }

    fn database(&self, id: &str) -> Reply {
        let Some((properties, views)) = self.databases.get(id) else {
            return Reply::Missing {
                page_id: id.to_owned(),
            };
        };
        let records: Vec<db::Record> = self
            .records(id)
            .into_iter()
            .map(|s| db::Record {
                id: s.page.id.clone(),
                title: s.page.title.clone(),
                icon: s.page.icon.clone(),
                props: s.page.props.clone().unwrap_or_default(),
                tags: s.page.tags.clone(),
                created_at: s.page.updated_at,
                updated_at: s.page.updated_at,
            })
            .collect();
        Reply::Database {
            page_id: id.to_owned(),
            db: Box::new(Database {
                properties: properties.clone(),
                views: views.clone(),
                refs: self.link_names(&records, properties),
                records,
            }),
        }
    }

    /// What the records' relations and game links are called.
    fn link_names(
        &self,
        records: &[db::Record],
        properties: &[Property],
    ) -> std::collections::HashMap<String, RefInfo> {
        let mut out = std::collections::HashMap::new();
        for r in records {
            for p in properties {
                let Some(list) = r.props.get(&p.id).and_then(|v| v.as_array()) else {
                    continue;
                };
                for v in list {
                    let (kind, id) = match p.kind.as_str() {
                        "relation" => ("page", v.as_str().unwrap_or_default()),
                        "game_link" => (
                            v["kind"].as_str().unwrap_or_default(),
                            v["id"].as_str().unwrap_or_default(),
                        ),
                        _ => continue,
                    };
                    let label = if kind == "page" {
                        self.live()
                            .find(|s| s.page.id == id)
                            .map(|s| s.page.title.clone())
                    } else {
                        GAME.iter().find(|g| g.1 == id).map(|g| g.2.to_owned())
                    };
                    out.insert(
                        format!("{kind}:{id}"),
                        RefInfo {
                            exists: label.is_some(),
                            label: label.unwrap_or_default(),
                        },
                    );
                }
            }
        }
        out
    }

    /// A database page with a table view and these properties.
    fn add_database(
        &mut self,
        parent: Option<&str>,
        title: &str,
        properties: Vec<(&str, &str, serde_json::Value)>,
    ) -> String {
        let id = self.add_json(parent, title, "🗃", doc::to_json(&doc::empty()));
        if let Some(s) = self.find(&id) {
            s.page.kind = "database".into();
        }
        let props: Vec<Property> = properties
            .into_iter()
            .map(|(name, kind, options)| Property {
                id: self.id("PROP"),
                name: name.into(),
                kind: kind.into(),
                position: 0,
                options,
            })
            .collect();
        let visible: Vec<&String> = props.iter().map(|p: &Property| &p.id).collect();
        let view = View {
            id: self.id("VIEW"),
            name: "Таблица".into(),
            kind: "table".into(),
            position: 0,
            config: serde_json::json!({
                "filters": [], "sorts": [], "visible": visible, "widths": {}
            }),
        };
        self.databases.insert(id.clone(), (props, vec![view]));
        id
    }

    fn add_record(
        &mut self,
        db: &str,
        title: &str,
        props: serde_json::Map<String, serde_json::Value>,
    ) -> String {
        let id = self.add_json(Some(db), title, "", doc::to_json(&doc::empty()));
        if let Some(s) = self.find(&id) {
            s.page.is_record = true;
            s.page.props = Some(props);
        }
        id
    }

    /// New select variants get ids, as the server gives them.
    fn with_ids(&mut self, mut options: serde_json::Value) -> serde_json::Value {
        if let Some(list) = options["options"].as_array_mut() {
            for o in list {
                if o.get("id").is_none() {
                    self.next += 1;
                    o["id"] = serde_json::json!(format!("VAR{:023}", self.next));
                }
            }
        }
        options
    }

    /// Siblings of a parent in order, but `skip`.
    fn siblings(&self, parent: Option<&str>, skip: &str) -> Vec<String> {
        let mut out: Vec<(i64, String)> = self
            .live()
            .filter(|s| s.page.parent_id.as_deref() == parent && s.page.id != skip)
            .map(|s| (s.position, s.page.id.clone()))
            .collect();
        out.sort();
        out.into_iter().map(|(_, id)| id).collect()
    }

    fn renumber(&mut self, order: &[String]) {
        for (i, id) in order.iter().enumerate() {
            if let Some(s) = self.find(id) {
                s.position = i as i64;
            }
        }
    }

    pub fn answer(&mut self, call: Call) -> Vec<Reply> {
        match call {
            Call::Load { .. } => vec![self.loaded()],
            Call::Open { page_id } => match self.page(&page_id) {
                Some(p) => vec![Reply::Opened(p)],
                None => vec![Reply::Missing { page_id }],
            },
            Call::Create {
                parent_id,
                start: Start::Database,
                ..
            } => {
                let id = self.add_database(parent_id.as_deref(), "", Vec::new());
                let page = self.page(&id).expect("just made");
                vec![Reply::Created(page), self.loaded()]
            }
            Call::Database { page_id } => vec![self.database(&page_id)],
            Call::AddProperty {
                page_id,
                name,
                kind,
                options,
            } => {
                let options = match (kind.as_str(), options) {
                    (_, Some(o)) => self.with_ids(o),
                    ("number", None) => serde_json::json!({"format": "decimal"}),
                    ("select" | "multi_select", None) => serde_json::json!({"options": []}),
                    _ => serde_json::json!({}),
                };
                let id = self.id("PROP");
                if let Some((props, views)) = self.databases.get_mut(&page_id) {
                    for v in views.iter_mut() {
                        if let Some(list) = v.config["visible"].as_array_mut() {
                            list.push(serde_json::json!(id));
                        }
                    }
                    props.push(Property {
                        id,
                        name,
                        kind,
                        position: props.len() as i64,
                        options,
                    });
                }
                vec![self.database(&page_id)]
            }
            Call::PatchProperty {
                page_id,
                property_id,
                name,
                options,
                position,
            } => {
                let options = options.map(|o| self.with_ids(o));
                if let Some((props, _)) = self.databases.get_mut(&page_id)
                    && let Some(i) = props.iter().position(|p| p.id == property_id)
                {
                    if let Some(n) = name {
                        props[i].name = n;
                    }
                    if let Some(o) = options {
                        props[i].options = o;
                    }
                    if let Some(to) = position {
                        let p = props.remove(i);
                        props.insert(to.min(props.len()), p);
                    }
                }
                vec![self.database(&page_id)]
            }
            Call::DeleteProperty {
                page_id,
                property_id,
            } => {
                if let Some((props, views)) = self.databases.get_mut(&page_id) {
                    props.retain(|p| p.id != property_id);
                    for v in views.iter_mut() {
                        if let Some(list) = v.config["visible"].as_array_mut() {
                            list.retain(|x| x.as_str() != Some(property_id.as_str()));
                        }
                    }
                }
                for s in &mut self.pages {
                    if let Some(p) = &mut s.page.props {
                        p.remove(&property_id);
                    }
                }
                vec![self.database(&page_id)]
            }
            Call::AddView {
                page_id,
                name,
                kind,
            } => {
                let id = self.id("VIEW");
                if let Some((props, views)) = self.databases.get_mut(&page_id) {
                    let visible: Vec<&str> = props.iter().map(|p| p.id.as_str()).collect();
                    views.push(View {
                        id,
                        name,
                        kind,
                        position: views.len() as i64,
                        config: serde_json::json!({
                            "filters": [], "sorts": [], "visible": visible, "widths": {}
                        }),
                    });
                }
                vec![self.database(&page_id)]
            }
            Call::PatchView {
                page_id,
                view_id,
                name,
                config,
                ..
            } => {
                if let Some((_, views)) = self.databases.get_mut(&page_id)
                    && let Some(v) = views.iter_mut().find(|v| v.id == view_id)
                {
                    if let Some(n) = name {
                        v.name = n;
                    }
                    if let Some(c) = config {
                        v.config = c;
                    }
                }
                Vec::new()
            }
            Call::DeleteView { page_id, view_id } => {
                if let Some((_, views)) = self.databases.get_mut(&page_id)
                    && views.len() > 1
                {
                    views.retain(|v| v.id != view_id);
                }
                vec![self.database(&page_id)]
            }
            Call::CreateRecord { page_id, .. } => {
                self.add_record(&page_id, "", serde_json::Map::new());
                vec![self.database(&page_id), self.loaded()]
            }
            Call::SetProps {
                page_id,
                record_id,
                props,
            } => {
                let Some(s) = self.find(&record_id) else {
                    return vec![Reply::Missing { page_id: record_id }];
                };
                let stored = s.page.props.get_or_insert_with(Default::default);
                for (k, v) in props.as_object().cloned().unwrap_or_default() {
                    db::set(stored, &k, (!v.is_null()).then_some(v));
                }
                let props = stored.clone();
                vec![Reply::Props {
                    page_id,
                    record_id,
                    props,
                }]
            }
            Call::Create {
                parent_id, start, ..
            } => {
                let (icon, content) = match start {
                    Start::Database => unreachable!("answered above"),
                    Start::Blank => (String::new(), doc::to_json(&doc::empty())),
                    Start::Content { icon, content } => (icon, content),
                    Start::Template(id) => match self.templates.iter().find(|(t, _)| t.id == id) {
                        Some((t, c)) => (t.icon.clone(), c.clone()),
                        None => {
                            return vec![Reply::Failed {
                                code: "not_found".into(),
                                page_id: None,
                            }];
                        }
                    },
                };
                let id = self.add_json(parent_id.as_deref(), "", &icon, content);
                let page = self.page(&id).expect("just made");
                vec![Reply::Created(page), self.loaded()]
            }
            Call::Save { page_id, save } => {
                let Some(s) = self.find(&page_id) else {
                    return vec![Reply::Missing { page_id }];
                };
                if s.page.version != save.version && !save.force {
                    return vec![Reply::Conflict { page_id }];
                }
                s.page.version += 1;
                s.page.title = save.title;
                s.page.icon = save.icon;
                s.page.content = save.content;
                let version = s.page.version;
                let refs = self.refs(&page_id);
                vec![Reply::Saved {
                    page_id,
                    version,
                    refs,
                }]
            }
            Call::Move {
                page_id,
                parent_id,
                index,
                ..
            } => {
                let mut order = self.siblings(parent_id.as_deref(), &page_id);
                if let Some(s) = self.find(&page_id) {
                    s.page.parent_id = parent_id;
                }
                order.insert(index.min(order.len()), page_id);
                self.renumber(&order);
                vec![self.loaded()]
            }
            Call::Delete { page_id, .. } => {
                let at = now();
                for id in self.subtree(&page_id) {
                    if let Some(s) = self.find(&id)
                        && s.deleted_at.is_none()
                    {
                        s.deleted_at = Some(at);
                    }
                }
                vec![self.loaded()]
            }
            Call::Restore { id, .. } => {
                let at = self.find(&id).and_then(|s| s.deleted_at);
                for sub in self.subtree(&id) {
                    if let Some(s) = self.find(&sub)
                        && s.deleted_at == at
                    {
                        s.deleted_at = None;
                    }
                }
                vec![self.loaded()]
            }
            Call::Purge { id, .. } => {
                let gone = self.subtree(&id);
                self.pages.retain(|s| !gone.contains(&s.page.id));
                vec![self.loaded()]
            }
            Call::EmptyTrash { .. } => {
                self.pages.retain(|s| s.deleted_at.is_none());
                vec![self.loaded()]
            }
            Call::Search {
                query, tag_id, seq, ..
            } => {
                let q = query.to_lowercase();
                let hits = self
                    .live()
                    .filter(|s| {
                        tag_id
                            .as_ref()
                            .is_none_or(|t| s.page.tags.iter().any(|p| p.id == *t))
                    })
                    .filter_map(|s| {
                        let text = doc::from_json(&s.page.content)
                            .map(|b| doc::plain_text(&b))
                            .unwrap_or_default();
                        let in_title = s.page.title.to_lowercase().contains(&q);
                        let at = (!q.is_empty())
                            .then(|| text.to_lowercase().find(&q))
                            .flatten();
                        (in_title || at.is_some()).then(|| Hit {
                            id: s.page.id.clone(),
                            title: s.page.title.clone(),
                            icon: s.page.icon.clone(),
                            kind: s.page.kind.clone(),
                            path: self.path(&s.page).into_iter().map(|r| r.title).collect(),
                            snippet: if q.is_empty() {
                                Vec::new()
                            } else {
                                snippet(&text, &q)
                            },
                        })
                    })
                    .collect();
                vec![Reply::Found {
                    campaign_id: self.campaign_id.clone(),
                    seq,
                    hits,
                }]
            }
            Call::Mentions { query, seq, .. } => {
                let q = query.to_lowercase();
                let game = GAME
                    .iter()
                    .filter(|g| g.2.to_lowercase().contains(&q))
                    .map(|g| MentionHit {
                        kind: g.0.into(),
                        id: g.1.into(),
                        label: g.2.into(),
                        detail: g.3.into(),
                    });
                let hits = self
                    .live()
                    .filter(|s| s.page.title.to_lowercase().contains(&q))
                    .take(20)
                    .map(|s| MentionHit {
                        kind: "page".into(),
                        id: s.page.id.clone(),
                        label: s.page.title.clone(),
                        detail: self
                            .path(&s.page)
                            .into_iter()
                            .map(|r| r.title)
                            .collect::<Vec<_>>()
                            .join(" / "),
                    })
                    .chain(game)
                    .take(20)
                    .collect();
                vec![Reply::MentionsFound { seq, hits }]
            }
            Call::Backlinks { page_id } => {
                let needle = format!("(page:{page_id})");
                let mut pages: Vec<PageRef> = self
                    .live()
                    .filter(|s| {
                        s.page.id != page_id && s.page.content.to_string().contains(&needle)
                    })
                    .map(|s| PageRef {
                        id: s.page.id.clone(),
                        title: s.page.title.clone(),
                        icon: s.page.icon.clone(),
                    })
                    .collect();
                // Stored content is JSON: a mention is its own node there.
                let attr = format!("\"id\":\"{page_id}\"");
                pages.extend(
                    self.live()
                        .filter(|s| {
                            s.page.id != page_id
                                && s.page.content.to_string().contains(&attr)
                                && !pages.iter().any(|p| p.id == s.page.id)
                        })
                        .map(|s| PageRef {
                            id: s.page.id.clone(),
                            title: s.page.title.clone(),
                            icon: s.page.icon.clone(),
                        })
                        .collect::<Vec<_>>(),
                );
                pages.sort_by_key(|p| p.title.to_lowercase());
                vec![Reply::Backlinks { page_id, pages }]
            }
            Call::SetTags { page_id, names, .. } => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let tags = self.set_tags(&page_id, &names);
                vec![Reply::Tagged { page_id, tags }, self.loaded()]
            }
            Call::RenameTag {
                tag_id,
                name,
                merge,
                ..
            } => {
                let key = name.trim().to_lowercase();
                let other = self
                    .tags
                    .iter()
                    .find(|t| t.id != tag_id && t.name.to_lowercase() == key)
                    .cloned();
                match other {
                    Some(_) if !merge => return vec![Reply::TagTaken { tag_id, name }],
                    Some(into) => {
                        for s in &mut self.pages {
                            let had = s.page.tags.iter().any(|t| t.id == tag_id);
                            s.page.tags.retain(|t| t.id != tag_id);
                            if had && !s.page.tags.iter().any(|t| t.id == into.id) {
                                s.page.tags.push(into.clone());
                            }
                        }
                        self.tags.retain(|t| t.id != tag_id);
                    }
                    None => {
                        for t in &mut self.tags {
                            if t.id == tag_id {
                                t.name = name.trim().to_owned();
                            }
                        }
                        for s in &mut self.pages {
                            for t in &mut s.page.tags {
                                if t.id == tag_id {
                                    t.name = name.trim().to_owned();
                                }
                            }
                        }
                    }
                }
                vec![self.loaded()]
            }
            Call::DeleteTag { tag_id, .. } => {
                self.tags.retain(|t| t.id != tag_id);
                for s in &mut self.pages {
                    s.page.tags.retain(|t| t.id != tag_id);
                }
                vec![self.loaded()]
            }
            Call::SaveTemplate { page_id, name, .. } => {
                self.save_template(&page_id, &name);
                vec![self.loaded()]
            }
            Call::RenameTemplate {
                template_id, name, ..
            } => {
                for (t, _) in &mut self.templates {
                    if t.id == template_id {
                        t.name = name.clone();
                    }
                }
                vec![self.loaded()]
            }
            Call::DeleteTemplate { template_id, .. } => {
                self.templates.retain(|(t, _)| t.id != template_id);
                vec![self.loaded()]
            }
        }
    }
}

/// The line of `text` that holds `q`, with `q` marked.
fn snippet(text: &str, q: &str) -> Vec<Segment> {
    let lower = text.to_lowercase();
    let Some(line) = lower.lines().position(|l| l.contains(q)) else {
        return Vec::new();
    };
    let original = text.lines().nth(line).unwrap_or_default();
    let low = original.to_lowercase();
    // Lowercasing keeps byte lengths for the scripts used here.
    match low.find(q).filter(|_| low.len() == original.len()) {
        Some(at) => vec![
            Segment {
                text: original[..at].to_owned(),
                matched: false,
            },
            Segment {
                text: original[at..at + q.len()].to_owned(),
                matched: true,
            },
            Segment {
                text: original[at + q.len()..].to_owned(),
                matched: false,
            },
        ],
        None => vec![Segment {
            text: original.to_owned(),
            matched: false,
        }],
    }
}

/// The content of a page as stored, for tests.
#[cfg(test)]
pub fn content_of(fake: &Fake, id: &str) -> Option<serde_json::Value> {
    fake.pages
        .iter()
        .find(|s| s.page.id == id)
        .map(|s| s.page.content.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn databases_behave_as_on_the_server() {
        let mut fake = Fake::new("c");
        crate::wiki::db::script("c", |call| fake.answer(call));
    }
    use crate::wiki::state::Wiki;

    /// Runs the wiki's calls against the fake until none are left.
    fn settle(wiki: &mut Wiki, fake: &mut Fake) {
        loop {
            let calls = wiki.take_calls();
            if calls.is_empty() {
                break;
            }
            for c in calls {
                for r in fake.answer(c) {
                    wiki.apply(r);
                }
            }
        }
    }

    #[test]
    fn a_page_is_written_saved_and_found() {
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.children(None).len(), 3);
        wiki.create(None, Start::Blank);
        settle(&mut wiki, &mut fake);
        let id = wiki.take_opened().pop().unwrap();
        let p = wiki.pages.get_mut(&id).unwrap();
        p.title = "Маяк".into();
        p.blocks = vec![Node::new(Block::Paragraph(
            "Огонь горит **зелёным**".into(),
        ))];
        wiki.edited(&id);
        wiki.tick(true);
        settle(&mut wiki, &mut fake);
        assert!(wiki.all_saved());
        let stored = doc::from_json(&content_of(&fake, &id).unwrap()).unwrap();
        assert_eq!(stored, wiki.pages[&id].blocks);
        wiki.search.query = "зелён".into();
        wiki.typed();
        wiki.search.shown.clear();
        // Past the pause.
        std::thread::sleep(crate::wiki::state::SEARCH_DELAY);
        wiki.tick(false);
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.search.hits.len(), 1);
        assert!(wiki.search.hits[0].snippet.iter().any(|s| s.matched));
    }

    #[test]
    fn deleted_pages_go_to_the_trash_and_back() {
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        let world = wiki.children(None)[0].id.clone();
        assert_eq!(wiki.subtree(&world).len(), 3);
        wiki.delete(&world);
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.children(None).len(), 2);
        assert_eq!(wiki.trash.len(), 1);
        assert_eq!(wiki.trash[0].page_count, 3);
        wiki.restore(&world);
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.subtree(&world).len(), 3);
        assert!(wiki.trash.is_empty());
    }

    #[test]
    fn pages_move_among_siblings_and_levels() {
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        let roots: Vec<String> = wiki.children(None).iter().map(|n| n.id.clone()).collect();
        wiki.move_page(&roots[2], None, 0);
        settle(&mut wiki, &mut fake);
        let now: Vec<String> = wiki.children(None).iter().map(|n| n.id.clone()).collect();
        assert_eq!(now, [roots[2].clone(), roots[0].clone(), roots[1].clone()]);
        wiki.move_page(&roots[1], Some(&roots[0]), 9);
        settle(&mut wiki, &mut fake);
        let under = wiki.children(Some(&roots[0]));
        assert_eq!(under.last().unwrap().id, roots[1]);
    }

    fn searched(wiki: &mut Wiki, fake: &mut Fake, query: &str) -> Vec<String> {
        wiki.search.query = query.into();
        wiki.typed();
        std::thread::sleep(crate::wiki::state::SEARCH_DELAY);
        wiki.tick(false);
        settle(wiki, fake);
        wiki.search.hits.iter().map(|h| h.title.clone()).collect()
    }

    #[test]
    fn tags_are_added_found_renamed_and_merged() {
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.tags.len(), 4);
        let quests = wiki.children(None)[2].id.clone();
        wiki.open(&quests);
        settle(&mut wiki, &mut fake);
        // A known name keeps its spelling; the same name twice is one tag.
        assert!(wiki.add_tag(&quests, "мирта"));
        assert!(!wiki.add_tag(&quests, "МИРТА "));
        assert!(wiki.add_tag(&quests, "Сюжет"));
        settle(&mut wiki, &mut fake);
        let names: Vec<&str> = wiki.pages[&quests]
            .tags
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, ["Мирта", "Сюжет"]);
        assert!(wiki.pages[&quests].tags.iter().all(|t| !t.id.is_empty()));
        assert_eq!(wiki.tags.len(), 5);
        assert_eq!(wiki.tag_hints(&quests, "т"), ["Таверна"]);

        // `#tag` finds the pages with it, with words or without.
        let mut found = searched(&mut wiki, &mut fake, "#мирта");
        found.sort();
        assert_eq!(found, ["Город Мирта", "Квесты", "Таверна «Пьяный гусь»"]);
        assert_eq!(
            searched(&mut wiki, &mut fake, "#Мирта гусь"),
            ["Таверна «Пьяный гусь»"]
        );
        assert!(searched(&mut wiki, &mut fake, "#нет-такого").is_empty());

        // Renaming onto a taken name asks first, then merges.
        let story = wiki
            .tags
            .iter()
            .find(|t| t.name == "Сюжет")
            .unwrap()
            .id
            .clone();
        wiki.rename_tag(&story, "локация", false);
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.tag_taken, Some((story.clone(), "локация".to_owned())));
        wiki.rename_tag(&story, "локация", true);
        settle(&mut wiki, &mut fake);
        assert!(wiki.tag_taken.is_none());
        let place = wiki.tags.iter().find(|t| t.name == "Локация").unwrap();
        assert_eq!(place.page_count, 4);
        assert_eq!(wiki.tags.len(), 4);

        // Deleting takes it off the open page too.
        let id = place.id.clone();
        wiki.delete_tag(&id);
        settle(&mut wiki, &mut fake);
        let names: Vec<&str> = wiki.pages[&quests]
            .tags
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, ["Мирта"]);
        assert_eq!(wiki.tags.len(), 3);
    }

    #[test]
    fn pages_are_made_from_templates() {
        use crate::i18n::Lang;
        use crate::wiki::templates::Builtin;
        let mut fake = Fake::new("c");
        let mut wiki = Wiki::new("c");
        wiki.ensure_loaded();
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.templates.len(), 1);

        // A built-in one.
        let blocks = Builtin::Npc.blocks(Lang::Ru);
        wiki.create(
            None,
            Start::Content {
                icon: Builtin::Npc.icon().into(),
                content: doc::to_json(&blocks),
            },
        );
        settle(&mut wiki, &mut fake);
        let npc = wiki.take_opened().pop().unwrap();
        assert_eq!(wiki.pages[&npc].icon, "🧑");
        assert_eq!(wiki.pages[&npc].blocks, blocks);

        // One of the GM's, saved from a page with its unsaved edits.
        let p = wiki.pages.get_mut(&npc).unwrap();
        p.title = "Трактирщик".into();
        p.blocks = vec![Node::new(Block::Paragraph("Шрам над бровью".into()))];
        wiki.edited(&npc);
        wiki.save_template(&npc, "Без названия");
        settle(&mut wiki, &mut fake);
        assert!(wiki.all_saved());
        let t = wiki
            .templates
            .iter()
            .find(|t| t.name == "Трактирщик")
            .unwrap()
            .clone();
        assert_eq!(t.icon, "🧑");
        wiki.create(None, Start::Template(t.id.clone()));
        settle(&mut wiki, &mut fake);
        let copy = wiki.take_opened().pop().unwrap();
        assert_eq!(wiki.pages[&copy].title, "");
        assert_eq!(
            doc::plain_text(&wiki.pages[&copy].blocks),
            "Шрам над бровью"
        );

        wiki.rename_template(&t.id, "Хозяин");
        settle(&mut wiki, &mut fake);
        assert!(wiki.templates.iter().any(|x| x.name == "Хозяин"));
        wiki.delete_template(&t.id);
        settle(&mut wiki, &mut fake);
        assert_eq!(wiki.templates.len(), 1);
    }
}
