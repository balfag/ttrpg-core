//! Background worker that owns the embedded server and talks to it, so the
//! UI thread never blocks on processes or HTTP.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use eframe::egui;

use crate::api::{Api, Campaign, Character, ChatAction, ChatMessage};
use crate::paths::DataDirs;
use crate::server::ServerProcess;
use crate::system::engine::Values;

/// Requests from the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    CreateCampaign(String),
    /// Load the characters and the chat of a campaign.
    OpenCampaign(String),
    SetSystem {
        campaign_id: String,
        system_id: String,
    },
    CreateCharacter {
        campaign_id: String,
        system_id: String,
        name: String,
        values: Values,
    },
    SaveCharacter {
        id: String,
        name: String,
        values: Values,
    },
    DeleteCharacter(String),
    PostAction {
        campaign_id: String,
        action: ChatAction,
    },
}

/// Results for the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The server runs, the GM is signed in, here are the campaigns.
    Ready(Vec<Campaign>),
    /// Starting failed; the message is for the details line.
    StartFailed(String),
    CampaignCreated(Campaign),
    /// A request failed; the code is the server's error code or "network".
    RequestFailed {
        code: String,
    },
    CampaignOpened {
        campaign_id: String,
        characters: Vec<Character>,
        chat: Vec<ChatMessage>,
    },
    CampaignChanged(Campaign),
    CharacterSaved(Character),
    CharacterDeleted(String),
    ChatPosted(Box<ChatMessage>),
    /// A request about a campaign's table failed.
    TableFailed {
        code: String,
    },
}

pub struct Backend {
    requests: Option<Sender<Request>>,
    updates: Receiver<Update>,
    worker: Option<JoinHandle<()>>,
}

impl Backend {
    /// Starts the server on a worker thread. `ctx` is repainted on every update.
    pub fn start(dirs: DataDirs, ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel();
        let (upd_tx, upd_rx) = mpsc::channel();
        let worker_tx = upd_tx.clone();
        let worker = thread::Builder::new()
            .name("backend".into())
            .spawn(move || run(&dirs, &req_rx, &worker_tx, &ctx))
            .ok();
        if worker.is_none() {
            let _ = upd_tx.send(Update::StartFailed(
                "could not start a worker thread".into(),
            ));
        }
        Self {
            requests: Some(req_tx),
            updates: upd_rx,
            worker,
        }
    }

    pub fn send(&self, request: Request) {
        if let Some(tx) = &self.requests {
            let _ = tx.send(request);
        }
    }

    /// Updates that arrived since the last call.
    pub fn poll(&self) -> Vec<Update> {
        let mut out = Vec::new();
        loop {
            match self.updates.try_recv() {
                Ok(update) => out.push(update),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
            }
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // Closing the request channel ends the worker loop, which drops the
        // server process and so stops the server.
        drop(self.requests.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(
    dirs: &DataDirs,
    requests: &Receiver<Request>,
    updates: &Sender<Update>,
    ctx: &egui::Context,
) {
    let send = |update: Update| {
        let _ = updates.send(update);
        ctx.request_repaint();
    };

    let (_server, api) = match connect(dirs) {
        Ok((server, api, campaigns)) => {
            send(Update::Ready(campaigns));
            (server, api)
        }
        Err(err) => {
            send(Update::StartFailed(format!("{err:#}")));
            return;
        }
    };

    while let Ok(request) = requests.recv() {
        let table_failed = |err: anyhow::Error| {
            eprintln!("table request: {err:#}");
            Update::TableFailed {
                code: error_code(&err),
            }
        };
        let update = match request {
            Request::CreateCampaign(name) => match api.create_campaign(&name) {
                Ok(campaign) => Update::CampaignCreated(campaign),
                Err(err) => Update::RequestFailed {
                    code: error_code(&err),
                },
            },
            Request::OpenCampaign(campaign_id) => {
                match api
                    .characters(&campaign_id)
                    .and_then(|characters| Ok((characters, api.chat(&campaign_id)?)))
                {
                    Ok((characters, chat)) => Update::CampaignOpened {
                        campaign_id,
                        characters,
                        chat,
                    },
                    Err(err) => table_failed(err),
                }
            }
            Request::SetSystem {
                campaign_id,
                system_id,
            } => api
                .set_campaign_system(&campaign_id, &system_id)
                .map_or_else(table_failed, Update::CampaignChanged),
            Request::CreateCharacter {
                campaign_id,
                system_id,
                name,
                values,
            } => api
                .create_character(&campaign_id, &system_id, &name, &values)
                .map_or_else(table_failed, Update::CharacterSaved),
            Request::SaveCharacter { id, name, values } => api
                .update_character(&id, &name, &values)
                .map_or_else(table_failed, Update::CharacterSaved),
            Request::DeleteCharacter(id) => match api.delete_character(&id) {
                Ok(()) => Update::CharacterDeleted(id),
                Err(err) => table_failed(err),
            },
            Request::PostAction {
                campaign_id,
                action,
            } => api
                .post_action(&campaign_id, &action)
                .map_or_else(table_failed, |m| Update::ChatPosted(Box::new(m))),
        };
        send(update);
    }
}

fn connect(dirs: &DataDirs) -> Result<(ServerProcess, Api, Vec<Campaign>)> {
    let (server, ready) = ServerProcess::start(dirs)?;
    let mut api = Api::new(&ready.base_url);
    match (&ready.setup_token, &ready.gm_token) {
        (Some(token), _) => api.setup(token).context("create the GM account")?,
        (None, Some(token)) => api.redeem_gm_token(token).context("sign in as the GM")?,
        (None, None) => anyhow::bail!("the server gave no sign-in token"),
    }
    let campaigns = api.campaigns()?;
    Ok((server, api, campaigns))
}

fn error_code(err: &anyhow::Error) -> String {
    err.downcast_ref::<crate::api::ApiError>()
        .map_or_else(|| "network".to_owned(), |e| e.code.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the real embedded server twice in a temporary folder: the first
    /// run creates the GM account, the second signs in with the GM token.
    #[test]
    fn embedded_server_round_trip() {
        let base = std::env::temp_dir().join(format!("ttrpg-core-backend-{}", std::process::id()));
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();

        let (server, api, campaigns) = connect(&dirs).expect("first start");
        assert!(campaigns.is_empty());
        let created = api.create_campaign("  Башня Алого Пламени ").unwrap();
        assert_eq!(created.name, "Башня Алого Пламени");
        let err = api.create_campaign("   ").unwrap_err();
        assert_eq!(error_code(&err), "bad_request");
        drop(server);

        let (_server, _api, campaigns) = connect(&dirs).expect("second start");
        assert_eq!(campaigns.len(), 1);
        assert_eq!(campaigns[0].id, created.id);
        drop(_server);

        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Waits for the next update from the worker.
    fn next(backend: &Backend) -> Update {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if let Some(u) = backend.poll().into_iter().next() {
                return u;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no update from the worker"
            );
            thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The campaign table flow the panel drives, through the worker and the
    /// real embedded server: system, characters, an action in the chat.
    #[test]
    fn campaign_table_through_the_worker() {
        use crate::system::dice::{Die, Roll};
        use crate::system::package::Value;

        let base =
            std::env::temp_dir().join(format!("ttrpg-core-table-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        let backend = Backend::start(dirs, egui::Context::default());
        assert!(matches!(next(&backend), Update::Ready(_)));

        backend.send(Request::CreateCampaign("Стол".into()));
        let Update::CampaignCreated(campaign) = next(&backend) else {
            panic!("campaign")
        };
        assert_eq!(campaign.system_id, None);
        backend.send(Request::SetSystem {
            campaign_id: campaign.id.clone(),
            system_id: "example".into(),
        });
        let Update::CampaignChanged(changed) = next(&backend) else {
            panic!("system")
        };
        assert_eq!(changed.system_id.as_deref(), Some("example"));

        let values = Values::from([("name".to_owned(), Value::Text("Ия".into()))]);
        backend.send(Request::CreateCharacter {
            campaign_id: campaign.id.clone(),
            system_id: "example".into(),
            name: "Ия".into(),
            values,
        });
        let Update::CharacterSaved(ch) = next(&backend) else {
            panic!("create")
        };
        let mut values = ch.values.clone();
        values.insert("body".into(), Value::Number(4.0));
        values.insert("shield".into(), Value::Bool(true));
        backend.send(Request::SaveCharacter {
            id: ch.id.clone(),
            name: "Ия Быстрая".into(),
            values,
        });
        let Update::CharacterSaved(saved) = next(&backend) else {
            panic!("save")
        };
        assert_eq!(saved.name, "Ия Быстрая");
        assert_eq!(saved.values["body"], Value::Number(4.0));
        assert_eq!(saved.values["shield"], Value::Bool(true));

        let action = ChatAction {
            system_id: "example".into(),
            action_id: "attack".into(),
            label: "Удар".into(),
            character: saved.name.clone(),
            lines: vec!["Ия бьёт".into()],
            rolls: vec![Roll {
                expr: "1d20+2".into(),
                total: 19,
                dice: vec![Die {
                    sides: 20,
                    value: 17,
                    kept: true,
                }],
            }],
        };
        backend.send(Request::PostAction {
            campaign_id: campaign.id.clone(),
            action: action.clone(),
        });
        let Update::ChatPosted(posted) = next(&backend) else {
            panic!("post")
        };
        assert_eq!(posted.action.as_ref(), Some(&action));

        // Reopening the campaign brings everything back.
        backend.send(Request::OpenCampaign(campaign.id.clone()));
        let Update::CampaignOpened {
            characters, chat, ..
        } = next(&backend)
        else {
            panic!("open")
        };
        assert_eq!(characters, vec![saved.clone()]);
        assert_eq!(chat.len(), 1);
        assert_eq!(chat[0].action.as_ref(), Some(&action));

        backend.send(Request::DeleteCharacter(saved.id.clone()));
        assert!(matches!(next(&backend), Update::CharacterDeleted(id) if id == saved.id));
        backend.send(Request::SaveCharacter {
            id: saved.id,
            name: "x".into(),
            values: Values::new(),
        });
        assert!(matches!(next(&backend), Update::TableFailed { .. }));

        drop(backend);
        let _ = std::fs::remove_dir_all(&base);
    }
}
