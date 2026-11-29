//! The live table: a WebSocket to the game server on a thread of its own.
//! The GM connects to their own server over loopback; a player connects to
//! the GM's server over TLS pinned to the invite's certificate. The thread
//! reconnects with a growing pause until the server ends the game.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::CloseFrame;
use tungstenite::{Message, WebSocket};

use crate::api::ChatMessage;
use crate::remote::Remote;

/// How often the thread looks at outgoing commands while waiting for data.
const POLL: Duration = Duration::from_millis(100);
/// The server closes a connection that is silent for 60 s.
const PING_EVERY: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_PAUSE: Duration = Duration::from_millis(500);
const MAX_PAUSE: Duration = Duration::from_secs(10);

/// Where to connect.
pub enum Target {
    /// The GM's own server on this computer.
    Local { authority: String, cookie: String },
    /// A GM's server reached with an invite.
    Remote(Box<Remote>),
}

/// A participant of the game.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub online: bool,
}

/// What the server says about the game when the connection opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub is_gm: bool,
    pub player_id: Option<String>,
    /// `None` for a GM with no running game.
    pub campaign_name: Option<String>,
    pub players: Vec<Player>,
    pub chat: Vec<ChatMessage>,
}

/// Why the server ended the connection for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The game ended or was replaced (4004).
    GameOver,
    /// The GM removed this player (4003).
    Removed,
    /// The sign-in session is gone (4001, or 401 on connect).
    SignedOut,
}

/// Events for the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    Snapshot(Box<Snapshot>),
    Chat(Box<ChatMessage>),
    Presence {
        player_id: String,
        online: bool,
        player: Option<Player>,
    },
    /// A command was rejected.
    Error {
        code: String,
        message: String,
    },
    /// The connection dropped; the thread is trying again.
    Reconnecting,
    Ended(Ended),
}

/// A live connection; dropping it closes the socket.
pub struct Live {
    commands: Sender<Value>,
    events: Receiver<LiveEvent>,
    stop: Arc<AtomicBool>,
    next_id: u64,
}

impl Live {
    pub fn connect(target: Target, ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let spawned = thread::Builder::new().name("live".into()).spawn(move || {
            run(&target, &cmd_rx, &ev_tx, &thread_stop, &ctx);
        });
        if spawned.is_err() {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(LiveEvent::Reconnecting);
            return Self {
                commands: cmd_tx,
                events: rx,
                stop,
                next_id: 0,
            };
        }
        Self {
            commands: cmd_tx,
            events: ev_rx,
            stop,
            next_id: 0,
        }
    }

    /// A connection that never connects, for layout previews.
    pub fn idle() -> Self {
        let (commands, _) = mpsc::channel();
        let (_, events) = mpsc::channel();
        Self {
            commands,
            events,
            stop: Arc::new(AtomicBool::new(true)),
            next_id: 0,
        }
    }

    pub fn poll(&self) -> Vec<LiveEvent> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            out.push(e);
        }
        out
    }

    fn command(&mut self, t: &str, d: Value) {
        self.next_id += 1;
        let _ = self
            .commands
            .send(json!({ "t": t, "id": format!("c-{}", self.next_id), "d": d }));
    }

    /// Sends a chat line; `/r <formula>` rolls dice for everyone instead.
    pub fn say(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        match roll_formula(line) {
            Some(formula) => self.command(
                "roll.request",
                json!({ "formula": formula, "visibility": "public" }),
            ),
            None => self.command("chat.send", json!({ "text": line })),
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// `"/r 1d20+3"` → `Some("1d20+3")`; also `/roll`.
pub fn roll_formula(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("/roll ")
        .or_else(|| line.strip_prefix("/r "))?;
    let formula = rest.trim();
    (!formula.is_empty()).then_some(formula)
}

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Why a connection stopped.
enum Stop {
    /// Asked to by the UI.
    Asked,
    /// For good, with the reason.
    Ended(Ended),
    /// Worth another try.
    Retry,
}

fn run(
    target: &Target,
    commands: &Receiver<Value>,
    events: &Sender<LiveEvent>,
    stop: &AtomicBool,
    ctx: &egui::Context,
) {
    let send = |e: LiveEvent| {
        let _ = events.send(e);
        ctx.request_repaint();
    };
    let mut pause = MIN_PAUSE;
    loop {
        let started = Instant::now();
        let outcome = match open(target) {
            Ok(ws) => session(ws, commands, &send, stop),
            Err(Stop::Ended(e)) => Stop::Ended(e),
            Err(_) => Stop::Retry,
        };
        match outcome {
            Stop::Asked => return,
            Stop::Ended(e) => {
                send(LiveEvent::Ended(e));
                return;
            }
            Stop::Retry => send(LiveEvent::Reconnecting),
        }
        // A connection that lived a while starts the pauses over.
        if started.elapsed() > MAX_PAUSE {
            pause = MIN_PAUSE;
        }
        let until = Instant::now() + jitter(pause);
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(POLL);
        }
        pause = (pause * 2).min(MAX_PAUSE);
    }
}

/// Adds up to a quarter of random spread so clients do not reconnect at once.
fn jitter(pause: Duration) -> Duration {
    let mut b = [0u8; 2];
    let spread = getrandom::fill(&mut b).map_or(0, |()| u16::from_le_bytes(b));
    pause + pause / 4 * u32::from(spread) / u32::from(u16::MAX)
}

type Socket = WebSocket<Box<dyn Stream>>;

/// Connects and upgrades to a WebSocket. Reads time out after `POLL` from
/// the start, so the session loop can send while it waits; the timeout is
/// set on the stream itself because a cloned socket handle does not carry
/// it on Windows.
fn open(target: &Target) -> Result<Socket, Stop> {
    let (stream, authority, cookie, scheme): (Box<dyn Stream>, _, _, _) = match target {
        Target::Local { authority, cookie } => {
            let addr = authority
                .parse()
                .map_err(|_| Stop::Ended(Ended::SignedOut))?;
            let tcp =
                TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| Stop::Retry)?;
            tcp.set_read_timeout(Some(POLL)).map_err(|_| Stop::Retry)?;
            (Box::new(tcp), authority.clone(), cookie.clone(), "ws")
        }
        Target::Remote(remote) => {
            let tls = remote.open().map_err(|_| Stop::Retry)?;
            tls.sock
                .set_read_timeout(Some(POLL))
                .map_err(|_| Stop::Retry)?;
            let cookie = remote.cookie().ok_or(Stop::Ended(Ended::SignedOut))?;
            (
                Box::new(tls),
                remote.authority().to_owned(),
                cookie.to_owned(),
                "wss",
            )
        }
    };
    let mut request = format!("{scheme}://{authority}/ws")
        .into_client_request()
        .map_err(|_| Stop::Ended(Ended::SignedOut))?;
    request.headers_mut().insert(
        "Cookie",
        cookie.parse().map_err(|_| Stop::Ended(Ended::SignedOut))?,
    );
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut attempt = tungstenite::client(request, stream);
    loop {
        match attempt {
            Ok((ws, _)) => return Ok(ws),
            // A short read timed out mid-handshake; carry on until the deadline.
            Err(tungstenite::HandshakeError::Interrupted(mid)) if Instant::now() < deadline => {
                attempt = mid.handshake();
            }
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(resp)))
                if resp.status() == 401 =>
            {
                return Err(Stop::Ended(Ended::SignedOut));
            }
            Err(err) => {
                eprintln!("live: connect: {err}");
                return Err(Stop::Retry);
            }
        }
    }
}

fn session(
    mut ws: Socket,
    commands: &Receiver<Value>,
    send: &impl Fn(LiveEvent),
    stop: &AtomicBool,
) -> Stop {
    let mut last_sent = Instant::now();
    let write = |ws: &mut Socket, v: &Value, last_sent: &mut Instant| -> bool {
        *last_sent = Instant::now();
        ws.send(Message::text(v.to_string())).is_ok()
    };
    if !write(
        &mut ws,
        &json!({ "t": "sync.hello", "id": "hello", "d": {} }),
        &mut last_sent,
    ) {
        return Stop::Retry;
    }
    let mut pings = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = ws.close(None);
            let _ = ws.flush();
            return Stop::Asked;
        }
        loop {
            match commands.try_recv() {
                Ok(cmd) => {
                    if !write(&mut ws, &cmd, &mut last_sent) {
                        return Stop::Retry;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Stop::Asked,
            }
        }
        if last_sent.elapsed() >= PING_EVERY {
            pings += 1;
            if !write(
                &mut ws,
                &json!({ "t": "ping", "id": format!("p-{pings}") }),
                &mut last_sent,
            ) {
                return Stop::Retry;
            }
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                if let Some(event) = parse(text.as_str()) {
                    send(event);
                }
            }
            Ok(Message::Close(frame)) => return closed(frame.as_ref()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                return Stop::Retry;
            }
            Err(err) => {
                eprintln!("live: {err}");
                return Stop::Retry;
            }
        }
    }
}

fn closed(frame: Option<&CloseFrame>) -> Stop {
    match frame.map(|f| u16::from(f.code)) {
        Some(4001) => Stop::Ended(Ended::SignedOut),
        Some(4003) => Stop::Ended(Ended::Removed),
        Some(4004) => Stop::Ended(Ended::GameOver),
        _ => Stop::Retry,
    }
}

/// Turns a server message into an event; `None` for what the UI ignores.
fn parse(text: &str) -> Option<LiveEvent> {
    #[derive(Deserialize)]
    struct Envelope {
        t: String,
        #[serde(default)]
        d: Value,
    }
    let env: Envelope = serde_json::from_str(text).ok()?;
    match env.t.as_str() {
        "sync.snapshot" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Me {
                is_gm: bool,
                #[serde(default)]
                player_id: Option<String>,
            }
            #[derive(Deserialize)]
            struct Campaign {
                name: String,
            }
            #[derive(Deserialize)]
            struct Game {
                campaign: Campaign,
                #[serde(default)]
                players: Vec<Player>,
                #[serde(default)]
                chat: Vec<ChatMessage>,
            }
            #[derive(Deserialize)]
            struct Snap {
                me: Me,
                game: Option<Game>,
            }
            let s: Snap = serde_json::from_value(env.d).ok()?;
            let (campaign_name, players, chat) = match s.game {
                Some(g) => (Some(g.campaign.name), g.players, g.chat),
                None => (None, Vec::new(), Vec::new()),
            };
            Some(LiveEvent::Snapshot(Box::new(Snapshot {
                is_gm: s.me.is_gm,
                player_id: s.me.player_id,
                campaign_name,
                players,
                chat,
            })))
        }
        "chat.message" => serde_json::from_value(env.d)
            .ok()
            .map(|m| LiveEvent::Chat(Box::new(m))),
        "presence.update" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Presence {
                player_id: String,
                online: bool,
                #[serde(default)]
                player: Option<Player>,
            }
            let p: Presence = serde_json::from_value(env.d).ok()?;
            Some(LiveEvent::Presence {
                player_id: p.player_id,
                online: p.online,
                player: p.player,
            })
        }
        "error" => {
            #[derive(Deserialize)]
            struct Error {
                code: String,
                #[serde(default)]
                message: String,
            }
            let e: Error = serde_json::from_value(env.d).ok()?;
            Some(LiveEvent::Error {
                code: e.code,
                message: e.message,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_roll_commands() {
        assert_eq!(roll_formula("/r 1d20+3"), Some("1d20+3"));
        assert_eq!(roll_formula("/roll  2d6 "), Some("2d6"));
        assert_eq!(roll_formula("/r "), None);
        assert_eq!(roll_formula("привет"), None);
        assert_eq!(roll_formula("/rest"), None);
    }

    #[test]
    fn parses_server_messages() {
        let snap = r##"{"t":"sync.snapshot","d":{"seq":3,"me":{"accountId":"a","isGm":false,"playerId":"p1"},
            "game":{"gameSessionId":"g","startedAt":1,"campaign":{"id":"c","name":"Башня"},
            "players":[{"id":"p1","displayName":"Арвен","color":"#3366ff","role":"player","online":true}],
            "chat":[{"id":"m1","kind":"text","text":"привет","authorPlayerId":"p1","visibility":"public","createdAt":1}]}}}"##;
        let Some(LiveEvent::Snapshot(s)) = parse(snap) else {
            panic!("snapshot")
        };
        assert_eq!(s.campaign_name.as_deref(), Some("Башня"));
        assert_eq!(s.players[0].display_name, "Арвен");
        assert_eq!(s.chat[0].author_player_id.as_deref(), Some("p1"));
        assert!(!s.is_gm);

        let gm = r#"{"t":"sync.snapshot","d":{"seq":0,"me":{"accountId":"a","isGm":true,"playerId":null},"game":null}}"#;
        let Some(LiveEvent::Snapshot(s)) = parse(gm) else {
            panic!("gm snapshot")
        };
        assert_eq!(s.campaign_name, None);

        let roll = r#"{"t":"chat.message","seq":4,"d":{"id":"m2","kind":"roll","roll":{"formula":"1d20","label":"","result":{"total":12,"terms":[]}}}}"#;
        let Some(LiveEvent::Chat(m)) = parse(roll) else {
            panic!("chat")
        };
        assert_eq!(m.roll.unwrap().result.unwrap().total, 12);

        assert!(matches!(
            parse(r#"{"t":"presence.update","seq":5,"d":{"playerId":"p1","online":false}}"#),
            Some(LiveEvent::Presence { online: false, .. })
        ));
        assert!(matches!(
            parse(r#"{"t":"error","re":"c-1","d":{"code":"bad_request","message":"x"}}"#),
            Some(LiveEvent::Error { .. })
        ));
        assert_eq!(parse(r#"{"t":"pong","re":"p-1"}"#), None);
        assert_eq!(parse("nonsense"), None);
    }
}
