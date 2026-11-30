//! The GM's wiki of one campaign as the client holds it: the tree, the open
//! pages with their unsaved edits, search and the trash. It asks for server
//! work through calls the app sends to the backend.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::doc::{self, Node};
use super::net::{Call, Hit, PageRef, Reply, SavePage, TrashItem, TreeNode};

/// Pause after the last edit before a page is saved.
pub const SAVE_DELAY: Duration = Duration::from_secs(1);
/// Pause after the last keystroke in the search field before it searches.
pub const SEARCH_DELAY: Duration = Duration::from_millis(250);
/// Longest title the server takes.
pub const MAX_TITLE: usize = 200;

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
    pub title: String,
    pub icon: String,
    pub cover_asset_id: Option<String>,
    pub path: Vec<PageRef>,
    pub version: i64,
    pub blocks: Vec<Node>,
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
            title: String::new(),
            icon: String::new(),
            cover_asset_id: None,
            path: Vec::new(),
            version: 0,
            blocks: doc::empty(),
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

pub struct Wiki {
    pub campaign_id: String,
    pub tree: Vec<TreeNode>,
    pub trash: Vec<TrashItem>,
    pub loaded: bool,
    loading: bool,
    /// Tree rows shown open.
    pub expanded: HashSet<String>,
    pub pages: HashMap<String, PageDoc>,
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
            loaded: false,
            loading: false,
            expanded: HashSet::new(),
            pages: HashMap::new(),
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

    /// A new empty page under `parent` (the root for `None`); it opens.
    pub fn create(&mut self, parent: Option<&str>) {
        if let Some(p) = parent {
            self.expanded.insert(p.to_owned());
        }
        self.calls.push(Call::Create {
            campaign_id: self.campaign_id.clone(),
            parent_id: parent.map(str::to_owned),
        });
    }

    /// Records an edit of an open page; it is saved after a pause.
    pub fn edited(&mut self, id: &str) {
        if let Some(p) = self.pages.get_mut(id) {
            p.rev += 1;
            p.last_edit = Some(Instant::now());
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
            self.closed.push(gone);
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
        if let Some(t) = self.search.typed
            && now - t >= SEARCH_DELAY
        {
            self.search.typed = None;
            let query = self.search.query.trim().to_owned();
            if query.is_empty() {
                self.search.hits.clear();
                self.search.shown.clear();
            } else {
                self.search.seq += 1;
                self.calls.push(Call::Search {
                    campaign_id: self.campaign_id.clone(),
                    query,
                    seq: self.search.seq,
                });
            }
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
        saves.chain(search).min()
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
            } if campaign_id == self.campaign_id => {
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
                entry.title = page.title;
                entry.icon = page.icon;
                entry.cover_asset_id = page.cover_asset_id;
                entry.path = page.path;
                entry.version = page.version;
                match blocks {
                    Ok(b) => {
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
            Reply::Saved { page_id, version } => {
                if let Some(p) = self.pages.get_mut(&page_id)
                    && let Some(rev) = p.in_flight.take()
                {
                    p.version = version;
                    p.saved = rev;
                }
            }
            Reply::Conflict { page_id } => {
                if let Some(p) = self.pages.get_mut(&page_id) {
                    p.in_flight = None;
                    p.conflict = true;
                }
            }
            Reply::Missing { page_id } => {
                if self.pages.remove(&page_id).is_some() {
                    self.closed.push(page_id);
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
        assert_eq!(w.take_calls().len(), 1);
        assert_eq!(w.take_opened(), ["a1", "a1"]);
        assert!(w.expanded.contains("a"));
        w.apply(Reply::Opened(page("a1", 3)));
        let p = &w.pages["a1"];
        assert_eq!(p.loading, Loading::Ready);
        assert_eq!(p.version, 3);
        assert_eq!(w.title("a1").0, "Таверна");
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
        });
        assert!(w.pages["a"].dirty());
        w.tick(true);
        let calls = w.take_calls();
        assert!(matches!(&calls[0], Call::Save { save, .. } if save.version == 2));
        w.apply(Reply::Saved {
            page_id: "a".into(),
            version: 3,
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
        assert!(matches!(&w.take_calls()[1], Call::Delete { page_id, .. } if page_id == "a"));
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
        w.create(Some("b"));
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
}
