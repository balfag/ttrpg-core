//! The wiki's requests to the server (docs/architecture/protocol.md, "Вики"),
//! run on the backend worker.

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
    pub path: Vec<PageRef>,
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
    /// The tree and the trash.
    Load {
        campaign_id: String,
    },
    Open {
        page_id: String,
    },
    Create {
        campaign_id: String,
        parent_id: Option<String>,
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
    Search {
        campaign_id: String,
        query: String,
        seq: u64,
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
    },
    Opened(Box<Page>),
    /// A new page; the tree is reloaded alongside.
    Created(Box<Page>),
    Saved {
        page_id: String,
        version: i64,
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
    Ok(Reply::Loaded {
        campaign_id: campaign_id.to_owned(),
        tree: tree.pages,
        trash,
    })
}

/// Runs a call and answers it; a change to the tree answers with the tree.
pub fn perform(api: &Api, call: Call) -> Vec<Reply> {
    let failed = |err: anyhow::Error, page_id: Option<String>| {
        eprintln!("wiki: {err:#}");
        Reply::Failed {
            code: code(&err),
            page_id,
        }
    };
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
        } => {
            let body = json!({ "parentId": parent_id, "kind": "page", "title": "" });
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
            seq,
        } => {
            let path = format!(
                "/api/campaigns/{campaign_id}/wiki/search?limit=20&q={}",
                encode(&query)
            );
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
    }
}

/// A query string value, percent-encoded.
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
