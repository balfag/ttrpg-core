//! The GM's wiki of one campaign as the client holds it: the tree, the open
//! pages with their unsaved edits, search and the trash. It asks for server
//! work through calls the app sends to the backend.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::doc::{self, Node};
use super::inline;
use super::net::{
    Call, Hit, MentionHit, PageRef, RefInfo, Reply, SavePage, Start, Tag, TagCount, Template,
    TrashItem, TreeNode,
};
use crate::i18n::Key;

/// Pause after the last edit before a page is saved.
pub const SAVE_DELAY: Duration = Duration::from_secs(1);
/// Pause after the last keystroke in the search field before it searches.
pub const SEARCH_DELAY: Duration = Duration::from_millis(250);
/// Pause after the last keystroke after `@` before it searches.
pub const MENTION_DELAY: Duration = Duration::from_millis(150);
/// How long a note under the page header stays.
pub const NOTICE_FOR: Duration = Duration::from_secs(4);
/// Longest title the server takes.
pub const MAX_TITLE: usize = 200;
/// Most tags a page carries, and the longest tag name.
pub const MAX_TAGS: usize = 20;
pub const MAX_TAG: usize = 40;
/// Longest template name.
pub const MAX_TEMPLATE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loading {
    Pending,
    Ready,
    /// The page could not be read: the server's error code.
    Broken(String),
}

/// An open page and its edits.
#[derive(Debug, Clone)]
pub struct PageDoc {
    pub id: String,
    pub kind: String,
    /// A record's database, and its values by property id.
    pub database: Option<String>,
    pub props: serde_json::Map<String, serde_json::Value>,
    pub title: String,
    pub icon: String,
    pub cover_asset_id: Option<String>,
    pub path: Vec<PageRef>,
    pub version: i64,
    pub blocks: Vec<Node>,
    /// Saved at once, apart from the content.
    pub tags: Vec<Tag>,
    /// What the page mentions, by "kind:id", as the server last named it.
    pub refs: HashMap<String, RefInfo>,
    /// The pages that mention this one, once asked.
    pub backlinks: Option<Vec<PageRef>>,
    pub loading: Loading,
    /// Edits count up; `saved` is the count the server has.
    rev: u64,
    saved: u64,
    /// The count being saved now.
    in_flight: Option<u64>,
    last_edit: Option<Instant>,
    /// The last save failed: the GM may retry.
    pub save_failed: bool,
    /// Saved elsewhere since it was opened: the GM chooses.
    pub conflict: bool,
}

/// What the page header shows about saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    Saved,
    Saving,
    Unsaved,
}

impl PageDoc {
    fn loading(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            kind: "page".to_owned(),
            database: None,
            props: serde_json::Map::new(),
            title: String::new(),
            icon: String::new(),
            cover_asset_id: None,
            path: Vec::new(),
            version: 0,
            blocks: doc::empty(),
            tags: Vec::new(),
            refs: HashMap::new(),
            backlinks: None,
            loading: Loading::Pending,
            rev: 0,
            saved: 0,
            in_flight: None,
            last_edit: None,
            save_failed: false,
            conflict: false,
        }
    }

    pub fn dirty(&self) -> bool {
        self.rev > self.saved
    }

    pub fn save_state(&self) -> SaveState {
        if self.save_failed || self.conflict {
            SaveState::Unsaved
        } else if self.in_flight.is_some() || self.dirty() {
            SaveState::Saving
        } else {
            SaveState::Saved
        }
    }
}

/// The search field and its last answer.
#[derive(Debug, Clone, Default)]
pub struct Search {
    pub query: String,
    pub hits: Vec<Hit>,
    /// The query the hits are for.
    pub shown: String,
    seq: u64,
    typed: Option<Instant>,
}

/// The `@` menu's search and its last answer.
#[derive(Debug, Clone, Default)]
pub struct MentionSearch {
    /// The page whose `@` menu asks.
    pub page: Option<String>,
    pub query: String,
    pub hits: Vec<MentionHit>,
    /// The query the hits are for.
    pub shown: Option<String>,
    seq: u64,
    typed: Option<Instant>,
}

/// A mention, a roll or a handout from a page, for the table to act on.
#[derive(Debug, Clone, PartialEq)]
pub enum GameLink {
    /// Blocks of a page to show to players, titled.
    Handout {
        title: String,
        blocks: Vec<crate::wiki::doc::Node>,
    },
    Scene(String),
    Token(String),
    /// `visibility` is `gm`, `public` or `blind`; `label` the page's title.
    Roll {
        formula: String,
        visibility: String,
        label: String,
    },
}

pub struct Wiki {
    pub campaign_id: String,
    pub tree: Vec<TreeNode>,
    pub trash: Vec<TrashItem>,
    /// The campaign's tags by name, and the GM's templates.
    pub tags: Vec<TagCount>,
    pub templates: Vec<Template>,
    pub mention: MentionSearch,
    /// Scenes, tokens and rolls clicked on pages, for the table.
    links: Vec<GameLink>,
    /// A note under the page header, until it is old.
    pub notice: Option<(Key, Instant)>,
    /// A rename hit another tag's name: the GM confirms the merge.
    pub tag_taken: Option<(String, String)>,
    pub loaded: bool,
    loading: bool,
    /// Tree rows shown open.
    pub expanded: HashSet<String>,
    pub pages: HashMap<String, PageDoc>,
    /// Databases by page id: `None` until the server sends one.
    pub databases: HashMap<String, Option<crate::wiki::db::Database>>,
    pub search: Search,
    /// The last failure that is not a page's, as an error code.
    pub error: Option<String>,
    calls: Vec<Call>,
    opened: Vec<String>,
    closed: Vec<String>,
}

impl Wiki {
    pub fn new(campaign_id: &str) -> Self {
        Self {
            campaign_id: campaign_id.to_owned(),
            tree: Vec::new(),
            trash: Vec::new(),
            tags: Vec::new(),
            templates: Vec::new(),
            tag_taken: None,
            mention: MentionSearch::default(),
            links: Vec::new(),
            notice: None,
            loaded: false,
            loading: false,
            expanded: HashSet::new(),
            pages: HashMap::new(),
            databases: HashMap::new(),
            search: Search::default(),
            error: None,
            calls: Vec::new(),
            opened: Vec::new(),
            closed: Vec::new(),
        }
    }

    /// Asks for the tree once; after a failure, once the error is cleared.
    pub fn ensure_loaded(&mut self) {
        if !self.loaded && !self.loading && self.error.is_none() {
            self.loading = true;
            self.calls.push(Call::Load {
                campaign_id: self.campaign_id.clone(),
            });
        }
    }

    /// Calls for the backend.
    pub fn take_calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.calls)
    }

    /// Pages the workspace should show.
    pub fn take_opened(&mut self) -> Vec<String> {
        std::mem::take(&mut self.opened)
    }

    /// Pages the workspace should close: deleted or gone.
    pub fn take_closed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.closed)
    }

    /// The children of a page (the root for `None`) in order.
    pub fn children(&self, parent: Option<&str>) -> Vec<&TreeNode> {
        let mut out: Vec<&TreeNode> = self
            .tree
            .iter()
            .filter(|n| n.parent_id.as_deref() == parent)
            .collect();
        out.sort_by_key(|n| n.position);
        out
    }

    /// A page and everything under it in the tree.
    pub fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_owned()];
        let mut i = 0;
        while i < out.len() {
            let parent = out[i].clone();
            out.extend(
                self.tree
                    .iter()
                    .filter(|n| n.parent_id.as_deref() == Some(parent.as_str()))
                    .map(|n| n.id.clone()),
            );
            i += 1;
        }
        out
    }

    /// The title and icon of a page, from its open copy or the tree.
    pub fn title(&self, id: &str) -> (String, String) {
        if let Some(p) = self.pages.get(id)
            && p.loading == Loading::Ready
        {
            return (p.title.clone(), p.icon.clone());
        }
        self.tree
            .iter()
            .find(|n| n.id == id)
            .map(|n| (n.title.clone(), n.icon.clone()))
            .unwrap_or_default()
    }

    /// Shows a page, loading it the first time.
    pub fn open(&mut self, id: &str) {
        if !self.pages.contains_key(id) {
            self.pages.insert(id.to_owned(), PageDoc::loading(id));
            self.calls.push(Call::Open {
                page_id: id.to_owned(),
            });
            self.calls.push(Call::Backlinks {
                page_id: id.to_owned(),
            });
        }
        // Its parents open in the tree.
        let mut parent = self
            .tree
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.parent_id.clone());
        while let Some(p) = parent {
            parent = self
                .tree
                .iter()
                .find(|n| n.id == p)
                .and_then(|n| n.parent_id.clone());
            self.expanded.insert(p);
        }
        self.opened.push(id.to_owned());
    }

    /// A new page under `parent` (the root for `None`); it opens.
    pub fn create(&mut self, parent: Option<&str>, start: Start) {
        if let Some(p) = parent {
            self.expanded.insert(p.to_owned());
        }
        self.calls.push(Call::Create {
            campaign_id: self.campaign_id.clone(),
            parent_id: parent.map(str::to_owned),
            start,
        });
    }

    /// Asks for a database once it is shown.
    pub fn open_database(&mut self, id: &str) {
        if !self.databases.contains_key(id) {
            self.databases.insert(id.to_owned(), None);
            self.calls.push(Call::Database {
                page_id: id.to_owned(),
            });
        }
    }

    pub fn add_property(
        &mut self,
        db: &str,
        name: &str,
        kind: &str,
        options: Option<serde_json::Value>,
    ) {
        self.calls.push(Call::AddProperty {
            page_id: db.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            options,
        });
    }

    pub fn add_view(&mut self, db: &str, name: &str, kind: &str) {
        self.calls.push(Call::AddView {
            page_id: db.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
        });
    }

    /// Renames a view or changes what it shows; shown at once. Drafts of
    /// filters stay here and are not sent.
    pub fn patch_view(
        &mut self,
        db: &str,
        view_id: &str,
        name: Option<String>,
        config: Option<crate::wiki::db::ViewConfig>,
    ) {
        if let Some(Some(d)) = self.databases.get_mut(db)
            && let Some(v) = d.views.iter_mut().find(|v| v.id == view_id)
        {
            if let Some(n) = &name {
                v.name = n.clone();
            }
            if let Some(c) = &config {
                v.config = serde_json::to_value(c).unwrap_or_default();
            }
        }
        self.calls.push(Call::PatchView {
            page_id: db.to_owned(),
            view_id: view_id.to_owned(),
            name,
            config: config.map(|c| c.to_json()),
            position: None,
        });
    }

    /// Removes a view, but never the last one.
    pub fn delete_view(&mut self, db: &str, view_id: &str) {
        if let Some(Some(d)) = self.databases.get_mut(db) {
            if d.views.len() < 2 {
                return;
            }
            d.views.retain(|v| v.id != view_id);
        }
        self.calls.push(Call::DeleteView {
            page_id: db.to_owned(),
            view_id: view_id.to_owned(),
        });
    }

    /// What a link just picked is called, until the database comes again.
    pub fn name_ref(&mut self, db: &str, key: &str, label: &str) {
        if let Some(Some(d)) = self.databases.get_mut(db) {
            d.refs.insert(
                key.to_owned(),
                crate::wiki::net::RefInfo {
                    label: label.to_owned(),
                    exists: true,
                },
            );
        }
    }

    /// Renames, reconfigures or moves a property; shown at once.
    pub fn patch_property(
        &mut self,
        db: &str,
        property_id: &str,
        name: Option<String>,
        options: Option<serde_json::Value>,
        position: Option<usize>,
    ) {
        if let Some(Some(d)) = self.databases.get_mut(db) {
            if let Some(p) = d.properties.iter_mut().find(|p| p.id == property_id)
                && let Some(n) = &name
            {
                p.name = n.clone();
            }
            if let Some(to) = position
                && let Some(from) = d.properties.iter().position(|p| p.id == property_id)
            {
                let p = d.properties.remove(from);
                d.properties.insert(to.min(d.properties.len()), p);
            }
        }
        self.calls.push(Call::PatchProperty {
            page_id: db.to_owned(),
            property_id: property_id.to_owned(),
            name,
            options,
            position,
        });
    }

    pub fn delete_property(&mut self, db: &str, property_id: &str) {
        if let Some(Some(d)) = self.databases.get_mut(db) {
            d.properties.retain(|p| p.id != property_id);
        }
        self.calls.push(Call::DeleteProperty {
            page_id: db.to_owned(),
            property_id: property_id.to_owned(),
        });
    }

    pub fn add_record(&mut self, db: &str) {
        self.calls.push(Call::CreateRecord {
            campaign_id: self.campaign_id.clone(),
            page_id: db.to_owned(),
        });
    }

    /// A record's value, `None` to clear it; shown at once and saved.
    pub fn set_value(
        &mut self,
        db: &str,
        record_id: &str,
        property_id: &str,
        value: Option<serde_json::Value>,
    ) {
        use crate::wiki::db;
        if let Some(Some(d)) = self.databases.get_mut(db)
            && let Some(r) = d.records.iter_mut().find(|r| r.id == record_id)
        {
            db::set(&mut r.props, property_id, value.clone());
        }
        if let Some(p) = self.pages.get_mut(record_id) {
            db::set(&mut p.props, property_id, value.clone());
        }
        let mut props = serde_json::Map::new();
        props.insert(
            property_id.to_owned(),
            value.unwrap_or(serde_json::Value::Null),
        );
        self.calls.push(Call::SetProps {
            page_id: db.to_owned(),
            record_id: record_id.to_owned(),
            props: serde_json::Value::Object(props),
        });
    }

    /// What was typed after `@` on a page: searched after a pause.
    pub fn ask_mentions(&mut self, page_id: &str, query: &str) {
        let fresh = self.mention.page.as_deref() != Some(page_id);
        if fresh || self.mention.query != query {
            if fresh {
                self.end_mentions(None);
                self.mention.page = Some(page_id.to_owned());
            }
            self.mention.query = query.to_owned();
            self.mention.typed = Some(Instant::now());
            // An answer to an older query is not this one's.
            self.mention.seq += 1;
        }
    }

    /// The `@` menu of a page (any, for `None`) closed: the next one starts
    /// afresh.
    pub fn end_mentions(&mut self, page_id: Option<&str>) {
        if page_id.is_some_and(|p| self.mention.page.as_deref() != Some(p)) {
            return;
        }
        self.mention = MentionSearch {
            seq: self.mention.seq + 1,
            ..Default::default()
        };
    }

    /// A mention clicked on a page: a page opens; a scene or a token goes to
    /// the table.
    pub fn follow(&mut self, kind: &str, id: &str) {
        match kind {
            "page" => {
                if self.tree.iter().any(|n| n.id == id) {
                    self.open(id);
                } else {
                    self.note(Key::WikiMentionGone);
                }
            }
            "scene" => self.links.push(GameLink::Scene(id.to_owned())),
            "token" => self.links.push(GameLink::Token(id.to_owned())),
            _ => {}
        }
    }

    /// A roll clicked on a page, labelled with its title.
    pub fn roll(&mut self, page_id: &str, formula: &str, visibility: &str) {
        let (title, _) = self.title(page_id);
        self.links.push(GameLink::Roll {
            formula: formula.to_owned(),
            visibility: visibility.to_owned(),
            label: title.trim().to_owned(),
        });
    }

    /// Shows blocks of a page, or all of it, to players.
    pub fn handout(&mut self, page_id: &str, blocks: Option<Vec<crate::wiki::doc::Node>>) {
        let Some(p) = self.pages.get(page_id) else {
            return;
        };
        let blocks = blocks.unwrap_or_else(|| p.blocks.clone());
        let (title, _) = self.title(page_id);
        self.links.push(GameLink::Handout {
            title: title.trim().to_owned(),
            blocks,
        });
    }

    /// What pages asked of the table.
    pub fn take_links(&mut self) -> Vec<GameLink> {
        std::mem::take(&mut self.links)
    }

    /// Shows a note under the page header for a while.
    pub fn note(&mut self, key: Key) {
        self.notice = Some((key, Instant::now()));
    }

    /// The note to show now, if it is fresh.
    pub fn notice_now(&self) -> Option<Key> {
        self.notice
            .filter(|(_, at)| at.elapsed() < NOTICE_FOR)
            .map(|(k, _)| k)
    }

    /// Adds a tag to a page; a name it has (in any case) is not added twice.
    /// Whether it was added.
    pub fn add_tag(&mut self, page_id: &str, name: &str) -> bool {
        // A typed "#" is the tag's mark, not its name.
        let name: String = name
            .trim()
            .trim_start_matches('#')
            .trim()
            .chars()
            .take(MAX_TAG)
            .collect();
        let Some(p) = self.pages.get_mut(page_id) else {
            return false;
        };
        if name.is_empty()
            || p.tags.len() >= MAX_TAGS
            || p.tags.iter().any(|t| same(&t.name, &name))
        {
            return false;
        }
        // An existing tag keeps its spelling.
        let name = self
            .tags
            .iter()
            .find(|t| same(&t.name, &name))
            .map_or(name, |t| t.name.clone());
        p.tags.push(Tag {
            id: String::new(),
            name,
        });
        self.send_tags(page_id);
        true
    }

    pub fn remove_tag(&mut self, page_id: &str, at: usize) {
        if let Some(p) = self.pages.get_mut(page_id)
            && at < p.tags.len()
        {
            p.tags.remove(at);
            self.send_tags(page_id);
        }
    }

    fn send_tags(&mut self, page_id: &str) {
        if let Some(p) = self.pages.get(page_id) {
            self.calls.push(Call::SetTags {
                campaign_id: self.campaign_id.clone(),
                page_id: page_id.to_owned(),
                names: p.tags.iter().map(|t| t.name.clone()).collect(),
            });
        }
    }

    /// Existing tags that start with what is typed and the page lacks.
    pub fn tag_hints(&self, page_id: &str, typed: &str) -> Vec<String> {
        let typed = typed.trim();
        let has = |name: &str| {
            self.pages
                .get(page_id)
                .is_some_and(|p| p.tags.iter().any(|t| same(&t.name, name)))
        };
        self.tags
            .iter()
            .filter(|t| strip_prefix_ci(&t.name, typed).is_some() && !has(&t.name))
            .map(|t| t.name.clone())
            .take(8)
            .collect()
    }

    /// Searches for the pages with a tag.
    pub fn filter_tag(&mut self, name: &str) {
        self.search.query = format!("#{name}");
        let now = Instant::now();
        self.search.typed = Some(now.checked_sub(SEARCH_DELAY).unwrap_or(now));
    }

    /// `merge` after the GM agreed to join it with the tag of that name.
    pub fn rename_tag(&mut self, id: &str, name: &str, merge: bool) {
        self.tag_taken = None;
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        // Open pages show the merged tag at once.
        if merge && let Some(into) = self.tags.iter().find(|t| t.id != id && same(&t.name, name)) {
            let into = Tag {
                id: into.id.clone(),
                name: into.name.clone(),
            };
            for p in self.pages.values_mut() {
                if p.tags.iter().any(|t| t.id == id) {
                    p.tags.retain(|t| t.id != id && t.id != into.id);
                    p.tags.push(into.clone());
                }
            }
        }
        self.calls.push(Call::RenameTag {
            campaign_id: self.campaign_id.clone(),
            tag_id: id.to_owned(),
            name: name.chars().take(MAX_TAG).collect(),
            merge,
        });
    }

    /// Takes the tag off every page; open pages drop it at once.
    pub fn delete_tag(&mut self, id: &str) {
        for p in self.pages.values_mut() {
            p.tags.retain(|t| t.id != id);
        }
        self.calls.push(Call::DeleteTag {
            campaign_id: self.campaign_id.clone(),
            tag_id: id.to_owned(),
        });
    }

    /// A template from a page, named as the page. Its unsaved edits are
    /// saved first so the template has them.
    pub fn save_template(&mut self, page_id: &str, untitled: &str) {
        if let Some(p) = self.pages.get_mut(page_id)
            && p.dirty()
            && p.in_flight.is_none()
            && p.loading == Loading::Ready
        {
            self.calls.push(save_call(p, false));
        }
        let (title, _) = self.title(page_id);
        let name = if title.trim().is_empty() {
            untitled.to_owned()
        } else {
            title.trim().chars().take(MAX_TEMPLATE).collect()
        };
        self.calls.push(Call::SaveTemplate {
            campaign_id: self.campaign_id.clone(),
            page_id: page_id.to_owned(),
            name,
        });
    }

    pub fn rename_template(&mut self, id: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.calls.push(Call::RenameTemplate {
            campaign_id: self.campaign_id.clone(),
            template_id: id.to_owned(),
            name: name.chars().take(MAX_TEMPLATE).collect(),
        });
    }

    pub fn delete_template(&mut self, id: &str) {
        self.calls.push(Call::DeleteTemplate {
            campaign_id: self.campaign_id.clone(),
            template_id: id.to_owned(),
        });
    }

    /// Records an edit of an open page; it is saved after a pause.
    pub fn edited(&mut self, id: &str) {
        if let Some(p) = self.pages.get_mut(id) {
            p.rev += 1;
            p.last_edit = Some(Instant::now());
            // A record's row shows its title as it is typed.
            if let Some(Some(db)) = p.database.as_ref().and_then(|d| self.databases.get_mut(d))
                && let Some(r) = db.records.iter_mut().find(|r| r.id == id)
            {
                r.title = p.title.clone();
                r.icon = p.icon.clone();
            }
            // The tree shows the title as it is typed.
            if let Some(n) = self.tree.iter_mut().find(|n| n.id == id) {
                n.title = p.title.clone();
                n.icon = p.icon.clone();
            }
        }
    }

    /// Moves a page under `parent` at `index` of its children.
    pub fn move_page(&mut self, id: &str, parent: Option<&str>, index: usize) {
        self.calls.push(Call::Move {
            campaign_id: self.campaign_id.clone(),
            page_id: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            index,
        });
    }

    /// Moves a page with everything under it to the trash.
    pub fn delete(&mut self, id: &str) {
        for gone in self.subtree(id) {
            self.pages.remove(&gone);
            self.databases.remove(&gone);
            self.closed.push(gone);
        }
        // A record leaves its table at once.
        for db in self.databases.values_mut().flatten() {
            db.records.retain(|r| r.id != id);
        }
        if self.pages.remove(id).is_some() {
            self.closed.push(id.to_owned());
        }
        self.calls.push(Call::Delete {
            campaign_id: self.campaign_id.clone(),
            page_id: id.to_owned(),
        });
    }

    pub fn restore(&mut self, id: &str) {
        self.calls.push(Call::Restore {
            campaign_id: self.campaign_id.clone(),
            id: id.to_owned(),
        });
    }

    pub fn purge(&mut self, id: &str) {
        self.calls.push(Call::Purge {
            campaign_id: self.campaign_id.clone(),
            id: id.to_owned(),
        });
    }

    pub fn empty_trash(&mut self) {
        self.calls.push(Call::EmptyTrash {
            campaign_id: self.campaign_id.clone(),
        });
    }

    /// The search field changed.
    pub fn typed(&mut self) {
        self.search.typed = Some(Instant::now());
    }

    /// The newer version from the server replaces the GM's edits.
    pub fn take_theirs(&mut self, id: &str) {
        self.pages.remove(id);
        self.pages.insert(id.to_owned(), PageDoc::loading(id));
        self.calls.push(Call::Open {
            page_id: id.to_owned(),
        });
        self.calls.push(Call::Backlinks {
            page_id: id.to_owned(),
        });
    }

    /// The GM's edits are saved over the newer version.
    pub fn keep_mine(&mut self, id: &str) {
        if let Some(p) = self.pages.get_mut(id) {
            p.conflict = false;
            self.calls.push(save_call(p, true));
        }
    }

    /// Saves again after a failure.
    pub fn retry(&mut self, id: &str) {
        if let Some(p) = self.pages.get_mut(id) {
            p.save_failed = false;
            p.last_edit = None;
        }
    }

    /// Sends due saves and searches; `force` saves every edit now (leaving
    /// the wiki, closing the app).
    pub fn tick(&mut self, force: bool) {
        let now = Instant::now();
        for p in self.pages.values_mut() {
            let due = p.last_edit.is_none_or(|t| now - t >= SAVE_DELAY);
            if p.dirty()
                && p.loading == Loading::Ready
                && p.in_flight.is_none()
                && !p.conflict
                && !p.save_failed
                && (force || due)
            {
                self.calls.push(save_call(p, false));
            }
        }
        self.tick_mentions(now);
        if let Some(t) = self.search.typed
            && now - t >= SEARCH_DELAY
        {
            self.search.typed = None;
            let typed = self.search.query.trim().to_owned();
            let (tag, words) = parse_query(&typed, &self.tags);
            if typed.is_empty() || tag == Some(None) {
                // Nothing typed, or a tag the campaign lacks: nothing found.
                self.search.seq += 1;
                self.search.hits.clear();
                self.search.shown = typed;
            } else {
                self.search.seq += 1;
                self.calls.push(Call::Search {
                    campaign_id: self.campaign_id.clone(),
                    query: words.to_owned(),
                    tag_id: tag.flatten(),
                    seq: self.search.seq,
                });
            }
        }
    }

    fn tick_mentions(&mut self, now: Instant) {
        if let Some(t) = self.mention.typed
            && now - t >= MENTION_DELAY
        {
            self.mention.typed = None;
            self.mention.seq += 1;
            self.calls.push(Call::Mentions {
                campaign_id: self.campaign_id.clone(),
                query: self.mention.query.trim().to_owned(),
                seq: self.mention.seq,
            });
        }
    }

    /// How long until the next due save or search, to wake up for it.
    pub fn wait(&self) -> Option<Duration> {
        let now = Instant::now();
        let saves = self
            .pages
            .values()
            .filter(|p| p.dirty() && p.in_flight.is_none() && !p.conflict && !p.save_failed)
            .map(|p| {
                p.last_edit
                    .map_or(Duration::ZERO, |t| SAVE_DELAY.saturating_sub(now - t))
            });
        let search = self
            .search
            .typed
            .map(|t| SEARCH_DELAY.saturating_sub(now - t));
        let mention = self
            .mention
            .typed
            .map(|t| MENTION_DELAY.saturating_sub(now - t));
        let notice = self
            .notice
            .map(|(_, at)| NOTICE_FOR.saturating_sub(at.elapsed()))
            .filter(|d| !d.is_zero());
        saves.chain(search).chain(mention).chain(notice).min()
    }

    /// Whether every edit is on the server.
    #[cfg(test)]
    pub fn all_saved(&self) -> bool {
        self.pages.values().all(|p| !p.dirty())
    }

    pub fn apply(&mut self, reply: Reply) {
        match reply {
            Reply::Loaded {
                campaign_id,
                tree,
                trash,
                tags,
                templates,
            } if campaign_id == self.campaign_id => {
                // Tags renamed or merged show so on open pages.
                for p in self.pages.values_mut() {
                    for t in &mut p.tags {
                        if let Some(now) = tags.iter().find(|n| n.id == t.id) {
                            t.name = now.name.clone();
                        }
                    }
                }
                self.tags = tags;
                self.templates = templates;
                self.loaded = true;
                self.loading = false;
                self.error = None;
                // Edited titles not yet saved stay as typed.
                self.tree = tree;
                for n in &mut self.tree {
                    if let Some(p) = self.pages.get(&n.id)
                        && p.loading == Loading::Ready
                    {
                        n.title = p.title.clone();
                        n.icon = p.icon.clone();
                    }
                }
                self.trash = trash;
            }
            Reply::Loaded { .. } => {}
            Reply::Opened(page) => {
                if page.campaign_id != self.campaign_id {
                    return;
                }
                let blocks = doc::from_json(&page.content);
                let entry = self
                    .pages
                    .entry(page.id.clone())
                    .or_insert_with(|| PageDoc::loading(&page.id));
                // A reload over edits made meanwhile would lose them.
                if entry.loading == Loading::Ready {
                    return;
                }
                entry.kind = page.kind;
                entry.database = page.is_record.then(|| page.parent_id.clone()).flatten();
                entry.props = page.props.unwrap_or_default();
                entry.title = page.title;
                entry.icon = page.icon;
                entry.cover_asset_id = page.cover_asset_id;
                entry.path = page.path;
                entry.version = page.version;
                entry.tags = page.tags;
                entry.refs = page.refs;
                match blocks {
                    Ok(mut b) => {
                        // Mentions show what their objects are called now.
                        let refs = &entry.refs;
                        doc::each_text(&mut b, &mut |t| {
                            if t.contains("@[") {
                                *t = inline::relabel(t, |kind, id| {
                                    refs.get(&format!("{kind}:{id}"))
                                        .filter(|r| r.exists)
                                        .map(|r| r.label.clone())
                                });
                            }
                        });
                        entry.blocks = b;
                        entry.loading = Loading::Ready;
                    }
                    Err(e) => entry.loading = Loading::Broken(e),
                }
            }
            Reply::Created(page) => {
                if page.campaign_id != self.campaign_id {
                    return;
                }
                let id = page.id.clone();
                self.pages.remove(&id);
                self.pages.insert(id.clone(), PageDoc::loading(&id));
                self.apply(Reply::Opened(page));
                self.opened.push(id);
            }
            Reply::Saved {
                page_id,
                version,
                refs,
            } => {
                if let Some(p) = self.pages.get_mut(&page_id)
                    && let Some(rev) = p.in_flight.take()
                {
                    p.version = version;
                    p.saved = rev;
                    p.refs = refs;
                }
            }
            Reply::MentionsFound { seq, hits } => {
                if seq == self.mention.seq {
                    self.mention.hits = hits;
                    self.mention.shown = Some(self.mention.query.trim().to_owned());
                }
            }
            Reply::Backlinks { page_id, pages } => {
                if let Some(p) = self.pages.get_mut(&page_id) {
                    p.backlinks = Some(pages);
                }
            }
            Reply::Conflict { page_id } => {
                if let Some(p) = self.pages.get_mut(&page_id) {
                    p.in_flight = None;
                    p.conflict = true;
                }
            }
            Reply::Missing { page_id } => {
                self.databases.remove(&page_id);
                if self.pages.remove(&page_id).is_some() {
                    self.closed.push(page_id);
                }
            }
            Reply::Database { page_id, db } => {
                if self.databases.contains_key(&page_id) {
                    self.databases.insert(page_id, Some(*db));
                }
            }
            Reply::Props {
                page_id,
                record_id,
                props,
            } => {
                if let Some(Some(d)) = self.databases.get_mut(&page_id)
                    && let Some(r) = d.records.iter_mut().find(|r| r.id == record_id)
                {
                    r.props = props.clone();
                }
                if let Some(p) = self.pages.get_mut(&record_id) {
                    p.props = props;
                }
            }
            Reply::Found {
                campaign_id,
                seq,
                hits,
            } => {
                if campaign_id == self.campaign_id && seq == self.search.seq {
                    self.search.hits = hits;
                    self.search.shown = self.search.query.trim().to_owned();
                }
            }
            Reply::Tagged { page_id, tags } => {
                // Unless the GM changed them again meanwhile.
                if let Some(p) = self.pages.get_mut(&page_id)
                    && sorted_same(&p.tags, &tags)
                {
                    p.tags = tags;
                }
            }
            Reply::TagTaken { tag_id, name } => self.tag_taken = Some((tag_id, name)),
            Reply::Failed { code, page_id } => {
                self.loading = false;
                match page_id.and_then(|id| self.pages.get_mut(&id)) {
                    Some(p) if p.in_flight.is_some() => {
                        p.in_flight = None;
                        p.save_failed = true;
                    }
                    Some(p) if p.loading == Loading::Pending => {
                        p.loading = Loading::Broken(code);
                    }
                    _ => self.error = Some(code),
                }
            }
        }
    }
}

/// Tag names are the same in any case.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The same names in any order.
fn sorted_same(a: &[Tag], b: &[Tag]) -> bool {
    let key = |t: &[Tag]| {
        let mut v: Vec<String> = t.iter().map(|t| t.name.trim().to_lowercase()).collect();
        v.sort();
        v
    };
    key(a) == key(b)
}

/// `s` without `prefix` at its start, ignoring case.
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let mut rest = s.char_indices();
    for want in prefix.chars() {
        let (_, got) = rest.next()?;
        if !got.to_lowercase().eq(want.to_lowercase()) {
            return None;
        }
    }
    Some(rest.next().map_or("", |(at, _)| &s[at..]))
}

/// Splits a search into a tag and words: `#name words`. The tag is
/// `Some(None)` when the campaign has no tag of that name. The longest name
/// wins, so names with spaces work.
pub fn parse_query<'a>(q: &'a str, tags: &[TagCount]) -> (Option<Option<String>>, &'a str) {
    let q = q.trim();
    let Some(after) = q.strip_prefix('#') else {
        return (None, q);
    };
    let best = tags
        .iter()
        .filter_map(|t| {
            let rest = strip_prefix_ci(after, &t.name)?;
            (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some((
                t.name.chars().count(),
                &t.id,
                rest,
            ))
        })
        .max_by_key(|(n, _, _)| *n);
    match best {
        Some((_, id, rest)) => (Some(Some(id.clone())), rest.trim()),
        None => {
            let rest = after
                .find(char::is_whitespace)
                .map_or("", |at| &after[at..]);
            (Some(None), rest.trim())
        }
    }
}

fn save_call(p: &mut PageDoc, force: bool) -> Call {
    p.in_flight = Some(p.rev);
    Call::Save {
        page_id: p.id.clone(),
        save: Box::new(SavePage {
            version: p.version,
            title: p.title.clone(),
            icon: p.icon.clone(),
            cover_asset_id: p.cover_asset_id.clone(),
            content: doc::to_json(&p.blocks),
            force,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::net::Page;
    use serde_json::json;

    fn node(id: &str, parent: Option<&str>, position: i64) -> TreeNode {
        TreeNode {
            id: id.into(),
            parent_id: parent.map(Into::into),
            kind: "page".into(),
            title: id.to_uppercase(),
            icon: String::new(),
            position,
            record_count: 0,
        }
    }

    fn page(id: &str, version: i64) -> Box<Page> {
        Box::new(Page {
            id: id.into(),
            campaign_id: "c".into(),
            parent_id: None,
            kind: "page".into(),
            is_record: false,
            title: "Таверна".into(),
            icon: String::new(),
            cover_asset_id: None,
            content: json!({"type": "doc", "content": [{"type": "paragraph",
                "content": [{"type": "text", "text": "Привет"}]}]}),
            tags: Vec::new(),
            refs: Default::default(),
            props: None,
            path: Vec::new(),
            version,
            updated_at: 0,
        })
    }

    fn loaded() -> Wiki {
        let mut w = Wiki::new("c");
        w.ensure_loaded();
        assert_eq!(w.take_calls().len(), 1);
        w.apply(Reply::Loaded {
            campaign_id: "c".into(),
            tree: vec![
                node("b", None, 1),
                node("a", None, 0),
                node("a1", Some("a"), 0),
            ],
            trash: Vec::new(),
            tags: Vec::new(),
            templates: Vec::new(),
        });
        w
    }

    #[test]
    fn a_failed_load_waits_for_a_retry() {
        let mut w = Wiki::new("c");
        w.ensure_loaded();
        w.take_calls();
        w.apply(Reply::Failed {
            code: "network".into(),
            page_id: None,
        });
        w.ensure_loaded();
        assert!(w.take_calls().is_empty(), "not every frame");
        w.error = None;
        w.ensure_loaded();
        assert_eq!(w.take_calls().len(), 1);
    }

    #[test]
    fn the_tree_is_ordered_and_loaded_once() {
        let mut w = loaded();
        w.ensure_loaded();
        assert!(w.take_calls().is_empty());
        let roots: Vec<&str> = w.children(None).iter().map(|n| n.id.as_str()).collect();
        assert_eq!(roots, ["a", "b"]);
        assert_eq!(w.subtree("a"), ["a", "a1"]);
    }

    #[test]
    fn a_page_opens_once_with_its_parents_expanded() {
        let mut w = loaded();
        w.open("a1");
        w.open("a1");
        // The page and the pages that mention it, once.
        let calls = w.take_calls();
        assert_eq!(calls.len(), 2);
        assert!(matches!(&calls[1], Call::Backlinks { page_id } if page_id == "a1"));
        assert_eq!(w.take_opened(), ["a1", "a1"]);
        assert!(w.expanded.contains("a"));
        w.apply(Reply::Opened(page("a1", 3)));
        let p = &w.pages["a1"];
        assert_eq!(p.loading, Loading::Ready);
        assert_eq!(p.version, 3);
        assert_eq!(w.title("a1").0, "Таверна");
    }

    #[test]
    fn mentions_are_searched_after_a_pause_and_take_current_names() {
        let mut w = loaded();
        w.open("a");
        w.take_calls();
        let mut p = page("a", 1);
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        p.content = json!({"type": "doc", "content": [{"type": "paragraph", "content": [
            {"type": "mention", "attrs": {"kind": "page", "id": id, "label": "Старое"}},
            {"type": "text", "text": " "},
            {"type": "inlineRoll", "attrs": {"formula": "1d20"}}]}]});
        p.refs.insert(
            format!("page:{id}"),
            crate::wiki::net::RefInfo {
                label: "Новое".into(),
                exists: true,
            },
        );
        w.apply(Reply::Opened(p));
        let crate::wiki::doc::Block::Paragraph(text) = &w.pages["a"].blocks[0].block else {
            panic!("a paragraph");
        };
        assert!(text.starts_with(&format!("@[Новое](page:{id})")), "{text}");

        // `@` typing waits for a pause; an older answer is dropped.
        let waited = |w: &mut Wiki| w.mention.typed = Instant::now().checked_sub(MENTION_DELAY);
        w.ask_mentions("a", "та");
        w.tick(true);
        assert!(w.take_calls().is_empty(), "too soon");
        waited(&mut w);
        w.tick(true);
        let calls = w.take_calls();
        let Some(Call::Mentions { seq: old, .. }) = calls.first().cloned() else {
            panic!("a search: {calls:?}");
        };
        w.ask_mentions("a", "тав");
        w.apply(Reply::MentionsFound {
            seq: old,
            hits: Vec::new(),
        });
        assert_eq!(w.mention.shown, None);
        waited(&mut w);
        w.tick(true);
        let Some(Call::Mentions { seq, query, .. }) = w.take_calls().first().cloned() else {
            panic!("a second search");
        };
        assert_eq!(query, "тав");
        w.apply(Reply::MentionsFound {
            seq,
            hits: Vec::new(),
        });
        assert_eq!(w.mention.shown.as_deref(), Some("тав"));
        // Another page's editor does not close this menu.
        w.end_mentions(Some("b"));
        assert_eq!(w.mention.page.as_deref(), Some("a"));
        w.end_mentions(Some("a"));
        assert_eq!(w.mention.page, None);

        // Scenes, tokens and rolls go to the table; a gone page is a note.
        w.follow("scene", "s1");
        w.roll("a", "1d20", "gm");
        w.follow("page", "zzz");
        assert_eq!(w.notice_now(), Some(Key::WikiMentionGone));
        let links = w.take_links();
        assert_eq!(links.len(), 2);
        assert!(matches!(&links[1], GameLink::Roll { label, .. } if label == "Таверна"));
        // A handout takes the whole page, or the blocks given.
        w.handout("a", None);
        w.handout("a", Some(Vec::new()));
        let links = w.take_links();
        assert!(
            matches!(&links[0], GameLink::Handout { title, blocks } if title == "Таверна" && blocks.len() == 1)
        );
        assert!(matches!(&links[1], GameLink::Handout { blocks, .. } if blocks.is_empty()));
    }

    #[test]
    fn database_edits_show_at_once_and_go_to_the_server() {
        use crate::wiki::db::{Database, Property, Record};
        let mut w = loaded();
        w.open_database("d");
        w.open_database("d");
        assert_eq!(
            w.take_calls(),
            [Call::Database {
                page_id: "d".into()
            }]
        );
        let db = Database {
            properties: vec![Property {
                id: "p".into(),
                name: "Уровень".into(),
                kind: "number".into(),
                position: 0,
                options: json!({"format": "integer"}),
            }],
            views: ["v1", "v2"]
                .into_iter()
                .map(|id| crate::wiki::db::View {
                    id: id.into(),
                    name: "Таблица".into(),
                    kind: "table".into(),
                    position: 0,
                    config: json!({"filters": [], "sorts": [], "visible": ["p"], "widths": {}}),
                })
                .collect(),
            records: vec![Record {
                id: "r".into(),
                title: "Барон".into(),
                icon: String::new(),
                props: Default::default(),
                tags: Vec::new(),
                created_at: 0,
                updated_at: 0,
            }],
            refs: Default::default(),
        };
        w.apply(Reply::Database {
            page_id: "d".into(),
            db: Box::new(db),
        });
        w.set_value("d", "r", "p", Some(json!(7)));
        let d = w.databases["d"].as_ref().unwrap();
        assert_eq!(d.records[0].props["p"], json!(7));
        assert!(matches!(
            &w.take_calls()[..],
            [Call::SetProps { record_id, props, .. }] if record_id == "r" && props["p"] == json!(7)
        ));
        w.patch_property("d", "p", Some("Ранг".into()), None, None);
        assert_eq!(
            w.databases["d"].as_ref().unwrap().properties[0].name,
            "Ранг"
        );
        w.delete("r");
        assert!(w.databases["d"].as_ref().unwrap().records.is_empty());
        w.delete_property("d", "p");
        assert!(w.databases["d"].as_ref().unwrap().properties.is_empty());

        // A view's draft filter shows here but is not sent.
        use crate::wiki::db::{Column, Filter};
        let mut cfg = w.databases["d"].as_ref().unwrap().views[0].config();
        cfg.filters.push(Filter {
            on: Column::Field("title".into()),
            op: "contains".into(),
            value: None,
        });
        w.take_calls();
        w.patch_view("d", "v1", Some("Все".into()), Some(cfg));
        let view = &w.databases["d"].as_ref().unwrap().views[0];
        assert_eq!(view.name, "Все");
        assert_eq!(view.config().filters.len(), 1);
        assert!(matches!(
            &w.take_calls()[..],
            [Call::PatchView { config: Some(c), .. }] if c["filters"] == json!([])
        ));
        // The last view stays.
        w.delete_view("d", "v1");
        w.delete_view("d", "v2");
        assert_eq!(w.databases["d"].as_ref().unwrap().views.len(), 1);
        assert_eq!(w.take_calls().len(), 1);

        w.name_ref("d", "scene:s", "Склеп");
        assert_eq!(
            w.databases["d"].as_ref().unwrap().refs["scene:s"].label,
            "Склеп"
        );
    }

    #[test]
    fn edits_save_after_a_pause_and_keep_newer_edits() {
        let mut w = loaded();
        w.open("a");
        w.apply(Reply::Opened(page("a", 1)));
        w.take_calls();
        w.pages.get_mut("a").unwrap().title = "Новая".into();
        w.edited("a");
        assert_eq!(w.tree.iter().find(|n| n.id == "a").unwrap().title, "Новая");
        w.tick(false);
        assert!(w.take_calls().is_empty(), "too soon");
        assert!(w.wait().is_some());
        w.tick(true);
        let calls = w.take_calls();
        let Call::Save { save, .. } = &calls[0] else {
            panic!("{calls:?}")
        };
        assert_eq!((save.version, save.title.as_str()), (1, "Новая"));
        assert_eq!(w.pages["a"].save_state(), SaveState::Saving);
        // Another edit while saving: it is saved after the answer.
        w.edited("a");
        w.tick(true);
        assert!(w.take_calls().is_empty(), "one save at a time");
        w.apply(Reply::Saved {
            page_id: "a".into(),
            version: 2,
            refs: Default::default(),
        });
        assert!(w.pages["a"].dirty());
        w.tick(true);
        let calls = w.take_calls();
        assert!(matches!(&calls[0], Call::Save { save, .. } if save.version == 2));
        w.apply(Reply::Saved {
            page_id: "a".into(),
            version: 3,
            refs: Default::default(),
        });
        assert!(w.all_saved());
        assert_eq!(w.pages["a"].save_state(), SaveState::Saved);
    }

    #[test]
    fn a_conflict_waits_for_the_gm() {
        let mut w = loaded();
        w.open("a");
        w.apply(Reply::Opened(page("a", 1)));
        w.edited("a");
        w.tick(true);
        w.take_calls();
        w.apply(Reply::Conflict {
            page_id: "a".into(),
        });
        w.tick(true);
        assert!(w.take_calls().is_empty());
        assert_eq!(w.pages["a"].save_state(), SaveState::Unsaved);
        w.keep_mine("a");
        assert!(matches!(&w.take_calls()[0], Call::Save { save, .. } if save.force));
        // Or theirs: the page loads again.
        w.apply(Reply::Conflict {
            page_id: "a".into(),
        });
        w.take_theirs("a");
        assert!(matches!(&w.take_calls()[0], Call::Open { .. }));
        w.apply(Reply::Opened(page("a", 5)));
        assert_eq!(w.pages["a"].version, 5);
        assert!(w.all_saved());
    }

    #[test]
    fn a_failed_save_is_retried_on_request() {
        let mut w = loaded();
        w.open("a");
        w.apply(Reply::Opened(page("a", 1)));
        w.edited("a");
        w.tick(true);
        w.take_calls();
        w.apply(Reply::Failed {
            code: "network".into(),
            page_id: Some("a".into()),
        });
        w.tick(true);
        assert!(w.take_calls().is_empty());
        w.retry("a");
        w.tick(false);
        assert_eq!(w.take_calls().len(), 1);
    }

    #[test]
    fn deleting_closes_the_page_and_its_children() {
        let mut w = loaded();
        w.open("a1");
        w.take_opened();
        w.delete("a");
        assert_eq!(w.take_closed(), ["a", "a1"]);
        assert!(w.pages.is_empty());
        assert!(
            w.take_calls()
                .iter()
                .any(|c| matches!(c, Call::Delete { page_id, .. } if page_id == "a"))
        );
        // A page that is gone closes too.
        w.open("b");
        w.apply(Reply::Missing {
            page_id: "b".into(),
        });
        assert_eq!(w.take_closed(), ["b"]);
    }

    #[test]
    fn a_created_page_opens() {
        let mut w = loaded();
        w.create(Some("b"), Start::Blank);
        assert!(w.expanded.contains("b"));
        assert!(matches!(&w.take_calls()[0], Call::Create { parent_id: Some(p), .. } if p == "b"));
        w.apply(Reply::Created(page("n", 1)));
        assert_eq!(w.take_opened(), ["n"]);
        assert_eq!(w.pages["n"].loading, Loading::Ready);
    }

    #[test]
    fn search_waits_for_a_pause_and_takes_the_latest_answer() {
        let mut w = loaded();
        w.search.query = "тав".into();
        w.typed();
        w.tick(false);
        assert!(w.take_calls().is_empty());
        w.search.typed = Some(Instant::now() - SEARCH_DELAY);
        w.tick(false);
        let calls = w.take_calls();
        let Call::Search { seq, query, .. } = &calls[0] else {
            panic!()
        };
        assert_eq!(query, "тав");
        w.apply(Reply::Found {
            campaign_id: "c".into(),
            seq: seq - 1,
            hits: vec![],
        });
        assert!(w.search.shown.is_empty(), "an older answer is dropped");
        w.apply(Reply::Found {
            campaign_id: "c".into(),
            seq: *seq,
            hits: vec![],
        });
        assert_eq!(w.search.shown, "тав");
    }

    #[test]
    fn a_search_names_a_tag_with_a_hash() {
        let tags = vec![
            TagCount {
                id: "1".into(),
                name: "Город".into(),
                page_count: 1,
            },
            TagCount {
                id: "2".into(),
                name: "Город мёртвых".into(),
                page_count: 1,
            },
        ];
        assert_eq!(parse_query("маяк", &tags), (None, "маяк"));
        assert_eq!(parse_query("#город", &tags), (Some(Some("1".into())), ""));
        assert_eq!(
            parse_query("#ГОРОД мёртвых склеп", &tags),
            (Some(Some("2".into())), "склеп")
        );
        assert_eq!(parse_query("#городской", &tags), (Some(None), ""));
        assert_eq!(parse_query("#нет слова", &tags), (Some(None), "слова"));
    }
}
