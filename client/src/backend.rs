//! Background worker that owns the embedded server and talks to it, so the
//! UI thread never blocks on processes or HTTP.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use eframe::egui;

use crate::api::{Api, Campaign};
use crate::paths::DataDirs;
use crate::server::ServerProcess;

/// Requests from the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    CreateCampaign(String),
}

/// Results for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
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
        match request {
            Request::CreateCampaign(name) => match api.create_campaign(&name) {
                Ok(campaign) => send(Update::CampaignCreated(campaign)),
                Err(err) => send(Update::RequestFailed {
                    code: error_code(&err),
                }),
            },
        }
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
}
