// SPDX-License-Identifier: AGPL-3.0-or-later
//! The console of a machine in the browser: a WebSocket on one side, the agent of the machine's host on the other, who
//! asks for what is typed and brings what the machine writes. Here are the sessions that go on; who may open one and what
//! is written down about it, `uflosc-service` knows.
//!
//! A browser cannot send a header with a WebSocket, and a token in an address ends up in logs. So whoever may open a
//! console first gets a ticket, the way every request is made, and comes with it once. A page of another site has neither
//! the ticket nor the right `Origin`.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    Json,
    body::Bytes,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use kernoid_core::{base64url, from_base64url};
use kernoid_crypt::{
    seal::{self, Key},
    secret,
};
use serde::Deserialize;
use tokio::{
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval, sleep, timeout},
};
use uflosc_core::{Change, ConsoleEnd};
use uflosc_protocol::{
    CONSOLE_PIECE_MAX, CONSOLE_WAIT_S, ConsoleAbout, ConsoleAnswer, ConsoleOpen, Direction, Envelope, piece_context,
};
use uflosc_service::{Actor, AppError, Console, now_ms};

use crate::{Access, ApiError, ConsoleTicket, ConsolesSwitch, Problem, Result, Server, Who, actor};

/// How long a ticket counts.
const TICKET: Duration = Duration::from_secs(30);
/// How many tickets wait at most, of everybody.
const TICKETS: usize = 100;
/// How many consoles one person has open at most, and how many the cloud.
const EACH: usize = 4;
const ALL: usize = 16;
/// After how long without a key typed a console is closed, and after how long in any case.
const IDLE: Duration = Duration::from_secs(15 * 60);
const LONGEST: Duration = Duration::from_secs(8 * 60 * 60);
/// How often it is looked whether somebody may still have a console open.
const LOOK: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(5) };
/// How long the login may be impossible to check before that counts as no.
const UNSURE: u32 = 12;
/// How long a host may take to open a console, and to say anything later on. An agent asks at least every
/// [`CONSOLE_WAIT_S`].
const OPENS: Duration = Duration::from_secs(20);
const SILENT: Duration = Duration::from_secs(60);
/// How long a browser may take for a piece.
const TAKES: Duration = Duration::from_secs(10);
/// How much may be typed that the host has not taken yet, in bytes.
const TYPED: usize = 64 * 1024;
/// How much of what a machine writes is carried in a second, in bytes.
const SPEED: u32 = 1024 * 1024;
/// The code a WebSocket is closed with; the reason is the name of the [`ConsoleEnd`].
const CLOSED: u16 = 4000;

/// A ticket for one console, once.
struct Ticket {
    vm: String,
    by: String,
    until: Instant,
}

/// What was typed and not taken yet, sealed.
#[derive(Default)]
struct Typed {
    /// The number of the first piece that is here.
    first: u64,
    pieces: VecDeque<String>,
}

/// A console somebody has open.
struct Session {
    host: String,
    by: String,
    open: ConsoleOpen,
    key: Key,
    typed: Mutex<Typed>,
    /// Counts up when something was typed, or taken.
    moved: watch::Sender<u64>,
    /// The number of the next piece the machine wrote.
    written: tokio::sync::Mutex<u64>,
    out: mpsc::Sender<Vec<u8>>,
    /// When the agent last said something about this; none: never yet.
    heard: Mutex<Option<Instant>>,
    over: watch::Sender<Option<ConsoleEnd>>,
}

impl Session {
    fn id(&self) -> &str {
        &self.open.session
    }

    fn typed(&self) -> MutexGuard<'_, Typed> {
        self.typed.lock().expect("what was typed")
    }

    fn heard(&self) -> MutexGuard<'_, Option<Instant>> {
        self.heard.lock().expect("when it was heard")
    }

    /// The first reason counts.
    fn end(&self, why: ConsoleEnd) {
        self.over.send_if_modified(|over| {
            let first = over.is_none();
            over.get_or_insert(why);
            first
        });
    }

    /// Takes what somebody typed, for the host to fetch.
    fn types(&self, bytes: &[u8]) -> std::result::Result<(), seal::SealError> {
        let mut typed = self.typed();
        for piece in bytes.chunks(CONSOLE_PIECE_MAX) {
            let at = typed.first + typed.pieces.len() as u64;
            let sealed = seal::seal(&self.key, &piece_context(self.id(), Direction::In, at), piece)?;
            typed.pieces.push_back(base64url(&sealed));
        }
        drop(typed);
        self.moved.send_modify(|moved| *moved += 1);
        Ok(())
    }

    /// Whether more may be typed now.
    fn has_room(&self) -> bool {
        self.typed().pieces.iter().map(String::len).sum::<usize>() < TYPED
    }

    /// What was typed from this number on. What comes before has arrived.
    fn take(&self, next: u64) -> Vec<String> {
        let mut typed = self.typed();
        let before = typed.pieces.len();
        while typed.first < next && typed.pieces.pop_front().is_some() {
            typed.first += 1;
        }
        let (pieces, arrived) = (typed.pieces.iter().cloned().collect(), typed.pieces.len() < before);
        drop(typed);
        if arrived {
            self.moved.send_modify(|moved| *moved += 1);
        }
        pieces
    }
}

#[derive(Default)]
struct Open {
    tickets: BTreeMap<[u8; 32], Ticket>,
    sessions: BTreeMap<String, Arc<Session>>,
}

/// The consoles somebody has open, and the tickets for more.
pub(crate) struct Consoles {
    open: Mutex<Open>,
    /// Counts up when there is a new one.
    wanted: watch::Sender<u64>,
}

impl std::fmt::Debug for Consoles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Consoles(…)")
    }
}

impl Default for Consoles {
    fn default() -> Self {
        Consoles { open: Mutex::default(), wanted: watch::Sender::new(0) }
    }
}

impl Consoles {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().expect("the consoles")
    }

    /// Who has the console of a machine open.
    pub(crate) fn user(&self, vm: &str) -> Option<String> {
        self.open().sessions.values().find(|session| session.open.vm == vm).map(|session| session.by.clone())
    }

    /// Whether there may be one more.
    fn room(open: &Open, by: &str, vm: &str) -> Result<()> {
        let sessions = || open.sessions.values();
        if sessions().any(|session| session.open.vm == vm) {
            return Err(AppError::Conflict("somebody has this console open already").into());
        }
        if sessions().count() >= ALL || sessions().filter(|session| session.by == by).count() >= EACH {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too many consoles are open: close one first"));
        }
        Ok(())
    }

    fn ticket(&self, by: &str, vm: &str) -> Result<String> {
        let mut open = self.open();
        Self::room(&open, by, vm)?;
        let now = Instant::now();
        open.tickets.retain(|_, ticket| ticket.until > now);
        if open.tickets.len() >= TICKETS {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many consoles are asked for: try again soon",
            ));
        }
        let token = secret::token().map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "no randomness"))?;
        let ticket = Ticket { vm: vm.to_owned(), by: by.to_owned(), until: now + TICKET };
        open.tickets.insert(secret::lookup_hash(&token), ticket);
        Ok(token)
    }

    /// Uses a ticket up. It counts for whoever got it and for its machine, and not again, whatever comes of it.
    fn punch(&self, token: &str, by: &str, vm: &str) -> bool {
        let ticket = self.open().tickets.remove(&secret::lookup_hash(token));
        ticket.is_some_and(|ticket| ticket.by == by && ticket.vm == vm && ticket.until > Instant::now())
    }

    /// The session of this host.
    fn session(&self, host: &str, id: &str) -> Option<Arc<Session>> {
        self.open().sessions.get(id).filter(|session| session.host == host).cloned()
    }

    /// The sessions a host is to open. One it had and does not know any more is over: its agent was restarted.
    fn offers(&self, host: &str, known: &[String]) -> Vec<ConsoleOpen> {
        let open = self.open();
        let missing =
            open.sessions.values().filter(|session| session.host == host && !known.contains(&session.open.session));
        let (lost, new): (Vec<_>, Vec<_>) = missing.partition(|session| session.heard().is_some());
        lost.iter().for_each(|session| session.end(ConsoleEnd::Host));
        new.iter().map(|session| session.open.clone()).collect()
    }

    /// Ends every console, or those of one machine.
    pub(crate) fn end(&self, vm: Option<&str>, why: ConsoleEnd) {
        let open = self.open();
        let sessions = open.sessions.values().filter(|session| vm.is_none_or(|vm| session.open.vm == vm));
        sessions.for_each(|session| session.end(why));
    }
}

/// Asks for the console of a machine: a ticket, which opens it once and soon. For administrators: with the images of uflosc
/// it is root in the machine.
#[utoipa::path(post, path = "/api/v1/vms/{id}/console", params(("id" = String, Path)),
    responses((status = 200, body = ConsoleTicket), (status = 403, body = Problem), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 429, body = Problem)))]
pub(crate) async fn ask_console(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
) -> Result<Json<ConsoleTicket>> {
    server.workspace().may_open_console(&actor, &id)?;
    let ticket = server.consoles.ticket(&actor.id, &id)?;
    Ok(Json(ConsoleTicket { ticket, expires_ms: now_ms() + TICKET.as_millis() as u64 }))
}

/// Whether the consoles of machines can be opened at all. Switching them off closes those that are open. For administrators.
#[utoipa::path(put, path = "/api/v1/consoles", request_body = ConsolesSwitch,
    responses((status = 204), (status = 403, body = Problem)))]
pub(crate) async fn set_consoles(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<ConsolesSwitch>,
) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::ConsolesSet { vm: None, on: new.on })?;
    if !new.on {
        server.consoles.end(None, ConsoleEnd::SwitchedOff);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Whether the console of this machine can be opened. Switching it off closes it. For administrators.
#[utoipa::path(put, path = "/api/v1/vms/{id}/console", params(("id" = String, Path)), request_body = ConsolesSwitch,
    responses((status = 204), (status = 403, body = Problem), (status = 404, body = Problem)))]
pub(crate) async fn set_console(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
    Json(new): Json<ConsolesSwitch>,
) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::ConsolesSet { vm: Some(id.clone()), on: new.on })?;
    if !new.on {
        server.consoles.end(Some(&id), ConsoleEnd::SwitchedOff);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The ticket in the address.
#[derive(Debug, Deserialize)]
pub(crate) struct Entry {
    #[serde(default)]
    ticket: String,
}

/// The origin in an address: what comes before its path, without the port everybody knows.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let (scheme, host) = (scheme.to_ascii_lowercase(), rest.split(['/', '?', '#']).next()?.to_ascii_lowercase());
    let usual = if scheme == "https" { ":443" } else { ":80" };
    Some(format!("{scheme}://{}", host.strip_suffix(usual).unwrap_or(&host)))
}

/// Whether a request comes from uflosc's own page. A program that is no browser names no origin, and no cookie either.
fn from_own_page(server: &Server, headers: &HeaderMap) -> bool {
    let said = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let Some(origin) = said(header::ORIGIN) else {
        return !headers.contains_key(header::ORIGIN) && !headers.contains_key(header::COOKIE);
    };
    let own = match &server.access {
        Access::Local => origin_of(&format!("http://{}", said(header::HOST).unwrap_or_default())),
        Access::Login(login, _) => origin_of(&server.login(login, headers).relying_party().settings().redirect_uri),
    };
    own.is_some() && origin_of(origin) == own
}

/// The console of a machine, as a WebSocket: binary messages are what is typed and what the machine writes, byte by byte.
/// It is closed with the code 4000 and, as the reason, why. Nothing else is said in it.
#[utoipa::path(get, path = "/api/v1/vms/{id}/console/stream", params(("id" = String, Path), ("ticket" = String, Query)),
    responses((status = 101), (status = 403, body = Problem)))]
pub(crate) async fn stream_console(
    State(server): State<Server>,
    Who(who): Who,
    Path(id): Path<String>,
    Query(entry): Query<Entry>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let refused = |text: &str| ApiError::new(StatusCode::FORBIDDEN, text).into_response();
    // First: whoever shows a ticket has used it up, also from elsewhere.
    let counts = server.consoles.punch(&entry.ticket, &who.id, &id);
    if !from_own_page(&server, &headers) {
        return refused("a console is opened from uflosc's own page only");
    }
    if !counts {
        return refused("the ticket does not count (any more): ask for a new one");
    }
    let upgrade = upgrade.max_message_size(TYPED).max_frame_size(TYPED);
    upgrade.on_upgrade(move |socket| carry(server, who, id, headers, socket))
}

async fn close(mut socket: WebSocket, reason: &'static str) {
    let frame = CloseFrame { code: CLOSED, reason: reason.into() };
    let _ = timeout(TAKES, socket.send(Message::Close(Some(frame)))).await;
}

/// Opens the console and carries it until its end.
async fn carry(server: Server, who: Actor, vm: String, headers: HeaderMap, mut socket: WebSocket) {
    let (out, mut written) = mpsc::channel(4);
    let opened = {
        // Both at once, so that nobody comes in between.
        let (mut workspace, mut open) = (server.workspace(), server.consoles.open());
        Consoles::room(&open, &who.id, &vm).ok().and_then(|()| workspace.open_console(&who, &vm).ok()).map(|console| {
            let Console { host, open: offer, key } = console;
            let session = Arc::new(Session {
                host,
                by: who.id.clone(),
                open: offer,
                key,
                typed: Mutex::default(),
                moved: watch::Sender::new(0),
                written: tokio::sync::Mutex::new(0),
                out,
                heard: Mutex::new(None),
                over: watch::Sender::new(None),
            });
            open.sessions.insert(session.id().to_owned(), session.clone());
            session
        })
    };
    let Some(session) = opened else { return close(socket, "refused").await };
    server.consoles.wanted.send_modify(|wanted| *wanted += 1);

    let why = watch_over(&server, &who, &headers, &session, &mut socket, &mut written).await;
    session.end(why);
    server.consoles.open().sessions.remove(session.id());
    if let Err(error) = server.workspace().close_console(&who.id, session.id(), why) {
        eprintln!("the end of a console cannot be written down: {error}");
    }
    if matches!(why, ConsoleEnd::Off | ConsoleEnd::Host) {
        // The last words of the machine.
        while let Ok(piece) = written.try_recv() {
            let _ = timeout(TAKES, socket.send(Message::Binary(piece.into()))).await;
        }
    }
    close(socket, why.name()).await;
}

async fn watch_over(
    server: &Server,
    who: &Actor,
    headers: &HeaderMap,
    session: &Session,
    socket: &mut WebSocket,
    written: &mut mpsc::Receiver<Vec<u8>>,
) -> ConsoleEnd {
    let began = Instant::now();
    let (mut typed, mut unsure) = (began, 0);
    let (mut over, mut moved) = (session.over.subscribe(), session.moved.subscribe());
    let mut look = interval(LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let why = *over.borrow_and_update();
        if let Some(why) = why {
            return why;
        }
        tokio::select! {
            changed = over.changed() => if changed.is_err() { return ConsoleEnd::Host },
            _ = moved.changed() => {}
            message = socket.recv(), if session.has_room() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    typed = Instant::now();
                    if session.types(&bytes).is_err() {
                        return ConsoleEnd::Host;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return ConsoleEnd::Left,
                Some(Ok(_)) => {}
            },
            Some(piece) = written.recv() => {
                match timeout(TAKES, socket.send(Message::Binary(piece.into()))).await {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => return ConsoleEnd::Left,
                    Err(_) => return ConsoleEnd::Slow,
                }
            }
            _ = look.tick() => {
                let heard = *session.heard();
                if heard.map_or(began.elapsed() > OPENS, |heard| heard.elapsed() > SILENT) {
                    return ConsoleEnd::Host;
                }
                if began.elapsed() > LONGEST {
                    return ConsoleEnd::Long;
                }
                if typed.elapsed() > IDLE {
                    return ConsoleEnd::Idle;
                }
                if !server.workspace().cloud().vms.contains_key(&session.open.vm) {
                    return ConsoleEnd::Off;
                }
                match actor(server, &Method::GET, headers, true).await {
                    Ok(now) if now.id != who.id => return ConsoleEnd::LoggedOut,
                    Ok(now) if !now.opens_consoles() => return ConsoleEnd::NoRole,
                    Ok(_) => unsure = 0,
                    Err(answer) if answer.status().is_server_error() && unsure < UNSURE => unsure += 1,
                    Err(answer) if answer.status() == StatusCode::FORBIDDEN => return ConsoleEnd::NoRole,
                    Err(_) => return ConsoleEnd::LoggedOut,
                }
                // Says whether the browser is still there.
                match timeout(TAKES, socket.send(Message::Ping(Bytes::new()))).await {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => return ConsoleEnd::Left,
                    Err(_) => return ConsoleEnd::Slow,
                }
            }
        }
    }
}

/// The agent of a host about consoles.
pub(crate) async fn host_console(
    State(server): State<Server>,
    Json(envelope): Json<Envelope>,
) -> Result<Json<Envelope>> {
    let ask = server.workspace().hear_console(&envelope)?;
    let mut answer = ConsoleAnswer { ask: ask.ask, ..ConsoleAnswer::default() };
    let wait = Duration::from_secs(CONSOLE_WAIT_S);
    let id = match &ask.about {
        ConsoleAbout::Wait { .. } => None,
        ConsoleAbout::Output { session, .. }
        | ConsoleAbout::Input { session, .. }
        | ConsoleAbout::End { session, .. } => Some(session),
    };
    let session = id.and_then(|id| server.consoles.session(&ask.host, id));
    if let Some(session) = &session {
        *session.heard() = Some(Instant::now());
    }
    answer.over = id.is_some() && session.is_none();
    match (ask.about, session) {
        (ConsoleAbout::Wait { known }, _) => {
            let mut wanted = server.consoles.wanted.subscribe();
            let offered = async {
                loop {
                    wanted.borrow_and_update();
                    let open = server.consoles.offers(&ask.host, &known);
                    if !open.is_empty() || wanted.changed().await.is_err() {
                        return open;
                    }
                }
            };
            answer.open = timeout(wait, offered).await.unwrap_or_default();
        }
        (ConsoleAbout::Output { at, data, .. }, Some(session)) => {
            let mut next = session.written.lock().await;
            if at > *next {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "a piece is missing"));
            }
            // Less: it has arrived, only the answer did not.
            if at == *next {
                let sealed = from_base64url(&data).unwrap_or_default();
                let piece = seal::open(&session.key, &piece_context(session.id(), Direction::Out, at), &sealed);
                let piece = piece.map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "not a piece of this session"))?;
                let size = piece.len() as u32;
                match timeout(TAKES, session.out.send(piece.to_vec())).await {
                    Ok(Ok(())) => *next += 1,
                    Ok(Err(_)) => answer.over = true,
                    Err(_) => {
                        session.end(ConsoleEnd::Slow);
                        answer.over = true;
                    }
                }
                sleep(Duration::from_secs(1) * size / SPEED).await;
            }
        }
        (ConsoleAbout::Input { next, .. }, Some(session)) => {
            let (mut moved, mut over) = (session.moved.subscribe(), session.over.subscribe());
            let typed = async {
                loop {
                    moved.borrow_and_update();
                    let pieces = session.take(next);
                    if !pieces.is_empty() || over.borrow_and_update().is_some() {
                        return pieces;
                    }
                    tokio::select! {
                        _ = moved.changed() => {}
                        _ = over.changed() => {}
                    }
                }
            };
            answer.input = timeout(wait, typed).await.unwrap_or_default();
            answer.over = session.over.borrow().is_some();
        }
        (ConsoleAbout::End { off, .. }, Some(session)) => {
            session.end(if off { ConsoleEnd::Off } else { ConsoleEnd::Host });
        }
        (_, None) => {}
    }
    Ok(Json(server.workspace().answer_console(&answer)))
}

#[cfg(test)]
mod tests;
