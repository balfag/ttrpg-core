//! The wiki's requests to the server (docs/architecture/protocol.md, "Вики"),
//! run on the backend worker.

use std::collections::HashMap;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Api, ApiError};

/// A row of the page tree.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub record_count: i64,
}

/// A parent of a page, for its path.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PageRef {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: String,
}

/// The current name of an object a page mentions; gone ones keep `label`
/// empty and `exists` false.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RefInfo {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub exists: bool,
}

/// What `@` finds: a page, a scene or a token.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MentionHit {
    pub kind: String,
    pub id: String,
    pub label: String,
    /// "фишка · <сцена>" and the like.
    #[serde(default)]
    pub detail: String,
}

/// A tag on a page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
}

/// A tag of the campaign and how many live pages carry it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagCount {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub page_count: i64,
}

/// A page template the GM saved.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

/// What a new page starts with.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Blank,
    /// A built-in template, made in the client.
    Content {
        icon: String,
        content: Value,
    },
    /// One of the GM's templates on the server.
    Template(String),
    /// A database with its first table view.
    Database,
}

/// A page as the server sends it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub campaign_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub is_record: bool,
    pub title: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub cover_asset_id: Option<String>,
    pub content: Value,
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Mentioned objects by "kind:id".
    #[serde(default)]
    pub refs: HashMap<String, RefInfo>,
    #[serde(default)]
    pub path: Vec<PageRef>,
    /// A record's values by property id.
    #[serde(default)]
    pub props: Option<serde_json::Map<String, Value>>,
    pub version: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: String,
    pub kind: String,
    pub deleted_at: i64,
    pub purge_at: i64,
    #[serde(default)]
    pub page_count: i64,
}

/// A piece of a search snippet; `matched` parts are highlighted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Segment {
    pub text: String,
    #[serde(default, rename = "match")]
    pub matched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: String,
    pub kind: String,
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub snippet: Vec<Segment>,
}

/// What the page editor stores in one save.
#[derive(Debug, Clone, PartialEq)]
pub struct SavePage {
    pub version: i64,
    pub title: String,
    pub icon: String,
    pub cover_asset_id: Option<String>,
    pub content: Value,
    /// Over a newer version (the GM chose to keep theirs).
    pub force: bool,
}

/// A request of the wiki.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// The tree, the trash, the tags and the templates.
    Load {
        campaign_id: String,
    },
    Open {
        page_id: String,
    },
    Create {
        campaign_id: String,
        parent_id: Option<String>,
        start: Start,
    },
    Save {
        page_id: String,
        save: Box<SavePage>,
    },
    /// Under `parent_id` (the root for `None`), at `index` among its children.
    Move {
        campaign_id: String,
        page_id: String,
        parent_id: Option<String>,
        index: usize,
    },
    Delete {
        campaign_id: String,
        page_id: String,
    },
    Restore {
        campaign_id: String,
        id: String,
    },
    Purge {
        campaign_id: String,
        id: String,
    },
    EmptyTrash {
        campaign_id: String,
    },
    /// Words to find, a tag the pages must carry, or both.
    Search {
        campaign_id: String,
        query: String,
        tag_id: Option<String>,
        seq: u64,
    },
    /// Pages, scenes and tokens for the `@` menu.
    Mentions {
        campaign_id: String,
        query: String,
        seq: u64,
    },
    /// The pages that mention a page.
    Backlinks {
        page_id: String,
    },
    /// A database's properties, views and records.
    Database {
        page_id: String,
    },
    /// The database is sent again after each change of its properties.
    AddProperty {
        page_id: String,
        name: String,
        kind: String,
        options: Option<Value>,
    },
    PatchProperty {
        page_id: String,
        property_id: String,
        name: Option<String>,
        options: Option<Value>,
        position: Option<usize>,
    },
    DeleteProperty {
        page_id: String,
        property_id: String,
    },
    /// A new record at the end of a database.
    CreateRecord {
        campaign_id: String,
        page_id: String,
    },
    /// A view at the end; the database is sent again.
    AddView {
        page_id: String,
        name: String,
        kind: String,
    },
    /// Shown at once; the database is sent again only if refused.
    PatchView {
        page_id: String,
        view_id: String,
        name: Option<String>,
        config: Option<Value>,
        position: Option<usize>,
    },
    DeleteView {
        page_id: String,
        view_id: String,
    },
    /// Values of a record by property id; a null removes one.
    SetProps {
        page_id: String,
        record_id: String,
        props: Value,
    },
    /// The page's tags become `names`; new names make new tags.
    SetTags {
        campaign_id: String,
        page_id: String,
        names: Vec<String>,
    },
    /// `merge` joins it with a tag of the same name.
    RenameTag {
        campaign_id: String,
        tag_id: String,
        name: String,
        merge: bool,
    },
    DeleteTag {
        campaign_id: String,
        tag_id: String,
    },
    /// A template from the page's icon and content.
    SaveTemplate {
        campaign_id: String,
        page_id: String,
        name: String,
    },
    RenameTemplate {
        campaign_id: String,
        template_id: String,
        name: String,
    },
    DeleteTemplate {
        campaign_id: String,
        template_id: String,
    },
}

/// The answer to a [`Call`].
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// The tree and the trash as they are now.
    Loaded {
        campaign_id: String,
        tree: Vec<TreeNode>,
        trash: Vec<TrashItem>,
        tags: Vec<TagCount>,
        templates: Vec<Template>,
    },
    Opened(Box<Page>),
    /// A new page; the tree is reloaded alongside.
    Created(Box<Page>),
    Saved {
        page_id: String,
        version: i64,
        refs: HashMap<String, RefInfo>,
    },
    /// The page was saved elsewhere since it was opened.
    Conflict {
        page_id: String,
    },
    /// The page is gone (deleted or never there).
    Missing {
        page_id: String,
    },
    Found {
        campaign_id: String,
        seq: u64,
        hits: Vec<Hit>,
    },
    MentionsFound {
        seq: u64,
        hits: Vec<MentionHit>,
    },
    Database {
        page_id: String,
        db: Box<super::db::Database>,
    },
    /// A record's values as the server stored them.
    Props {
        page_id: String,
        record_id: String,
        props: serde_json::Map<String, Value>,
    },
    Backlinks {
        page_id: String,
        pages: Vec<PageRef>,
    },
    /// The page's tags as the server stored them.
    Tagged {
        page_id: String,
        tags: Vec<Tag>,
    },
    /// Another tag has the name: renaming would merge them.
    TagTaken {
        tag_id: String,
        name: String,
    },
    /// Anything else failed; `page_id` when it was a page's save or load.
    Failed {
        code: String,
        page_id: Option<String>,
    },
}

fn code(err: &anyhow::Error) -> String {
    match err.downcast_ref::<ApiError>() {
        Some(e) => e.code.clone(),
        None => "network".to_owned(),
    }
}

fn status(err: &anyhow::Error) -> Option<u16> {
    err.downcast_ref::<ApiError>().map(|e| e.status)
}

fn load(api: &Api, campaign_id: &str) -> Result<Reply> {
    #[derive(Deserialize)]
    struct Tree {
        pages: Vec<TreeNode>,
    }
    let tree: Tree = serde_json::from_value(api.json(
        "GET",
        &format!("/api/campaigns/{campaign_id}/wiki/tree"),
        None,
    )?)?;
    let trash: Vec<TrashItem> = serde_json::from_value(api.json(
        "GET",
        &format!("/api/campaigns/{campaign_id}/wiki/trash"),
        None,
    )?)?;
    let tags: Vec<TagCount> = serde_json::from_value(api.json(
        "GET",
        &format!("/api/campaigns/{campaign_id}/wiki/tags"),
        None,
    )?)?;
    let templates: Vec<Template> = serde_json::from_value(api.json(
        "GET",
        &format!("/api/campaigns/{campaign_id}/wiki/templates"),
        None,
    )?)?;
    Ok(Reply::Loaded {
        campaign_id: campaign_id.to_owned(),
        tree: tree.pages,
        trash,
        tags,
        templates,
    })
}

/// Runs a call and answers it; a change to the tree answers with the tree.
pub fn perform(api: &Api, call: Call) -> Vec<Reply> {
    let reload =
        |campaign_id: &str, done: Result<Value>| match done.and_then(|_| load(api, campaign_id)) {
            Ok(r) => vec![r],
            Err(err) => vec![failed(err, None)],
        };
    match call {
        Call::Load { campaign_id } => reload(&campaign_id, Ok(Value::Null)),
        Call::Open { page_id } => {
            match api
                .json("GET", &format!("/api/wiki/pages/{page_id}"), None)
                .and_then(|v| Ok(serde_json::from_value::<Page>(v)?))
            {
                Ok(page) => vec![Reply::Opened(Box::new(page))],
                Err(err) if status(&err) == Some(404) => vec![Reply::Missing { page_id }],
                Err(err) => vec![failed(err, Some(page_id))],
            }
        }
        Call::Create {
            campaign_id,
            parent_id,
            start,
        } => {
            let mut body = json!({ "parentId": parent_id, "kind": "page", "title": "" });
            match start {
                Start::Blank => {}
                Start::Content { icon, content } => {
                    body["icon"] = json!(icon);
                    body["content"] = content;
                }
                Start::Template(id) => body["templateId"] = json!(id),
                Start::Database => {
                    body["kind"] = json!("database");
                    body["icon"] = json!("🗃");
                }
            }
            match api
                .json(
                    "POST",
                    &format!("/api/campaigns/{campaign_id}/wiki/pages"),
                    Some(&body),
                )
                .and_then(|v| Ok(serde_json::from_value::<Page>(v)?))
            {
                Ok(page) => {
                    let mut out = vec![Reply::Created(Box::new(page))];
                    out.extend(reload(&campaign_id, Ok(Value::Null)));
                    out
                }
                Err(err) => vec![failed(err, None)],
            }
        }
        Call::Save { page_id, save } => {
            let body = json!({
                "version": save.version,
                "title": save.title,
                "icon": save.icon,
                "coverAssetId": save.cover_asset_id,
                "content": save.content,
                "force": save.force,
            });
            match api.json("PUT", &format!("/api/wiki/pages/{page_id}"), Some(&body)) {
                Ok(v) => vec![Reply::Saved {
                    page_id,
                    version: v["version"].as_i64().unwrap_or(save.version + 1),
                    refs: serde_json::from_value(v["refs"].clone()).unwrap_or_default(),
                }],
                Err(err) if status(&err) == Some(409) => vec![Reply::Conflict { page_id }],
                Err(err) if status(&err) == Some(404) => vec![Reply::Missing { page_id }],
                Err(err) => vec![failed(err, Some(page_id))],
            }
        }
        Call::Move {
            campaign_id,
            page_id,
            parent_id,
            index,
        } => {
            let body = json!({ "parentId": parent_id, "index": index });
            reload(
                &campaign_id,
                api.json(
                    "POST",
                    &format!("/api/wiki/pages/{page_id}/move"),
                    Some(&body),
                ),
            )
        }
        Call::Delete {
            campaign_id,
            page_id,
        } => reload(
            &campaign_id,
            api.json("DELETE", &format!("/api/wiki/pages/{page_id}"), None),
        ),
        Call::Restore { campaign_id, id } => reload(
            &campaign_id,
            api.json("POST", &format!("/api/wiki/trash/{id}/restore"), None),
        ),
        Call::Purge { campaign_id, id } => reload(
            &campaign_id,
            api.json("DELETE", &format!("/api/wiki/trash/{id}"), None),
        ),
        Call::EmptyTrash { campaign_id } => reload(
            &campaign_id,
            api.json(
                "DELETE",
                &format!("/api/campaigns/{campaign_id}/wiki/trash"),
                None,
            ),
        ),
        Call::Search {
            campaign_id,
            query,
            tag_id,
            seq,
        } => {
            let mut path = format!(
                "/api/campaigns/{campaign_id}/wiki/search?limit=20&q={}",
                encode(&query)
            );
            if let Some(tag) = tag_id {
                path.push_str(&format!("&tag={}", encode(&tag)));
            }
            match api
                .json("GET", &path, None)
                .and_then(|v| Ok(serde_json::from_value::<Vec<Hit>>(v)?))
            {
                Ok(hits) => vec![Reply::Found {
                    campaign_id,
                    seq,
                    hits,
                }],
                Err(err) => vec![failed(err, None)],
            }
        }
        Call::Mentions {
            campaign_id,
            query,
            seq,
        } => {
            let path = format!(
                "/api/campaigns/{campaign_id}/wiki/mention-search?q={}",
                encode(&query)
            );
            match api
                .json("GET", &path, None)
                .and_then(|v| Ok(serde_json::from_value::<Vec<MentionHit>>(v)?))
            {
                Ok(hits) => vec![Reply::MentionsFound { seq, hits }],
                Err(err) => vec![failed(err, None)],
            }
        }
        Call::Backlinks { page_id } => {
            match api
                .json("GET", &format!("/api/wiki/pages/{page_id}/backlinks"), None)
                .and_then(|v| Ok(serde_json::from_value::<Vec<PageRef>>(v)?))
            {
                Ok(pages) => vec![Reply::Backlinks { page_id, pages }],
                // A page deleted meanwhile has none to show.
                Err(err) if status(&err) == Some(404) => vec![],
                Err(err) => vec![failed(err, None)],
            }
        }
        Call::Database { page_id } => database(api, &page_id),
        Call::AddProperty {
            page_id,
            name,
            kind,
            options,
        } => {
            let mut body = json!({ "name": name, "type": kind });
            if let Some(o) = options {
                body["options"] = o;
            }
            let path = format!("/api/wiki/databases/{page_id}/properties");
            changed(api, &page_id, api.json("POST", &path, Some(&body)))
        }
        Call::PatchProperty {
            page_id,
            property_id,
            name,
            options,
            position,
        } => {
            let mut body = json!({});
            if let Some(n) = name {
                body["name"] = json!(n);
            }
            if let Some(o) = options {
                body["options"] = o;
            }
            if let Some(p) = position {
                body["position"] = json!(p);
            }
            let path = format!("/api/wiki/properties/{property_id}");
            changed(api, &page_id, api.json("PATCH", &path, Some(&body)))
        }
        Call::DeleteProperty {
            page_id,
            property_id,
        } => {
            let path = format!("/api/wiki/properties/{property_id}");
            changed(api, &page_id, api.json("DELETE", &path, None))
        }
        Call::AddView {
            page_id,
            name,
            kind,
        } => {
            let body = json!({ "name": name, "kind": kind });
            let path = format!("/api/wiki/databases/{page_id}/views");
            changed(api, &page_id, api.json("POST", &path, Some(&body)))
        }
        Call::PatchView {
            page_id,
            view_id,
            name,
            config,
            position,
        } => {
            let mut body = json!({});
            if let Some(n) = name {
                body["name"] = json!(n);
            }
            if let Some(c) = config {
                body["config"] = c;
            }
            if let Some(p) = position {
                body["position"] = json!(p);
            }
            match api.json("PATCH", &format!("/api/wiki/views/{view_id}"), Some(&body)) {
                Ok(_) => Vec::new(),
                Err(err) => changed(api, &page_id, Err(err)),
            }
        }
        Call::DeleteView { page_id, view_id } => {
            let path = format!("/api/wiki/views/{view_id}");
            changed(api, &page_id, api.json("DELETE", &path, None))
        }
        Call::CreateRecord {
            campaign_id,
            page_id,
        } => {
            let body = json!({ "parentId": page_id, "kind": "page", "title": "" });
            let path = format!("/api/campaigns/{campaign_id}/wiki/pages");
            let mut out = changed(api, &page_id, api.json("POST", &path, Some(&body)));
            out.extend(reload(&campaign_id, Ok(Value::Null)));
            out
        }
        Call::SetProps {
            page_id,
            record_id,
            props,
        } => {
            #[derive(Deserialize)]
            struct Props {
                props: serde_json::Map<String, Value>,
            }
            let body = json!({ "props": props });
            match api
                .json(
                    "PATCH",
                    &format!("/api/wiki/pages/{record_id}/props"),
                    Some(&body),
                )
                .and_then(|v| Ok(serde_json::from_value::<Props>(v)?))
            {
                Ok(p) => vec![Reply::Props {
                    page_id,
                    record_id,
                    props: p.props,
                }],
                // Refused: the database as it is puts the cell back.
                Err(err) => {
                    let mut out = vec![failed(err, None)];
                    out.extend(database(api, &page_id));
                    out
                }
            }
        }
        Call::SetTags {
            campaign_id,
            page_id,
            names,
        } => {
            #[derive(Deserialize)]
            struct Tags {
                tags: Vec<Tag>,
            }
            let body = json!({ "names": names });
            match api
                .json(
                    "PUT",
                    &format!("/api/wiki/pages/{page_id}/tags"),
                    Some(&body),
                )
                .and_then(|v| Ok(serde_json::from_value::<Tags>(v)?))
            {
                Ok(t) => {
                    let mut out = vec![Reply::Tagged {
                        page_id,
                        tags: t.tags,
                    }];
                    out.extend(reload(&campaign_id, Ok(Value::Null)));
                    out
                }
                Err(err) if status(&err) == Some(404) => vec![Reply::Missing { page_id }],
                Err(err) => vec![failed(err, None)],
            }
        }
        Call::RenameTag {
            campaign_id,
            tag_id,
            name,
            merge,
        } => {
            let body = json!({ "name": name, "merge": merge });
            match api.json("PATCH", &format!("/api/wiki/tags/{tag_id}"), Some(&body)) {
                Err(err) if status(&err) == Some(409) => vec![Reply::TagTaken { tag_id, name }],
                done => reload(&campaign_id, done),
            }
        }
        Call::DeleteTag {
            campaign_id,
            tag_id,
        } => reload(
            &campaign_id,
            api.json("DELETE", &format!("/api/wiki/tags/{tag_id}"), None),
        ),
        Call::SaveTemplate {
            campaign_id,
            page_id,
            name,
        } => {
            let body = json!({ "fromPageId": page_id, "name": name });
            reload(
                &campaign_id,
                api.json(
                    "POST",
                    &format!("/api/campaigns/{campaign_id}/wiki/templates"),
                    Some(&body),
                ),
            )
        }
        Call::RenameTemplate {
            campaign_id,
            template_id,
            name,
        } => {
            let body = json!({ "name": name });
            reload(
                &campaign_id,
                api.json(
                    "PATCH",
                    &format!("/api/wiki/templates/{template_id}"),
                    Some(&body),
                ),
            )
        }
        Call::DeleteTemplate {
            campaign_id,
            template_id,
        } => reload(
            &campaign_id,
            api.json(
                "DELETE",
                &format!("/api/wiki/templates/{template_id}"),
                None,
            ),
        ),
    }
}

/// A query string value, percent-encoded.
fn failed(err: anyhow::Error, page_id: Option<String>) -> Reply {
    eprintln!("wiki: {err:#}");
    Reply::Failed {
        code: code(&err),
        page_id,
    }
}

fn database(api: &Api, page_id: &str) -> Vec<Reply> {
    match api
        .json("GET", &format!("/api/wiki/databases/{page_id}"), None)
        .and_then(|v| Ok(serde_json::from_value::<super::db::Database>(v)?))
    {
        Ok(db) => vec![Reply::Database {
            page_id: page_id.to_owned(),
            db: Box::new(db),
        }],
        Err(err) if status(&err) == Some(404) => vec![Reply::Missing {
            page_id: page_id.to_owned(),
        }],
        Err(err) => vec![failed(err, None)],
    }
}

/// After a change to a database: the error if any, and the database anew.
fn changed(api: &Api, page_id: &str, result: Result<Value>) -> Vec<Reply> {
    let mut out = Vec::new();
    if let Err(err) = result {
        out.push(failed(err, None));
    }
    out.extend(database(api, page_id));
    out
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_encoded() {
        assert_eq!(encode("a b#тег"), "a%20b%23%D1%82%D0%B5%D0%B3");
    }
}
