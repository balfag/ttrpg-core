//! Background worker that owns the embedded server and talks to it, so the
//! UI thread never blocks on processes or HTTP.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use eframe::egui;

use crate::api::{Api, Campaign, Character, ChatAction, ChatMessage};
use crate::identity::Identity;
use crate::invite::Invite;
use crate::paths::DataDirs;
use crate::remote::{self, JoinError, Joined};
use crate::server::{Exposure, ServerProcess};
use crate::system::engine::Values;

/// Port the server tries first when the GM opens a game to the network, so
/// the address and firewall rules stay the same from game to game.
pub const LAN_PORT: u16 = 7777;

/// Requests from the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// A new campaign, with its game system if one is chosen.
    CreateCampaign {
        name: String,
        system_id: Option<String>,
    },
    /// The GM's own table of a campaign: a game session on the local-only
    /// server, so scenes and the map work before the game opens to players.
    OpenTable {
        campaign_id: String,
    },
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
    /// Give a character to a participant; `""` gives it back to the GM.
    SetOwner {
        id: String,
        player_id: String,
    },
    PostAction {
        campaign_id: String,
        action: ChatAction,
    },
    /// Open the server to the network and start a game in this campaign.
    HostGame {
        campaign_id: String,
    },
    /// End the game and close the server to the network again.
    EndGame,
    Wiki(crate::wiki::net::Call),
}

/// A game the GM is running for players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosting {
    pub campaign_id: String,
    pub invite: Invite,
    /// Addresses of this computer, best first; the invite uses the first.
    pub hosts: Vec<String>,
    /// How the GM's own client reaches the server for the live table.
    pub local: LocalAccess,
}

/// The GM's table of a campaign that is not open to players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableAccess {
    pub campaign_id: String,
    pub local: LocalAccess,
}

/// The loopback address and the GM's session cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAccess {
    pub authority: String,
    pub cookie: String,
}

/// Results for the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The GM's own table is up (see [`Request::OpenTable`]).
    TableReady(Box<TableAccess>),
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
    Hosting(Box<Hosting>),
    /// Hosting failed; "no_lan" when this computer has no network address.
    HostFailed {
        code: String,
    },
    GameEnded,
    Wiki(crate::wiki::net::Reply),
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

/// Joins a GM's game on a thread of its own; the result arrives on the
/// returned channel and `ctx` is repainted.
pub fn join_game(
    identity: Identity,
    invite: Invite,
    display_name: String,
    ctx: egui::Context,
) -> Receiver<Result<Joined, JoinError>> {
    let (tx, rx) = mpsc::channel();
    let worker_tx = tx.clone();
    let spawned = thread::Builder::new().name("join".into()).spawn(move || {
        let _ = worker_tx.send(remote::join(&identity, &invite, &display_name));
        ctx.request_repaint();
    });
    if spawned.is_err() {
        let _ = tx.send(Err(JoinError::Other("could not start a thread".into())));
    }
    rx
}

/// The running server and the GM's session with it.
struct Host {
    /// `None` only for a moment while the server restarts.
    server: Option<ServerProcess>,
    api: Api,
    cert_sha256: Option<String>,
    exposure: Exposure,
    /// Id of the game session the GM is running.
    game: Option<String>,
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

    let started = connect(dirs, Exposure::Local).and_then(|host| {
        let campaigns = host.api.campaigns()?;
        Ok((host, campaigns))
    });
    let mut host = match started {
        Ok((host, campaigns)) => {
            send(Update::Ready(campaigns));
            host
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
        let api = &host.api;
        let update = match request {
            Request::CreateCampaign { name, system_id } => {
                // A campaign made but left without its system is still made:
                // its table lets the GM choose the system.
                let created = api.create_campaign(&name).map(|c| match &system_id {
                    Some(system) => api.set_campaign_system(&c.id, system).unwrap_or(c),
                    None => c,
                });
                match created {
                    Ok(campaign) => Update::CampaignCreated(campaign),
                    Err(err) => Update::RequestFailed {
                        code: error_code(&err),
                    },
                }
            }
            Request::OpenTable { campaign_id } => match open_table(&mut host, &campaign_id) {
                Ok(access) => Update::TableReady(Box::new(access)),
                Err(err) => {
                    eprintln!("open table: {err:#}");
                    Update::TableFailed {
                        code: error_code(&err),
                    }
                }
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
            Request::SetOwner { id, player_id } => api
                .set_character_owner(&id, &player_id)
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
            Request::HostGame { campaign_id } => match host_game(dirs, &mut host, &campaign_id) {
                Ok(hosting) => Update::Hosting(Box::new(hosting)),
                Err(err) => {
                    eprintln!("host game: {err:#}");
                    Update::HostFailed {
                        code: error_code(&err),
                    }
                }
            },
            Request::EndGame => {
                if let Err(err) = end_game(dirs, &mut host) {
                    send(Update::StartFailed(format!("{err:#}")));
                    return;
                }
                Update::GameEnded
            }
            Request::Wiki(call) => {
                for reply in crate::wiki::net::perform(api, call) {
                    send(Update::Wiki(reply));
                }
                continue;
            }
        };
        send(update);
    }
}

/// Starts a game session on the server as it is (local-only unless a game
/// is open to players) for the GM's own table.
fn open_table(host: &mut Host, campaign_id: &str) -> Result<TableAccess> {
    let session = host.api.start_game_session(campaign_id)?;
    host.game = Some(session.id);
    Ok(TableAccess {
        campaign_id: campaign_id.to_owned(),
        local: LocalAccess {
            authority: host.api.authority().to_owned(),
            cookie: host.api.cookie().context("no GM session")?.to_owned(),
        },
    })
}

/// Opens the server to the network if needed and starts a game session.
fn host_game(dirs: &DataDirs, host: &mut Host, campaign_id: &str) -> Result<Hosting> {
    if host.exposure == Exposure::Local {
        // Another program may hold the preferred port; any port works
        // because the invite carries it.
        if let Err(err) = restart(dirs, host, Exposure::Lan { port: LAN_PORT }) {
            eprintln!("port {LAN_PORT}: {err:#}");
            restart(dirs, host, Exposure::Lan { port: 0 })?;
        }
    }
    let hosts = host.api.lan_hosts()?;
    if hosts.is_empty() {
        return Err(NoLan.into());
    }
    let session = host.api.start_game_session(campaign_id)?;
    host.game = Some(session.id);
    let cert = host
        .cert_sha256
        .as_deref()
        .context("the server gave no certificate fingerprint")?;
    let invite = Invite::from_link(&session.link, cert)
        .context("the server gave a game link that is not an invite")?;
    let local = LocalAccess {
        authority: host.api.authority().to_owned(),
        cookie: host.api.cookie().context("no GM session")?.to_owned(),
    };
    Ok(Hosting {
        campaign_id: campaign_id.to_owned(),
        invite: invite.with_host(&hosts[0]),
        hosts,
        local,
    })
}

/// Ends the running game and closes the server to the network.
fn end_game(dirs: &DataDirs, host: &mut Host) -> Result<()> {
    if let Some(id) = host.game.take()
        && let Err(err) = host.api.end_game_session(&id)
    {
        eprintln!("end game: {err:#}");
    }
    if host.exposure == Exposure::Local {
        return Ok(());
    }
    restart(dirs, host, Exposure::Local)
}

#[derive(Debug)]
struct NoLan;

impl std::fmt::Display for NoLan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("this computer has no network address")
    }
}

impl std::error::Error for NoLan {}

/// Replaces the running server with one exposed as asked. If that fails, a
/// local server comes back so the GM keeps their campaigns; only when that
/// fails too is the error the caller's to handle with no server running.
fn restart(dirs: &DataDirs, host: &mut Host, exposure: Exposure) -> Result<()> {
    // The old server must let go of the database and port first.
    drop(host.server.take());
    match connect(dirs, exposure) {
        Ok(new) => {
            *host = new;
            Ok(())
        }
        Err(err) => {
            if exposure != Exposure::Local {
                *host = connect(dirs, Exposure::Local)?;
            }
            Err(err)
        }
    }
}

fn connect(dirs: &DataDirs, exposure: Exposure) -> Result<Host> {
    let (server, ready) = ServerProcess::start(dirs, exposure)?;
    let mut api = Api::new(&ready.base_url);
    match (&ready.setup_token, &ready.gm_token) {
        (Some(token), _) => api.setup(token).context("create the GM account")?,
        (None, Some(token)) => api.redeem_gm_token(token).context("sign in as the GM")?,
        (None, None) => anyhow::bail!("the server gave no sign-in token"),
    }
    Ok(Host {
        server: Some(server),
        api,
        cert_sha256: ready.cert_sha256,
        exposure,
        game: None,
    })
}

fn error_code(err: &anyhow::Error) -> String {
    if err.downcast_ref::<NoLan>().is_some() {
        return "no_lan".to_owned();
    }
    err.downcast_ref::<crate::api::ApiError>()
        .map_or_else(|| "network".to_owned(), |e| e.code.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the real embedded server in a temporary folder: the first run
    /// creates the GM account, a restart signs in with the GM token, then the
    /// GM opens a game to the LAN and a player joins it with an invite.
    #[test]
    fn embedded_server_round_trip() {
        let base = std::env::temp_dir().join(format!("ttrpg-core-backend-{}", std::process::id()));
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();

        let host = connect(&dirs, Exposure::Local).expect("first start");
        assert!(host.api.campaigns().unwrap().is_empty());
        let created = host.api.create_campaign("  Башня Алого Пламени ").unwrap();
        assert_eq!(created.name, "Башня Алого Пламени");
        let err = host.api.create_campaign("   ").unwrap_err();
        assert_eq!(error_code(&err), "bad_request");
        drop(host);

        let mut host = connect(&dirs, Exposure::Local).expect("second start");
        let campaigns = host.api.campaigns().unwrap();
        assert_eq!(campaigns.len(), 1);
        assert_eq!(campaigns[0].id, created.id);
        wiki_through_the_server(&host, &created.id);

        match host_game(&dirs, &mut host, &created.id) {
            Ok(hosting) => join_and_end(&dirs, &mut host, &hosting),
            // A runner without a network interface cannot host; the rest of
            // the round trip still ran.
            Err(err) if error_code(&err) == "no_lan" => {}
            Err(err) => panic!("host game: {err:#}"),
        }
        drop(host);

        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Built-in templates pass the server's checks; tags and the GM's
    /// templates go there and back.
    fn wiki_through_the_server(host: &Host, campaign_id: &str) {
        use crate::i18n::Lang;
        use crate::wiki::doc;
        use crate::wiki::net::{Call, Reply, Start, perform};
        use crate::wiki::templates::Builtin;
        let cid = campaign_id.to_owned();
        let mut page = None;
        for t in Builtin::ALL {
            for lang in [Lang::Ru, Lang::En] {
                let replies = perform(
                    &host.api,
                    Call::Create {
                        campaign_id: cid.clone(),
                        parent_id: None,
                        start: Start::Content {
                            icon: t.icon().into(),
                            content: doc::to_json(&t.blocks(lang)),
                        },
                    },
                );
                let Some(Reply::Created(p)) = replies.first() else {
                    panic!("{t:?} {lang:?}: {replies:?}");
                };
                assert_eq!(doc::from_json(&p.content).unwrap(), t.blocks(lang));
                page = Some(p.id.clone());
            }
        }
        let page = page.unwrap();
        let replies = perform(
            &host.api,
            Call::SetTags {
                campaign_id: cid.clone(),
                page_id: page.clone(),
                names: vec!["Нежить".into(), " нежить ".into(), "Склеп".into()],
            },
        );
        let Some(Reply::Tagged { tags, .. }) = replies.first() else {
            panic!("{replies:?}");
        };
        assert_eq!(tags.len(), 2);
        let Some(Reply::Loaded { tags, .. }) = replies.last() else {
            panic!("{replies:?}");
        };
        let crypt = tags.iter().find(|t| t.name == "Склеп").unwrap().id.clone();
        let replies = perform(
            &host.api,
            Call::RenameTag {
                campaign_id: cid.clone(),
                tag_id: crypt.clone(),
                name: "НЕЖИТЬ".into(),
                merge: false,
            },
        );
        assert!(
            matches!(&replies[..], [Reply::TagTaken { .. }]),
            "{replies:?}"
        );
        let replies = perform(
            &host.api,
            Call::RenameTag {
                campaign_id: cid.clone(),
                tag_id: crypt,
                name: "НЕЖИТЬ".into(),
                merge: true,
            },
        );
        let Some(Reply::Loaded { tags, .. }) = replies.last() else {
            panic!("{replies:?}");
        };
        assert_eq!(tags.len(), 1);
        let replies = perform(
            &host.api,
            Call::Search {
                campaign_id: cid.clone(),
                query: String::new(),
                tag_id: Some(tags[0].id.clone()),
                seq: 1,
            },
        );
        assert!(
            matches!(&replies[..], [Reply::Found { hits, .. }] if hits.len() == 1 && hits[0].id == page),
            "{replies:?}"
        );
        let replies = perform(
            &host.api,
            Call::SaveTemplate {
                campaign_id: cid.clone(),
                page_id: page,
                name: "Квест на нежить".into(),
            },
        );
        let Some(Reply::Loaded { templates, .. }) = replies.last() else {
            panic!("{replies:?}");
        };
        let replies = perform(
            &host.api,
            Call::Create {
                campaign_id: cid,
                parent_id: None,
                start: Start::Template(templates[0].id.clone()),
            },
        );
        assert!(
            matches!(replies.first(), Some(Reply::Created(p)) if p.icon == "📜"),
            "{replies:?}"
        );
        crate::wiki::db::script(campaign_id, |call| perform(&host.api, call));
    }

    fn join_and_end(dirs: &DataDirs, host: &mut Host, hosting: &Hosting) {
        assert!(matches!(host.exposure, Exposure::Lan { .. }));
        let invite = Invite::parse(&hosting.invite.to_text()).expect("the invite parses");
        let player = Identity {
            id: "5f1c2b3a-0000-4000-8000-000000000001".into(),
        };

        let joined = remote::join(&player, &invite, "Арвен").expect("first join registers");
        assert_eq!(joined.campaign_name, "Башня Алого Пламени");
        let again = remote::join(&player, &invite, "ignored").expect("second join signs in");
        assert_eq!(again.campaign_name, "Башня Алого Пламени");

        let mut forged = invite.clone();
        forged.cert_sha256[0] ^= 1;
        assert_eq!(
            remote::join(&player, &forged, "Арвен").err(),
            Some(JoinError::Certificate)
        );
        let other = Identity {
            id: "5f1c2b3a-0000-4000-8000-000000000002".into(),
        };
        assert_eq!(
            remote::join(&other, &invite, " ").err(),
            Some(JoinError::BadName)
        );

        let id = host.game.clone().unwrap();
        host.api.end_game_session(&id).unwrap();
        assert_eq!(
            remote::join(&player, &invite, "Арвен").err(),
            Some(JoinError::NoActiveGame)
        );

        end_game(dirs, host).expect("back to local");
        assert_eq!(host.exposure, Exposure::Local);
        assert_eq!(
            remote::join(&player, &invite, "Арвен").err(),
            Some(JoinError::Unreachable)
        );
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

    /// A campaign made with its system; the GM's own table works on the
    /// local-only server, with no game open to players.
    #[test]
    fn private_table_through_the_worker() {
        use crate::live::{Live, Target};
        use crate::ui::play::LiveState;

        let base = std::env::temp_dir().join(format!("ttrpg-core-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        let ctx = egui::Context::default();
        let backend = Backend::start(dirs, ctx.clone());
        assert!(matches!(next(&backend), Update::Ready(_)));
        backend.send(Request::CreateCampaign {
            name: "Башня".into(),
            system_id: Some("example".into()),
        });
        let Update::CampaignCreated(campaign) = next(&backend) else {
            panic!("campaign")
        };
        assert_eq!(campaign.system_id.as_deref(), Some("example"));
        backend.send(Request::OpenTable {
            campaign_id: campaign.id.clone(),
        });
        let Update::TableReady(access) = next(&backend) else {
            panic!("table")
        };
        assert_eq!(access.campaign_id, campaign.id);
        assert!(access.local.authority.starts_with("127.0.0.1"));
        let mut gm = LiveState::new(Live::connect(
            Target::Local {
                authority: access.local.authority.clone(),
                cookie: access.local.cookie.clone(),
            },
            ctx,
        ));
        gm.live.create_scene("Подвал");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while gm.map.scene.as_ref().is_none_or(|s| s.name != "Подвал") {
            assert!(
                std::time::Instant::now() < deadline,
                "no scene: {:?}",
                gm.notice
            );
            gm.update(crate::i18n::Lang::Ru);
            thread::sleep(std::time::Duration::from_millis(20));
        }
        drop(gm);
        drop(backend);
        let _ = std::fs::remove_dir_all(&base);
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

        backend.send(Request::CreateCampaign {
            name: "Стол".into(),
            system_id: None,
        });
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

    /// Waits until `live` sends an event matching `want`.
    fn wait_live(
        live: &crate::live::Live,
        what: &str,
        want: impl Fn(&crate::live::LiveEvent) -> bool,
    ) -> crate::live::LiveEvent {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            for e in live.poll() {
                if want(&e) {
                    return e;
                }
            }
            assert!(std::time::Instant::now() < deadline, "no {what}");
            thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The whole first slice through the worker and real sockets: the GM
    /// opens a campaign to the network, a player joins with the invite, both
    /// see each other's chat live, and ending the game ends the player's view.
    #[test]
    fn gm_and_player_chat_live() {
        use crate::live::{Ended, Live, LiveEvent, Target};

        let base = std::env::temp_dir().join(format!("ttrpg-core-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        let ctx = egui::Context::default();
        let backend = Backend::start(dirs, ctx.clone());
        assert!(matches!(next(&backend), Update::Ready(_)));
        backend.send(Request::CreateCampaign {
            name: "Башня".into(),
            system_id: None,
        });
        let Update::CampaignCreated(campaign) = next(&backend) else {
            panic!("campaign")
        };

        backend.send(Request::HostGame {
            campaign_id: campaign.id.clone(),
        });
        let hosting = match next(&backend) {
            Update::Hosting(h) => h,
            // A runner without a network interface cannot host.
            Update::HostFailed { code } if code == "no_lan" => return,
            other => panic!("host: {other:?}"),
        };
        let mut gm = Live::connect(
            Target::Local {
                authority: hosting.local.authority.clone(),
                cookie: hosting.local.cookie.clone(),
            },
            ctx.clone(),
        );
        let LiveEvent::Snapshot(snap) =
            wait_live(&gm, "gm snapshot", |e| matches!(e, LiveEvent::Snapshot(_)))
        else {
            unreachable!()
        };
        assert!(snap.is_gm);
        assert_eq!(snap.campaign_name.as_deref(), Some("Башня"));

        // The player pastes the invite text the GM copied.
        let invite = Invite::parse(&hosting.invite.to_text()).unwrap();
        let player = Identity {
            id: "5f1c2b3a-0000-4000-8000-0000000000aa".into(),
        };
        let joined = remote::join(&player, &invite, "Арвен").expect("join");
        let mut me = Live::connect(Target::Remote(Box::new(joined.remote)), ctx.clone());
        let LiveEvent::Snapshot(snap) = wait_live(&me, "player snapshot", |e| {
            matches!(e, LiveEvent::Snapshot(_))
        }) else {
            unreachable!()
        };
        assert!(!snap.is_gm);
        assert!(snap.players.iter().any(|p| p.display_name == "Арвен"));
        let my_id = snap.player_id.clone().unwrap();

        me.say("Привет, мастер");
        let LiveEvent::Chat(m) = wait_live(&gm, "player's line at the GM", |e| {
            matches!(e, LiveEvent::Chat(_))
        }) else {
            unreachable!()
        };
        assert_eq!(m.text.as_deref(), Some("Привет, мастер"));
        assert_eq!(m.author_player_id.as_deref(), Some(my_id.as_str()));

        me.say("/r 2d6+1");
        let LiveEvent::Chat(m) = wait_live(
            &gm,
            "player's roll at the GM",
            |e| matches!(e, LiveEvent::Chat(m) if m.kind == "roll"),
        ) else {
            unreachable!()
        };
        let total = m.roll.unwrap().result.unwrap().total;
        assert!((3..=13).contains(&total), "{total}");

        // A sheet action of the GM reaches the player.
        let action = ChatAction {
            system_id: "example".into(),
            action_id: "rest".into(),
            label: "Отдых".into(),
            character: "Ия".into(),
            lines: vec!["Ия отдыхает".into()],
            rolls: Vec::new(),
        };
        backend.send(Request::PostAction {
            campaign_id: campaign.id.clone(),
            action: action.clone(),
        });
        assert!(matches!(next(&backend), Update::ChatPosted(_)));
        let LiveEvent::Chat(m) = wait_live(
            &me,
            "GM's action at the player",
            |e| matches!(e, LiveEvent::Chat(m) if m.kind == "action"),
        ) else {
            unreachable!()
        };
        assert_eq!(m.action, Some(action));

        // A wiki fragment shown to this player arrives as a handout, its
        // mention and roll as text.
        let draft = crate::ui::handout::Draft::new(
            "Письмо барона",
            vec![crate::wiki::doc::Node::new(
                crate::wiki::doc::Block::Paragraph(format!(
                    "Приходи к {} и брось [[1d20]]",
                    crate::wiki::inline::mention("Барон", "token", "01ARZ3NDEKTSV4RRFFQ69G5FAV")
                )),
            )],
        );
        gm.show_handout(
            &draft.title,
            &draft.content().unwrap(),
            std::slice::from_ref(&my_id),
        );
        let LiveEvent::Chat(m) = wait_live(
            &me,
            "GM's handout at the player",
            |e| matches!(e, LiveEvent::Chat(m) if m.kind == "handout"),
        ) else {
            unreachable!()
        };
        let h = m.handout.unwrap();
        assert_eq!(h.title, "Письмо барона");
        let blocks = crate::wiki::doc::from_json(&h.content).unwrap();
        assert_eq!(
            blocks[0].block,
            crate::wiki::doc::Block::Paragraph("Приходи к Барон и брось 1d20".into())
        );

        backend.send(Request::EndGame);
        assert!(matches!(next(&backend), Update::GameEnded));
        wait_live(&me, "game over", |e| {
            matches!(e, LiveEvent::Ended(Ended::GameOver))
        });

        drop(me);
        drop(gm);
        drop(backend);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Step 2 through the worker and real sockets: the GM's client hosts the
    /// rules, a player makes a character, edits it, sees the fields the GM's
    /// client computed, and an action of theirs runs at the GM's and lands in
    /// the chat as the player's.
    #[test]
    fn player_character_through_gm_rules() {
        use crate::live::{Live, Target};
        use crate::system::dice::ScriptedDice;
        use crate::system::engine::Engine;
        use crate::system::package::{Package, Value};
        use crate::ui::play::{self, LiveState};
        use crate::ui::table;

        let base = std::env::temp_dir().join(format!("ttrpg-core-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        crate::system::template::install_example_if_empty(&dirs.systems).unwrap();
        let engine = Engine::new(Package::load(&dirs.systems.join("example")).unwrap()).unwrap();
        let ctx = egui::Context::default();
        let backend = Backend::start(dirs, ctx.clone());
        assert!(matches!(next(&backend), Update::Ready(_)));
        backend.send(Request::CreateCampaign {
            name: "Башня".into(),
            system_id: None,
        });
        let Update::CampaignCreated(campaign) = next(&backend) else {
            panic!("campaign")
        };
        backend.send(Request::SetSystem {
            campaign_id: campaign.id.clone(),
            system_id: "example".into(),
        });
        assert!(matches!(next(&backend), Update::CampaignChanged(_)));
        backend.send(Request::HostGame {
            campaign_id: campaign.id.clone(),
        });
        let hosting = match next(&backend) {
            Update::Hosting(h) => h,
            Update::HostFailed { code } if code == "no_lan" => return,
            other => panic!("host: {other:?}"),
        };
        let mut gm = LiveState::new(Live::connect(
            Target::Local {
                authority: hosting.local.authority.clone(),
                cookie: hosting.local.cookie.clone(),
            },
            ctx.clone(),
        ));
        let invite = Invite::parse(&hosting.invite.to_text()).unwrap();
        let identity = Identity {
            id: "5f1c2b3a-0000-4000-8000-0000000000bb".into(),
        };
        let joined = remote::join(&identity, &invite, "Арвен").expect("join");
        let mut me = LiveState::new(Live::connect(
            Target::Remote(Box::new(joined.remote)),
            ctx.clone(),
        ));

        // Runs both clients, the GM's as the rules host, until `done`.
        let mut hosted = false;
        let mut turn = |gm: &mut LiveState, me: &mut LiveState| {
            let changes = gm.update(crate::i18n::Lang::Ru);
            if changes.snapshot {
                hosted = false;
            }
            if gm.link == play::Link::Online && !hosted {
                gm.live.host_rules("example", &engine.package().manifest);
                hosted = true;
            }
            // Every die shows 1, so a roll tells how it was made.
            let mut dice = ScriptedDice::new([1; 64]);
            play::serve_rules(
                &mut gm.live,
                |_| Some(&engine),
                &changes.characters,
                changes.runs,
                &mut dice,
            );
            let rolls = std::mem::take(&mut gm.initiative_rolls);
            if !rolls.is_empty() {
                let error = play::roll_initiative(
                    &mut gm.live,
                    &gm.map,
                    &gm.roster.characters,
                    |_| Some(&engine),
                    Some("example"),
                    rolls,
                    &mut dice,
                );
                assert_eq!(error, None);
            }
            me.update(crate::i18n::Lang::Ru);
            me.flush(true);
        };
        let mut until = |what: &str,
                         gm: &mut LiveState,
                         me: &mut LiveState,
                         done: &dyn Fn(&LiveState) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !done(me) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "no {what}: {:?}",
                    me.notice
                );
                turn(gm, me);
                thread::sleep(std::time::Duration::from_millis(20));
            }
        };

        until("sheet", &mut gm, &mut me, &|me| me.sheet.is_some());
        let manifest = me.sheet.as_ref().unwrap().manifest.clone();
        me.live
            .create_character("Ия", &table::new_values(Some(&manifest), "Ия"));
        until("character", &mut gm, &mut me, &|me| {
            me.roster.selected().is_some()
        });
        until("computed fields", &mut gm, &mut me, &|me| {
            me.roster.characters[0].computed.get("hp_max") == Some(&Value::Number(14.0))
        });

        // The player raises Body; the GM's client works out the new maximum.
        let c = me.roster.selected_mut().unwrap();
        c.values.insert("body".into(), Value::Number(4.0));
        me.roster.edited();
        until("recomputed fields", &mut gm, &mut me, &|me| {
            me.roster.characters[0].computed.get("hp_max") == Some(&Value::Number(18.0))
        });

        // An action runs at the GM's and reaches the chat as the player's.
        let id = me.roster.characters[0].id.clone();
        me.live.act(&id, "check_body");
        let my_id = me.me.clone().unwrap();
        until("action in the chat", &mut gm, &mut me, &|me| {
            me.chat.iter().any(|m| {
                m.action
                    .as_ref()
                    .is_some_and(|a| a.character == "Ия" && a.label == "Проверка Тела")
                    && m.author_player_id.as_deref() == Some(my_id.as_str())
            })
        });
        // An unknown action comes back as a failure.
        me.live.act(&id, "nope");
        until("failure", &mut gm, &mut me, &|me| me.notice.is_some());

        // Initiative (step 5): the example system rolls d20 + Agility.
        let c = me.roster.selected_mut().unwrap();
        c.values.insert("agility".into(), Value::Number(5.0));
        me.roster.edited();
        until("agility", &mut gm, &mut me, &|me| {
            me.roster.characters[0].values.get("agility") == Some(&Value::Number(5.0))
        });
        gm.live.create_scene("Арена");
        until("scene", &mut gm, &mut me, &|me| me.map.scene.is_some());
        let scene = me.map.scene.clone().unwrap();
        gm.live.create_token(
            &scene.id,
            crate::ui::map::character_token(
                &scene,
                egui::pos2(100.0, 100.0),
                "Ия",
                Some(&my_id),
                Some(&id),
            ),
        );
        gm.live.create_token(
            &scene.id,
            crate::ui::map::character_token(&scene, egui::pos2(300.0, 100.0), "Гоблин", None, None),
        );
        until("tokens", &mut gm, &mut me, &|me| {
            me.map.scene.as_ref().unwrap().tokens.len() == 2
        });
        let tokens = me.map.scene.as_ref().unwrap().tokens.clone();
        let mine = tokens.iter().find(|t| t.name == "Ия").unwrap();
        assert_eq!(mine.character_id.as_deref(), Some(id.as_str()));
        gm.live.start_combat(&scene.id);
        until("fight", &mut gm, &mut me, &|me| me.map.combat().is_some());
        let ids: Vec<String> = tokens.iter().map(|t| t.id.clone()).collect();
        gm.live.add_combatants(&scene.id, &ids);
        until("combatants", &mut gm, &mut me, &|me| {
            me.map.combat().unwrap().combatants.len() == 2
        });
        let combat = me.map.combat().unwrap().clone();
        let cid = |name: &str| {
            combat
                .combatants
                .iter()
                .find(|c| c.name == name)
                .unwrap()
                .id
                .clone()
        };
        let (my_cid, goblin) = (cid("Ия"), cid("Гоблин"));

        // The player cannot roll the goblin by the rules of their character.
        me.notice = None;
        me.live.roll_initiative_by_rules(&id, &goblin);
        until("refused roll", &mut gm, &mut me, &|me| me.notice.is_some());
        // The GM's roll for the goblin: the system with its default Agility 2.
        gm.initiative_rolls.push(goblin.clone());
        // The player's roll goes to the GM's rules with the character's Agility.
        let scene_now = me.map.scene.clone().unwrap();
        let combatant = combat.combatants.iter().find(|c| c.id == my_cid).unwrap();
        crate::ui::combat::roll(&mut me, &scene_now, combatant, false);
        until("initiative", &mut gm, &mut me, &|me| {
            let c = me.map.combat().unwrap();
            c.combatants
                .iter()
                .map(|c| c.initiative)
                .collect::<Vec<_>>()
                == [Some(6), Some(3)]
        });
        assert!(
            !me.chat
                .iter()
                .any(|m| m.action.as_ref().is_some_and(|a| a.label.is_empty())),
            "an initiative roll goes to no chat"
        );

        // Turns: the GM starts, the player ends their own turn, not another's.
        gm.live.next_turn(&scene.id);
        until("my turn", &mut gm, &mut me, &|me| {
            me.map.combat().unwrap().turn_combatant_id.as_deref() == Some(my_cid.as_str())
        });
        me.live.next_turn(&scene.id);
        until("goblin's turn", &mut gm, &mut me, &|me| {
            me.map.combat().unwrap().turn_combatant_id.as_deref() == Some(goblin.as_str())
        });
        me.notice = None;
        me.live.next_turn(&scene.id);
        until("not my turn", &mut gm, &mut me, &|me| me.notice.is_some());
        gm.live.end_combat(&scene.id);
        until("fight over", &mut gm, &mut me, &|me| {
            me.map.combat().is_none()
        });

        drop(me);
        drop(gm);
        drop(backend);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn map_through_the_server() {
        use crate::api::Api;
        use crate::images::{Images, Purpose, Source};
        use crate::live::{Live, Target};
        use crate::ui::play::{self, LiveState};

        let base = std::env::temp_dir().join(format!("ttrpg-core-map-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        let ctx = egui::Context::default();
        let backend = Backend::start(dirs, ctx.clone());
        assert!(matches!(next(&backend), Update::Ready(_)));
        backend.send(Request::CreateCampaign {
            name: "Башня".into(),
            system_id: None,
        });
        let Update::CampaignCreated(campaign) = next(&backend) else {
            panic!("campaign")
        };
        backend.send(Request::HostGame {
            campaign_id: campaign.id.clone(),
        });
        let hosting = match next(&backend) {
            Update::Hosting(h) => h,
            Update::HostFailed { code } if code == "no_lan" => return,
            other => panic!("host: {other:?}"),
        };
        let mut gm = LiveState::new(Live::connect(
            Target::Local {
                authority: hosting.local.authority.clone(),
                cookie: hosting.local.cookie.clone(),
            },
            ctx.clone(),
        ));
        gm.images = Images::with_source(Source::Local {
            api: Api::with_session(
                &format!("http://{}", hosting.local.authority),
                &hosting.local.cookie,
            ),
            campaign_id: campaign.id.clone(),
        });
        let invite = Invite::parse(&hosting.invite.to_text()).unwrap();
        let identity = Identity {
            id: "5f1c2b3a-0000-4000-8000-0000000000cc".into(),
        };
        let joined = remote::join(&identity, &invite, "Арвен").expect("join");
        let pictures = joined.remote.clone();
        let mut me = LiveState::new(Live::connect(
            Target::Remote(Box::new(joined.remote)),
            ctx.clone(),
        ));

        let until = |what: &str,
                     gm: &mut LiveState,
                     me: &mut LiveState,
                     done: &dyn Fn(&LiveState, &LiveState) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !done(gm, me) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "no {what}: {:?} {:?}",
                    gm.notice,
                    me.notice
                );
                gm.update(crate::i18n::Lang::Ru);
                me.update(crate::i18n::Lang::Ru);
                thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        until("online", &mut gm, &mut me, &|gm, me| {
            gm.link == play::Link::Online && me.link == play::Link::Online && me.me.is_some()
        });
        assert!(me.map.scene.is_none(), "no scene is shown yet");

        // The first scene becomes the one players see.
        gm.live.create_scene("Таверна");
        until("scene", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.is_some() && me.map.scene.is_some()
        });
        let scene_id = gm.map.scene.as_ref().unwrap().id.clone();

        // A background uploaded by the GM; the scene takes its size.
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            420,
            280,
            image::Rgba([90, 60, 30, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        gm.images.upload(
            &ctx,
            Purpose::Background {
                scene_id: scene_id.clone(),
            },
            "tavern.png".into(),
            png.clone(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let asset = loop {
            let mut done = gm.images.uploads();
            if let Some(up) = done.pop() {
                break up.result.expect("upload");
            }
            assert!(std::time::Instant::now() < deadline, "no upload");
            thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!((asset.width, asset.height), (Some(420), Some(280)));
        gm.live.update_scene(
            &scene_id,
            serde_json::json!({ "backgroundAssetId": asset.id, "width": 420, "height": 280 }),
        );
        until("background", &mut gm, &mut me, &|_, me| {
            me.map
                .scene
                .as_ref()
                .is_some_and(|s| s.background.is_some() && s.width == 420.0)
        });
        // The player fetches it over the pinned connection.
        let url = me
            .map
            .scene
            .as_ref()
            .unwrap()
            .background
            .clone()
            .unwrap()
            .url;
        assert_eq!(pictures.get_bytes(&url).expect("picture"), png);

        // A token of the player's character, and a hidden one of the GM's.
        let my_id = me.me.clone().unwrap();
        let scene = gm.map.scene.clone().unwrap();
        gm.live.create_token(
            &scene_id,
            crate::ui::map::character_token(
                &scene,
                egui::pos2(100.0, 100.0),
                "Ия",
                Some(&my_id),
                None,
            ),
        );
        let mut hidden =
            crate::ui::map::character_token(&scene, egui::pos2(300.0, 100.0), "Огр", None, None);
        hidden["hidden"] = serde_json::json!(true);
        gm.live.create_token(&scene_id, hidden);
        until("tokens", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().tokens.len() == 2
                && me.map.scene.as_ref().unwrap().tokens.len() == 1
        });
        let token = me.map.scene.as_ref().unwrap().tokens[0].clone();
        assert_eq!(
            (token.name.as_str(), token.x, token.y),
            ("Ия", 105.0, 105.0)
        );

        // The player drags their token; the GM sees it move.
        me.live.drag_token(&token.id, 150.0, 120.0);
        until("drag", &mut gm, &mut me, &|gm, _| {
            gm.map.dragging.contains_key(&token.id)
        });
        me.live.move_token(&token.id, 175.0, 105.0);
        until("move", &mut gm, &mut me, &|gm, _| {
            gm.map
                .scene
                .as_ref()
                .unwrap()
                .token(&token.id)
                .is_some_and(|t| t.x == 175.0)
                && gm.map.dragging.is_empty()
        });
        // The GM's hidden token cannot be moved by the player.
        let ogre = gm
            .map
            .scene
            .as_ref()
            .unwrap()
            .tokens
            .iter()
            .find(|t| t.name == "Огр")
            .unwrap()
            .id
            .clone();
        me.live.move_token(&ogre, 35.0, 35.0);
        until("refusal", &mut gm, &mut me, &|_, me| me.notice.is_some());

        // A second scene shown to the players replaces the first.
        gm.live.create_scene("Подвал");
        until("second scene", &mut gm, &mut me, &|gm, _| {
            gm.map.scenes.len() == 2
        });
        let cellar = gm
            .map
            .scenes
            .iter()
            .find(|s| s.name == "Подвал")
            .unwrap()
            .id
            .clone();
        gm.view(&cellar);
        until("view", &mut gm, &mut me, &|gm, _| {
            gm.map.scene.as_ref().is_some_and(|s| s.id == cellar) && !gm.map.showing_active()
        });
        assert_eq!(me.map.scene.as_ref().unwrap().name, "Таверна");
        gm.live.activate_scene(&cellar);
        until("activated", &mut gm, &mut me, &|gm, me| {
            gm.map.showing_active() && me.map.scene.as_ref().is_some_and(|s| s.name == "Подвал")
        });

        // Fog: a guard in the dark is gone for the player until revealed.
        let cellar_scene = gm.map.scene.clone().unwrap();
        gm.live.create_token(
            &cellar,
            crate::ui::map::character_token(
                &cellar_scene,
                egui::pos2(100.0, 100.0),
                "Страж",
                None,
                None,
            ),
        );
        until("guard", &mut gm, &mut me, &|_, me| {
            me.map.scene.as_ref().unwrap().tokens.len() == 1
        });
        gm.live.set_fog(&cellar, true, None, None);
        until("fog on", &mut gm, &mut me, &|_, me| {
            let s = me.map.scene.as_ref().unwrap();
            s.fog.enabled && s.tokens.is_empty()
        });
        gm.live.fog_shape(
            &cellar,
            true,
            &crate::map::Shape::Rect {
                x: 0.0,
                y: 0.0,
                w: 210.0,
                h: 210.0,
            },
        );
        until("revealed", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().fog.ops.len() == 1
                && me.map.scene.as_ref().unwrap().tokens.len() == 1
        });

        // Drawings: the player's own can go, the GM's cannot.
        me.live.create_drawing(
            &cellar,
            "freehand",
            serde_json::json!({ "points": [[10, 10], [60, 40]] }),
            crate::ui::tools::PALETTE[1],
            false,
        );
        let template = crate::ui::tools::template_data(
            &cellar_scene.grid,
            crate::ui::tools::TemplateShape::Cone,
            egui::pos2(105.0, 105.0),
            egui::pos2(315.0, 105.0),
        );
        gm.live.create_drawing(
            &cellar,
            "template",
            template,
            crate::ui::tools::PALETTE[2],
            false,
        );
        until("drawings", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().drawings.len() == 2
                && me.map.scene.as_ref().unwrap().drawings.len() == 2
        });
        let drawings = me.map.scene.as_ref().unwrap().drawings.clone();
        let mine = drawings.iter().find(|d| d.kind == "freehand").unwrap();
        let theirs = drawings.iter().find(|d| d.kind == "template").unwrap();
        assert_eq!(theirs.data["size"], 15.0);
        me.notice = None;
        me.live.delete_drawing(&theirs.id);
        until("refused erase", &mut gm, &mut me, &|_, me| {
            me.notice.is_some()
        });
        me.live.delete_drawing(&mine.id);
        until("erased", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().drawings.len() == 1
                && me.map.scene.as_ref().unwrap().drawings.len() == 1
        });

        // The GM's notes stay the GM's.
        gm.live.create_drawing(
            &cellar,
            "text",
            serde_json::json!({ "x": 10, "y": 10, "text": "Ловушка", "size": 28 }),
            crate::ui::tools::PALETTE[1],
            true,
        );
        until("note", &mut gm, &mut me, &|gm, _| {
            gm.map
                .scene
                .as_ref()
                .unwrap()
                .drawings
                .iter()
                .any(|d| d.note())
        });
        assert!(
            me.map
                .scene
                .as_ref()
                .unwrap()
                .drawings
                .iter()
                .all(|d| !d.note()),
            "a note reached the player"
        );

        // Walls and a door; a player far from it cannot open it, the GM can.
        gm.live.create_walls(
            &cellar,
            &[
                ([0.0, 280.0, 140.0, 280.0], "none"),
                ([140.0, 280.0, 210.0, 280.0], "closed"),
            ],
        );
        until("walls", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().walls.len() == 2
                && me.map.scene.as_ref().unwrap().walls.len() == 2
        });
        let door = me
            .map
            .scene
            .as_ref()
            .unwrap()
            .walls
            .iter()
            .find(|w| w.is_door())
            .unwrap()
            .clone();
        me.notice = None;
        me.live.set_door(&door.id, "open");
        until("door refused", &mut gm, &mut me, &|_, me| {
            me.notice.is_some()
        });
        gm.live.set_door(&door.id, "open");
        until("door open", &mut gm, &mut me, &|_, me| {
            me.map
                .scene
                .as_ref()
                .unwrap()
                .walls
                .iter()
                .any(|w| w.id == door.id && w.door == "open")
        });
        gm.live
            .delete_walls(&cellar, std::slice::from_ref(&door.id));
        until("door gone", &mut gm, &mut me, &|gm, me| {
            gm.map.scene.as_ref().unwrap().walls.len() == 1
                && me.map.scene.as_ref().unwrap().walls.len() == 1
        });

        // Sight: the player's token below the wall does not see the guard
        // until it steps where the door was.
        gm.live.create_token(
            &cellar,
            crate::ui::map::character_token(
                &cellar_scene,
                egui::pos2(105.0, 385.0),
                "Разведчик",
                Some(&my_id),
                None,
            ),
        );
        until("scout", &mut gm, &mut me, &|_, me| {
            me.map
                .scene
                .as_ref()
                .unwrap()
                .tokens
                .iter()
                .any(|t| t.name == "Разведчик")
        });
        gm.live.set_fog(&cellar, true, Some(true), Some(true));
        until("vision", &mut gm, &mut me, &|_, me| {
            let s = me.map.scene.as_ref().unwrap();
            s.fog.vision() && s.tokens.len() == 1 && s.tokens[0].name == "Разведчик"
        });
        let scout = me.map.scene.as_ref().unwrap().tokens[0].clone();
        me.live.move_token(&scout.id, 175.0, 385.0);
        until("sees the guard", &mut gm, &mut me, &|_, me| {
            me.map.scene.as_ref().unwrap().tokens.len() == 2
        });
        // At night the guard is lost in the dark until a light shows it.
        gm.live.set_night(&cellar, true);
        until("night", &mut gm, &mut me, &|_, me| {
            let s = me.map.scene.as_ref().unwrap();
            s.fog.dark && s.tokens.len() == 1
        });
        let guard = gm
            .map
            .scene
            .as_ref()
            .unwrap()
            .tokens
            .iter()
            .find(|t| t.name == "Страж")
            .map(|t| [t.x, t.y])
            .unwrap();
        gm.live
            .create_light(&cellar, guard, crate::ui::lights::TORCH);
        until("lit", &mut gm, &mut me, &|_, me| {
            let s = me.map.scene.as_ref().unwrap();
            s.lights.len() == 1 && s.tokens.len() == 2
        });
        gm.live.set_night(&cellar, false);
        gm.live.forget_fog(&cellar);
        until("forgotten", &mut gm, &mut me, &|_, me| {
            me.map.scene.as_ref().unwrap().fog.epoch == 1
        });

        // A ruler and pings reach the others; the GM's focus moves cameras.
        me.live.ruler(&cellar, &[[35.0, 35.0], [175.0, 105.0]]);
        until("ruler", &mut gm, &mut me, &|gm, _| {
            gm.map.rulers.contains_key(&my_id)
        });
        me.live.clear_ruler(&cellar);
        until("ruler gone", &mut gm, &mut me, &|gm, _| {
            gm.map.rulers.is_empty()
        });
        gm.live.ping(&cellar, 140.0, 70.0, true);
        until("ping", &mut gm, &mut me, &|_, me| {
            me.map.focus == Some(egui::pos2(140.0, 70.0)) && !me.map.pings.is_empty()
        });

        drop(me);
        drop(gm);
        drop(backend);
        let _ = std::fs::remove_dir_all(&base);
    }
}
