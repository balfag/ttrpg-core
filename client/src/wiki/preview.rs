//! A wiki in memory for `--preview`: it answers the calls the server would,
//! with sample pages, so the screens can be seen and tried without a server.

use super::doc::{self, Block, Item, ListKind, Node};
use super::net::{Call, Hit, Page, PageRef, Reply, Segment, TrashItem, TreeNode};

struct Stored {
    page: Page,
    position: i64,
    deleted_at: Option<i64>,
}

pub struct Fake {
    campaign_id: String,
    pages: Vec<Stored>,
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
        fake.add(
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
        fake.add(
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
        fake
    }

    fn add(&mut self, parent: Option<&str>, title: &str, icon: &str, blocks: Vec<Node>) -> String {
        self.next += 1;
        // Shaped like a ULID: 26 characters.
        let id = format!("PREVIEW{:019}", self.next);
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
                content: doc::to_json(&blocks),
                path: Vec::new(),
                version: 1,
                updated_at: now(),
            },
            position,
            deleted_at: None,
        });
        id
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
        Reply::Loaded {
            campaign_id: self.campaign_id.clone(),
            tree,
            trash,
        }
    }

    fn page(&self, id: &str) -> Option<Box<Page>> {
        let s = self.live().find(|s| s.page.id == id)?;
        let mut page = s.page.clone();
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
            Call::Create { parent_id, .. } => {
                let id = self.add(parent_id.as_deref(), "", "", doc::empty());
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
                vec![Reply::Saved { page_id, version }]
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
            Call::Search { query, seq, .. } => {
                let q = query.to_lowercase();
                let hits = self
                    .live()
                    .filter_map(|s| {
                        let text = doc::from_json(&s.page.content)
                            .map(|b| doc::plain_text(&b))
                            .unwrap_or_default();
                        let in_title = s.page.title.to_lowercase().contains(&q);
                        let at = text.to_lowercase().find(&q);
                        (in_title || at.is_some()).then(|| Hit {
                            id: s.page.id.clone(),
                            title: s.page.title.clone(),
                            icon: s.page.icon.clone(),
                            kind: s.page.kind.clone(),
                            path: self.path(&s.page).into_iter().map(|r| r.title).collect(),
                            snippet: snippet(&text, &q),
                        })
                    })
                    .collect();
                vec![Reply::Found {
                    campaign_id: self.campaign_id.clone(),
                    seq,
                    hits,
                }]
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
        wiki.create(None);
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
}
