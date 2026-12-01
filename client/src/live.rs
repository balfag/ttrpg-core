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

use crate::api::{Character, ChatMessage};
use crate::map::{MapEvent, Scene, SceneItem};
use crate::remote::Remote;
use crate::system::dice::Roll;
use crate::system::engine::Values;
use crate::system::package::Manifest;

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
    /// All characters for the GM, a player's own for a player.
    pub characters: Vec<Character>,
    /// The sheet of the GM's game system, once the GM's client is up.
    pub sheet: Option<Sheet>,
    /// The scene players see.
    pub active_scene_id: Option<String>,
    /// The GM's scenes; empty for a player.
    pub scenes: Vec<SceneItem>,
    /// The active scene as this client may see it.
    pub scene: Option<Scene>,
    /// The fight on the active scene.
    pub combat: Option<crate::map::Combat>,
}

/// The sheet of the game system the GM's client runs: its manifest without
/// the scripts.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub system_id: String,
    pub manifest: Manifest,
}

/// A player's action for the GM's client to run.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesRun {
    pub request_id: String,
    pub player_id: String,
    pub action_id: String,
    /// Set for an initiative roll of this combatant instead of an action.
    #[serde(default)]
    pub combatant_id: Option<String>,
    pub character: Character,
}

/// What the GM's client answers to a [`RulesRun`].
#[derive(Debug, Clone, PartialEq)]
pub enum RulesOutcome {
    Done {
        label: String,
        lines: Vec<String>,
        rolls: Vec<Roll>,
        /// The editable fields the action changed, if any.
        values: Option<Values>,
    },
    Failed(String),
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
    CharacterChanged(Box<Character>),
    CharacterRemoved(String),
    Sheet(Box<Sheet>),
    /// For the GM's client: run a player's action.
    RulesRun(Box<RulesRun>),
    /// A player's action did not run.
    RulesFailed(String),
    Map(MapEvent),
    /// The reply to a command of this client.
    Ack {
        re: String,
        d: Value,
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

    /// Sends a command and returns its id, which its ack or error names.
    fn command(&mut self, t: &str, d: Value) -> String {
        self.next_id += 1;
        let id = format!("c-{}", self.next_id);
        let _ = self.commands.send(json!({ "t": t, "id": id, "d": d }));
        id
    }

    /// Sends a message that gets no reply.
    fn notify(&self, t: &str, d: Value) {
        let _ = self.commands.send(json!({ "t": t, "d": d }));
    }

    /// The GM: a new scene; the first one becomes active.
    pub fn create_scene(&mut self, name: &str) {
        self.command("scene.create", json!({ "name": name }));
    }

    /// The GM: changes fields of a scene (`name`, `width`, `height`,
    /// `grid`, `backgroundAssetId`).
    pub fn update_scene(&mut self, scene_id: &str, mut fields: Value) {
        fields["sceneId"] = json!(scene_id);
        self.command("scene.update", fields);
    }

    /// The GM: shows a scene to the players.
    pub fn activate_scene(&mut self, scene_id: &str) {
        self.command("scene.activate", json!({ "sceneId": scene_id }));
    }

    /// The GM: asks for a whole scene to look at; the ack carries it.
    pub fn view_scene(&mut self, scene_id: &str) -> String {
        self.command("scene.view", json!({ "sceneId": scene_id }))
    }

    /// The GM: a token on a scene with the given fields.
    pub fn create_token(&mut self, scene_id: &str, mut fields: Value) {
        fields["sceneId"] = json!(scene_id);
        self.command("token.create", fields);
    }

    /// The GM: changes fields of a token.
    pub fn update_token(&mut self, token_id: &str, mut fields: Value) {
        fields["tokenId"] = json!(token_id);
        self.command("token.update", fields);
    }

    pub fn delete_token(&mut self, token_id: &str) {
        self.command("token.delete", json!({ "tokenId": token_id }));
    }

    /// Puts a token where it was dropped.
    pub fn move_token(&mut self, token_id: &str, x: f32, y: f32) {
        self.command("token.move", json!({ "tokenId": token_id, "x": x, "y": y }));
    }

    /// Shows a drag in progress to the others; nothing is stored.
    pub fn drag_token(&self, token_id: &str, x: f32, y: f32) {
        self.notify("token.drag", json!({ "tokenId": token_id, "x": x, "y": y }));
    }

    /// The GM: turns the fog of a scene on or off, and when given its vision
    /// and the memory of the explored places.
    pub fn set_fog(
        &mut self,
        scene_id: &str,
        enabled: bool,
        vision: Option<bool>,
        explored: Option<bool>,
    ) {
        let mut d = json!({ "sceneId": scene_id, "enabled": enabled });
        if let Some(v) = vision {
            d["vision"] = json!(v);
        }
        if let Some(e) = explored {
            d["explored"] = json!(e);
        }
        self.command("fog.set", d);
    }

    /// The GM: night or day on a scene with vision.
    pub fn set_night(&mut self, scene_id: &str, dark: bool) {
        self.command(
            "fog.set",
            json!({ "sceneId": scene_id, "enabled": true, "dark": dark }),
        );
    }

    /// The GM: a light at a point of a scene.
    pub fn create_light(&mut self, scene_id: &str, at: [f32; 2], glow: crate::map::Glow) {
        self.command(
            "light.create",
            json!({ "sceneId": scene_id, "x": at[0], "y": at[1], "bright": glow.bright, "dim": glow.dim }),
        );
    }

    /// The GM: moves a light (`at`) or changes its reach (`glow`).
    pub fn update_light(
        &mut self,
        light_id: &str,
        at: Option<[f32; 2]>,
        glow: Option<crate::map::Glow>,
    ) {
        let mut d = json!({ "lightId": light_id });
        if let Some([x, y]) = at {
            d["x"] = json!(x);
            d["y"] = json!(y);
        }
        if let Some(g) = glow {
            d["bright"] = json!(g.bright);
            d["dim"] = json!(g.dim);
        }
        self.command("light.update", d);
    }

    /// The GM: removes a light.
    pub fn delete_light(&mut self, light_id: &str) {
        self.command("light.delete", json!({ "lightId": light_id }));
    }

    /// The GM: the players forget what they explored of a scene.
    pub fn forget_fog(&mut self, scene_id: &str) {
        self.command("fog.forget", json!({ "sceneId": scene_id }));
    }

    /// The GM: reveals (`fog.reveal`) or hides again (`fog.hide`) a figure.
    pub fn fog_shape(&mut self, scene_id: &str, reveal: bool, shape: &crate::map::Shape) {
        let t = if reveal { "fog.reveal" } else { "fog.hide" };
        self.command(t, json!({ "sceneId": scene_id, "shape": shape }));
    }

    /// The GM: hides the whole scene again.
    pub fn reset_fog(&mut self, scene_id: &str) {
        self.command("fog.reset", json!({ "sceneId": scene_id }));
    }

    /// A drawing; with `note` one only the GM sees.
    pub fn create_drawing(
        &mut self,
        scene_id: &str,
        kind: &str,
        data: Value,
        color: &str,
        note: bool,
    ) {
        let mut d = json!({ "sceneId": scene_id, "kind": kind, "data": data, "color": color });
        if note {
            d["layer"] = json!("gm");
        }
        self.command("drawing.create", d);
    }

    /// The GM: walls of a scene, each its ends and its door (`none`,
    /// `closed`, `open` or `locked`).
    pub fn create_walls(&mut self, scene_id: &str, walls: &[([f32; 4], &str)]) {
        let walls: Vec<Value> = walls
            .iter()
            .map(|(c, door)| json!({ "c": c, "door": door }))
            .collect();
        self.command(
            "wall.create",
            json!({ "sceneId": scene_id, "walls": walls }),
        );
    }

    /// Opens or closes a door; the GM may also lock it or make it a wall.
    pub fn set_door(&mut self, wall_id: &str, door: &str) {
        self.command("wall.update", json!({ "wallId": wall_id, "door": door }));
    }

    /// The GM: removes walls of a scene.
    pub fn delete_walls(&mut self, scene_id: &str, ids: &[String]) {
        self.command(
            "wall.delete",
            json!({ "sceneId": scene_id, "wallIds": ids }),
        );
    }

    pub fn delete_drawing(&mut self, drawing_id: &str) {
        self.command("drawing.delete", json!({ "drawingId": drawing_id }));
    }

    /// Points at the map; the GM's `focus` moves the players' cameras there.
    pub fn ping(&mut self, scene_id: &str, x: f32, y: f32, focus: bool) {
        self.command(
            "ping.place",
            json!({ "sceneId": scene_id, "x": x, "y": y, "focus": focus }),
        );
    }

    /// Shows this client's ruler to the others; nothing is stored.
    pub fn ruler(&self, scene_id: &str, points: &[[f32; 2]]) {
        self.notify(
            "ruler.update",
            json!({ "sceneId": scene_id, "points": points }),
        );
    }

    pub fn clear_ruler(&self, scene_id: &str) {
        self.notify("ruler.clear", json!({ "sceneId": scene_id }));
    }

    /// Sends a chat line; `/r <formula>` rolls dice for everyone instead.
    pub fn say(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let _ = match roll_formula(line) {
            Some(formula) => self.command(
                "roll.request",
                json!({ "formula": formula, "visibility": "public" }),
            ),
            None => self.command("chat.send", json!({ "text": line })),
        };
    }

    /// Rolls a formula from a wiki page: `visibility` is `public`, `gm`
    /// or `blind`.
    pub fn roll(&mut self, formula: &str, visibility: &str, label: &str) {
        let _ = self.command(
            "roll.request",
            json!({ "formula": formula, "visibility": visibility, "label": label }),
        );
    }

    /// The GM shows a handout; `to` empty means every player.
    pub fn show_handout(&mut self, title: &str, content: &Value, to: &[String]) {
        let mut d = json!({ "title": title, "content": content });
        if !to.is_empty() {
            d["to"] = json!(to);
        }
        let _ = self.command("handout.show", d);
    }

    pub fn create_character(&mut self, name: &str, values: &Values) {
        self.command(
            "character.create",
            json!({ "name": name, "values": values }),
        );
    }

    pub fn update_character(&mut self, c: &Character) {
        self.command(
            "character.update",
            json!({ "id": c.id, "name": c.name, "values": c.values }),
        );
    }

    pub fn delete_character(&mut self, id: &str) {
        self.command("character.delete", json!({ "id": id }));
    }

    /// Asks the GM's client to run an action of a character.
    pub fn act(&mut self, character_id: &str, action_id: &str) {
        self.command(
            "character.action",
            json!({ "id": character_id, "actionId": action_id }),
        );
    }

    /// Asks the GM's client to roll a combatant's initiative by the game
    /// system with the character's fields.
    pub fn roll_initiative_by_rules(&mut self, character_id: &str, combatant_id: &str) {
        self.command(
            "character.action",
            json!({ "id": character_id, "actionId": "", "combatantId": combatant_id }),
        );
    }

    /// The GM: a fight on a scene.
    pub fn start_combat(&mut self, scene_id: &str) {
        self.command("combat.start", json!({ "sceneId": scene_id }));
    }

    pub fn end_combat(&mut self, scene_id: &str) {
        self.command("combat.end", json!({ "sceneId": scene_id }));
    }

    pub fn add_combatants(&mut self, scene_id: &str, token_ids: &[String]) {
        self.command(
            "combat.add",
            json!({ "sceneId": scene_id, "tokenIds": token_ids }),
        );
    }

    pub fn remove_combatant(&mut self, combatant_id: &str) {
        self.command("combat.remove", json!({ "combatantId": combatant_id }));
    }

    /// The GM for anyone, a player for their own; `None` clears it.
    pub fn set_initiative(&mut self, combatant_id: &str, value: Option<i32>) {
        self.command(
            "combat.setInitiative",
            json!({ "combatantId": combatant_id, "value": value }),
        );
    }

    /// The core's 1d20, rolled by the server.
    pub fn roll_initiative(&mut self, combatant_ids: &[String]) {
        self.command(
            "combat.rollInitiative",
            json!({ "combatantIds": combatant_ids }),
        );
    }

    pub fn hide_combatant(&mut self, combatant_id: &str, hidden: bool) {
        self.command(
            "combat.setHidden",
            json!({ "combatantId": combatant_id, "hidden": hidden }),
        );
    }

    /// The GM, or the player whose turn it is.
    pub fn next_turn(&mut self, scene_id: &str) {
        self.command("combat.next", json!({ "sceneId": scene_id }));
    }

    pub fn prev_turn(&mut self, scene_id: &str) {
        self.command("combat.prev", json!({ "sceneId": scene_id }));
    }

    /// The GM's client: runs the rules of `system_id` from now on.
    pub fn host_rules(&mut self, system_id: &str, manifest: &Manifest) {
        self.command(
            "rules.host",
            json!({ "systemId": system_id, "sheet": manifest }),
        );
    }

    /// The GM's client: the computed fields of a character's values as of
    /// `updated_at`.
    pub fn computed(&mut self, c: &Character, computed: &Values) {
        self.command(
            "character.computed",
            json!({ "id": c.id, "updatedAt": c.updated_at, "computed": computed }),
        );
    }

    /// The GM's client: the outcome of a player's action.
    pub fn rules_result(&mut self, request_id: &str, outcome: &RulesOutcome) {
        let d = match outcome {
            RulesOutcome::Done {
                label,
                lines,
                rolls,
                values,
            } => {
                let mut d = json!({
                    "requestId": request_id, "label": label, "lines": lines, "rolls": rolls,
                });
                if let Some(v) = values {
                    d["values"] = json!(v);
                }
                d
            }
            RulesOutcome::Failed(message) => json!({
                "requestId": request_id, "label": "", "lines": [], "rolls": [], "error": message,
            }),
        };
        self.command("rules.result", d);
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
        re: Option<String>,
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
            #[serde(rename_all = "camelCase")]
            struct Game {
                campaign: Campaign,
                #[serde(default)]
                players: Vec<Player>,
                #[serde(default)]
                chat: Vec<ChatMessage>,
                #[serde(default)]
                characters: Vec<Character>,
                #[serde(default)]
                sheet: Option<Value>,
                #[serde(default)]
                active_scene_id: Option<String>,
                #[serde(default)]
                scenes: Vec<SceneItem>,
                #[serde(default)]
                scene: Option<Value>,
                #[serde(default)]
                combat: Option<Value>,
            }
            #[derive(Deserialize)]
            struct Snap {
                me: Me,
                game: Option<Game>,
            }
            let s: Snap = serde_json::from_value(env.d).ok()?;
            let mut snap = Snapshot {
                is_gm: s.me.is_gm,
                player_id: s.me.player_id,
                campaign_name: None,
                players: Vec::new(),
                chat: Vec::new(),
                characters: Vec::new(),
                sheet: None,
                active_scene_id: None,
                scenes: Vec::new(),
                scene: None,
                combat: None,
            };
            if let Some(g) = s.game {
                snap.campaign_name = Some(g.campaign.name);
                snap.players = g.players;
                snap.chat = g.chat;
                snap.characters = g.characters;
                snap.sheet = g.sheet.and_then(sheet);
                snap.active_scene_id = g.active_scene_id;
                snap.scenes = g.scenes;
                snap.scene = g.scene.and_then(|s| serde_json::from_value(s).ok());
                snap.combat = g.combat.and_then(|c| serde_json::from_value(c).ok());
            }
            Some(LiveEvent::Snapshot(Box::new(snap)))
        }
        "character.changed" => serde_json::from_value(env.d)
            .ok()
            .map(|c| LiveEvent::CharacterChanged(Box::new(c))),
        "character.removed" => {
            let id = env.d.get("id")?.as_str()?.to_owned();
            Some(LiveEvent::CharacterRemoved(id))
        }
        "rules.sheet" => sheet(env.d).map(|s| LiveEvent::Sheet(Box::new(s))),
        "rules.run" => serde_json::from_value(env.d)
            .ok()
            .map(|r| LiveEvent::RulesRun(Box::new(r))),
        "rules.failed" => {
            let message = env.d.get("message")?.as_str()?.to_owned();
            Some(LiveEvent::RulesFailed(message))
        }
        "ack" => Some(LiveEvent::Ack {
            re: env.re?,
            d: env.d,
        }),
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
        t => crate::map::parse(t, env.d).map(LiveEvent::Map),
    }
}

/// The sheet of rules.sheet; a manifest this client cannot read is none.
fn sheet(d: Value) -> Option<Sheet> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        system_id: String,
        sheet: Manifest,
    }
    let raw: Raw = serde_json::from_value(d).ok()?;
    Some(Sheet {
        system_id: raw.system_id,
        manifest: raw.sheet,
    })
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
        let changed = r#"{"t":"character.changed","seq":6,"d":{"id":"ch","campaignId":"c","systemId":"example",
            "name":"Ия","values":{"body":3},"computed":{"hp":10},"ownerPlayerId":"p1","createdAt":1,"updatedAt":7}}"#;
        let Some(LiveEvent::CharacterChanged(c)) = parse(changed) else {
            panic!("character")
        };
        assert_eq!(c.owner_player_id.as_deref(), Some("p1"));
        assert_eq!(c.updated_at, 7);
        let sheet = r#"{"t":"rules.sheet","seq":7,"d":{"systemId":"example","sheet":{"id":"example","name":"Пример","version":"1",
            "field":[{"id":"body","label":"Тело","type":"number"}]}}}"#;
        let Some(LiveEvent::Sheet(s)) = parse(sheet) else {
            panic!("sheet")
        };
        assert_eq!(s.manifest.fields[0].id, "body");
        let run = r#"{"t":"rules.run","d":{"requestId":"r1","playerId":"p1","actionId":"attack",
            "character":{"id":"ch","systemId":"example","name":"Ия","values":{}}}}"#;
        assert!(matches!(parse(run), Some(LiveEvent::RulesRun(r)) if r.action_id == "attack"));
        assert!(matches!(
            parse(r#"{"t":"rules.failed","d":{"requestId":"r1","message":"нет"}}"#),
            Some(LiveEvent::RulesFailed(m)) if m == "нет"
        ));
        assert_eq!(parse(r#"{"t":"pong","re":"p-1"}"#), None);
        assert_eq!(parse("nonsense"), None);
    }
}
