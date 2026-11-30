//! The page templates every wiki has (docs/systems/gm-wiki.md, "Шаблоны
//! страниц"). They live in the client and are written in the GM's language
//! when a page is made from one.

use super::doc::{Block, Item, ListKind, Node};
use crate::i18n::{Key, Lang, tr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Session,
    Npc,
    Location,
    Quest,
}

/// What goes under a heading.
enum Body {
    Text,
    Bullets,
    Tasks,
    /// Read aloud to the players.
    Quote,
    /// Only for the GM.
    Secret,
}

impl Builtin {
    pub const ALL: [Builtin; 4] = [
        Builtin::Session,
        Builtin::Npc,
        Builtin::Location,
        Builtin::Quest,
    ];

    pub fn name(self) -> Key {
        match self {
            Builtin::Session => Key::TplSession,
            Builtin::Npc => Key::TplNpc,
            Builtin::Location => Key::TplLocation,
            Builtin::Quest => Key::TplQuest,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Builtin::Session => "📅",
            Builtin::Npc => "🧑",
            Builtin::Location => "📍",
            Builtin::Quest => "📜",
        }
    }

    fn sections(self) -> &'static [(Key, Body)] {
        match self {
            Builtin::Session => &[
                (Key::TplDate, Body::Text),
                (Key::TplWho, Body::Bullets),
                (Key::TplHappened, Body::Text),
                (Key::TplRewards, Body::Bullets),
                (Key::TplHooks, Body::Tasks),
            ],
            Builtin::Npc => &[
                (Key::TplLooks, Body::Text),
                (Key::TplNature, Body::Text),
                (Key::TplMotive, Body::Text),
                (Key::TplKnows, Body::Bullets),
                (Key::TplTies, Body::Bullets),
            ],
            Builtin::Location => &[
                (Key::TplOnEntry, Body::Quote),
                (Key::TplHere, Body::Bullets),
                (Key::TplDwellers, Body::Bullets),
                (Key::TplSecrets, Body::Secret),
            ],
            Builtin::Quest => &[
                (Key::TplGiver, Body::Text),
                (Key::TplGoal, Body::Text),
                (Key::TplReward, Body::Text),
                (Key::TplStages, Body::Tasks),
                (Key::TplComplications, Body::Bullets),
            ],
        }
    }

    /// The page's blocks in `lang`.
    pub fn blocks(self, lang: Lang) -> Vec<Node> {
        let para = || Node::new(Block::Paragraph(String::new()));
        let list = |kind| {
            Node::new(Block::List {
                kind,
                items: vec![Item::new(String::new())],
            })
        };
        let mut out = Vec::new();
        for (key, body) in self.sections() {
            out.push(Node::new(Block::Heading {
                level: 2,
                text: tr(lang, *key).to_owned(),
            }));
            out.push(match body {
                Body::Text => para(),
                Body::Bullets => list(ListKind::Bullet),
                Body::Tasks => list(ListKind::Task),
                Body::Quote => Node::new(Block::Quote(vec![para()])),
                Body::Secret => Node::new(Block::Callout {
                    emoji: "🔒".into(),
                    blocks: vec![para()],
                }),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::doc;

    #[test]
    fn templates_are_valid_pages_in_both_languages() {
        for t in Builtin::ALL {
            for lang in [Lang::Ru, Lang::En] {
                let blocks = t.blocks(lang);
                let json = doc::to_json(&blocks);
                assert_eq!(doc::from_json(&json).unwrap(), blocks);
                assert!(doc::plain_text(&blocks).len() > 10);
            }
        }
        let ru = doc::plain_text(&Builtin::Quest.blocks(Lang::Ru));
        assert!(ru.contains("Заказчик"), "{ru}");
    }
}
