//! A wiki in memory for `--preview`: it answers the calls the server would,
//! with sample pages, so the screens can be seen and tried without a server.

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

pub struct Fake {
    campaign_id: String,
    pages: Vec<Stored>,
    tags: Vec<Tag>,
    templates: Vec<(Template, serde_json::Value)>,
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
        fake.add(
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
        let tree = self
            .live()
            .map(|s| TreeNode {
                id: s.page.id.clone(),
                parent_id: s.page.parent_id.clone(),
                kind: s.page.kind.clone(),
                title: s.page.title.clone(),
                icon: s.page.icon.clone(),
                position: s.position,
                record_count: 0,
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
                parent_id, start, ..
            } => {
                let (icon, content) = match start {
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
