//! The chat's loop: one connection, the terminal's events and one deadline in
//! a `select!`, so the chat is quiet by construction. It draws on events and
//! on the dock's own clock while something runs, at most 30 times a second,
//! and runs no timer otherwise. A lost connection is tried again with
//! backoff, and the session watched again.

use std::collections::HashMap;
use std::future::Future;
use std::io::Write;
use std::pin::Pin;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::Event as TermEvent;
use theseus_client::program_status::Reporter;
use theseus_client::Conn;
use theseus_protocol::{
    ConfirmRequest, Id, Message, RpcError, SessionHistoryResult, TurnSubmitResult,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::Instant;

use super::atfile::{walk, Walked};
use super::dock;
use super::env;
use super::screen::Screen;
use super::state::{Chat, Effect, Purpose};

/// How the loop gets a connection again: a socket in the binary, a scripted
/// daemon in tests.
pub type Connector = Box<dyn FnMut() -> Pin<Box<dyn Future<Output = Result<Conn>> + Send>> + Send>;

const RETRY_FIRST_MS: u64 = 500;
const RETRY_MAX_MS: u64 = 10_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// At most 30 frames a second.
pub const FRAME: Duration = Duration::from_millis(33);

/// A finished `@` listing.
type Listing = Result<Walked, String>;
type ImagesRead = Result<Vec<theseus_protocol::Attachment>, String>;

/// A read of the conversation, taken from a `session.history` answer before the
/// chat consumes it (issue 78): whether a turn runs and which cards wait.
struct Seen {
    sid: String,
    /// A recovery, and whether the chat was waiting for it.
    recovery: Option<bool>,
    running: bool,
    confirms: Vec<ConfirmRequest>,
}

enum Woke {
    Daemon(Result<Option<Message>>),
    Terminal(Option<TermEvent>),
    Deadline,
    Signal,
    Files(Option<Listing>),
    Images(Option<ImagesRead>),
    History(Option<Result<(), String>>),
}

fn retry_ms(attempt: u32) -> u64 {
    RETRY_FIRST_MS
        .saturating_mul(1u64 << attempt.saturating_sub(1).min(16))
        .min(RETRY_MAX_MS)
}

pub struct Runner {
    pub chat: Chat,
    conn: Option<Conn>,
    connect: Connector,
    events: UnboundedReceiver<TermEvent>,
    pending: HashMap<Id, Purpose>,
    attempt: u32,
    retry_at: Option<Instant>,
    recovery_retries: HashMap<String, (Option<Instant>, u32)>,
    screen: Screen,
    /// Where the terminal's bytes go: stdout in the binary, a buffer in tests.
    pub out: Box<dyn Write + Send>,
    /// The conversation's state as the terminal's records (issue 78): off in a
    /// test, and in the binary where colour is and stdout is a terminal.
    pub reporter: Reporter,
    /// The frame's interval: `FRAME`, or zero in tests.
    pub frame: Duration,
    last_draw: Option<Instant>,
    draw_at: Option<Instant>,
    dirty: bool,
    quit: bool,
    clock: fn() -> u64,
    pub signals: Option<UnboundedReceiver<()>>,
    /// `@` listings, finished off the loop's thread (`Effect::ListFiles`).
    files_tx: UnboundedSender<Listing>,
    files_rx: UnboundedReceiver<Listing>,
    /// Image reads, finished off the loop's thread (`Effect::ReadImages`).
    images_tx: UnboundedSender<ImagesRead>,
    images_rx: UnboundedReceiver<ImagesRead>,
    /// Frames drawn, for a test that holds the redraw count.
    pub frames: u64,
    history_tx: UnboundedSender<Result<(), String>>,
    history_rx: UnboundedReceiver<Result<(), String>>,
}

impl Runner {
    pub fn new(
        chat: Chat,
        conn: Option<Conn>,
        connect: Connector,
        events: UnboundedReceiver<TermEvent>,
        clock: fn() -> u64,
    ) -> Self {
        let (files_tx, files_rx) = tokio::sync::mpsc::unbounded_channel();
        let (images_tx, images_rx) = tokio::sync::mpsc::unbounded_channel();
        let (history_tx, history_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            chat,
            conn,
            connect,
            events,
            pending: HashMap::new(),
            attempt: 0,
            retry_at: None,
            recovery_retries: HashMap::new(),
            screen: Screen::default(),
            out: Box::new(std::io::sink()),
            reporter: Reporter::off(),
            frame: FRAME,
            last_draw: None,
            draw_at: None,
            dirty: true,
            quit: false,
            clock,
            signals: None,
            files_tx,
            files_rx,
            images_tx,
            images_rx,
            frames: 0,
            history_tx,
            history_rx,
        }
    }

    #[cfg(test)]
    pub fn quitting(&self) -> bool {
        self.quit
    }

    /// The way out a quit takes, for a test that reads its bytes.
    #[cfg(test)]
    pub fn leave(&mut self) {
        self.finish();
    }

    /// Run until the person leaves. The first frame is drawn before anything
    /// is asked of the daemon, so the prompt is ready at once.
    pub async fn run(&mut self) -> Result<()> {
        self.start().await;
        while !self.quit {
            self.step().await?;
        }
        self.last_look().await;
        self.finish();
        Ok(())
    }

    /// The last board this chat showed is the store's look the next start
    /// tells from (issue 46): sent on the way out, and waited for a moment so
    /// it reaches the daemon before the connection closes.
    async fn last_look(&mut self) {
        let position = self.chat.board_position();
        let (Some(Effect::Call(c)), Some(conn)) = (self.chat.look(position), self.conn.as_mut())
        else {
            return;
        };
        let look = conn.call(c.method, c.params, |_, _| {});
        if let Ok(Ok(v)) = tokio::time::timeout(Duration::from_millis(500), look).await {
            for e in self.chat.look_said(&v) {
                if let Effect::StoreLook(path, look) = e {
                    let _ = theseus_client::seen::record_store_look(&path, look);
                }
            }
        }
    }

    /// The first frame, then the first questions to the daemon.
    pub async fn start(&mut self) {
        self.chat.now_ms = (self.clock)();
        self.draw();
        let idle = self.reporter.idle();
        self.write(&idle);
        if self.conn.is_some() {
            let effects = self.chat.connected((self.clock)());
            self.apply(effects).await;
        } else {
            self.retry_at = Some(Instant::now());
        }
    }

    /// One wake: a message, a key, a deadline or a signal; then a draw if one
    /// is due.
    pub async fn step(&mut self) -> Result<()> {
        let deadline = self.deadline();
        let woke = {
            let conn = &mut self.conn;
            let events = &mut self.events;
            let signals = &mut self.signals;
            let files = &mut self.files_rx;
            let images = &mut self.images_rx;
            let history = &mut self.history_rx;
            tokio::select! {
                m = async {
                    match conn {
                        Some(c) => c.next().await,
                        None => std::future::pending().await,
                    }
                } => Woke::Daemon(m),
                e = events.recv() => Woke::Terminal(e),
                f = files.recv() => Woke::Files(f),
                i = images.recv() => Woke::Images(i),
                h = history.recv() => Woke::History(h),
                _ = async {
                    match deadline {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => Woke::Deadline,
                () = async {
                    let got = match signals {
                        Some(rx) => rx.recv().await,
                        None => None,
                    };
                    if got.is_none() {
                        std::future::pending::<()>().await;
                    }
                } => Woke::Signal,
            }
        };
        let now = (self.clock)();
        self.chat.now_ms = now;
        match woke {
            Woke::Daemon(Ok(Some(msg))) => self.message(msg).await,
            Woke::Daemon(Ok(None) | Err(_)) => self.lost_connection(),
            Woke::Terminal(Some(e)) => self.terminal(e).await,
            // The terminal's reader ended, or a signal came: leave as a quit does.
            Woke::Terminal(None) | Woke::Signal => {
                let effects = self.chat.leave();
                self.apply(effects).await;
            }
            Woke::Files(Some(w)) => {
                self.chat.at_walked(w);
                self.dirty = true;
            }
            Woke::Files(None)
            | Woke::Images(None)
            | Woke::History(None)
            | Woke::History(Some(Ok(()))) => {}
            Woke::History(Some(Err(error))) => {
                self.chat
                    .flash(format!("could not save input history: {error}"));
                self.dirty = true;
            }
            Woke::Images(Some(read)) => {
                let effects = self.chat.images_read(read);
                self.dirty = true;
                self.apply(effects).await;
            }
            Woke::Deadline => self.deadlines().await,
        }
        self.maybe_draw();
        Ok(())
    }

    /// The soonest of: the retry, the next frame, and what the chat asks for.
    fn deadline(&self) -> Option<Instant> {
        let now_ms = (self.clock)();
        let chat = self
            .chat
            .deadline()
            .map(|at| Instant::now() + Duration::from_millis(at.saturating_sub(now_ms)));
        [self.retry_at, self.draw_at, chat]
            .into_iter()
            .flatten()
            .chain(self.recovery_retries.values().filter_map(|(at, _)| *at))
            .min()
    }

    async fn deadlines(&mut self) {
        let now = Instant::now();
        if self.retry_at.is_some_and(|at| at <= now) {
            self.retry_at = None;
            self.reconnect().await;
        }
        self.recovery_retries
            .retain(|sid, _| self.chat.recovering.contains(sid));
        let due: Vec<_> = self
            .recovery_retries
            .iter_mut()
            .filter_map(|(sid, (at, _))| {
                if at.is_some_and(|at| at <= now) {
                    *at = None;
                    Some(sid.clone())
                } else {
                    None
                }
            })
            .collect();
        for sid in due {
            let effects = self.chat.recover_session(&sid);
            self.apply(effects).await;
        }
        if self.draw_at.is_some_and(|at| at <= now) {
            self.draw_at = None;
            self.dirty = true;
        }
        if self.chat.tick((self.clock)()) {
            self.dirty = true;
        }
        let effects = self.chat.pane_due((self.clock)());
        self.apply(effects).await;
        // The banner or a notice ended: its lines are waiting.
        if !self.chat.out.is_empty() {
            self.dirty = true;
        }
    }

    async fn reconnect(&mut self) {
        let connecting = (self.connect)();
        match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(Ok(conn)) => {
                self.conn = Some(conn);
                self.attempt = 0;
                let effects = self.chat.connected((self.clock)());
                self.apply(effects).await;
            }
            _ => self.schedule_retry(),
        }
        self.dirty = true;
    }

    fn lost_connection(&mut self) {
        self.conn = None;
        self.pending.clear();
        self.recovery_retries.clear();
        self.schedule_retry();
        self.dirty = true;
    }

    fn schedule_retry(&mut self) {
        self.attempt += 1;
        let wait = retry_ms(self.attempt);
        self.retry_at = Some(Instant::now() + Duration::from_millis(wait));
        self.chat.disconnected();
    }

    /// Tell the terminal the conversation's state (issue 78): its own events
    /// (a task's, shown in a view, are not), and a turn's result as
    /// `turn.submit` answers it, which a lost notification cannot take away.
    fn report(&mut self, msg: &Message) {
        if !self.reporter.is_on() {
            return;
        }
        if let Some(sid) = self.chat.main_session() {
            self.reporter.follow(&sid);
        }
        let bytes = match msg {
            Message::Notification(n) => self.reporter.notification(&n.method, &n.params),
            Message::Response(r) => match (self.pending.get(&r.id), &r.result) {
                (Some(Purpose::Submit(_)), Some(v)) => {
                    serde_json::from_value::<TurnSubmitResult>(v.clone())
                        .map(|t| self.reporter.ended(&t))
                        .unwrap_or_default()
                }
                _ => Vec::new(),
            },
            Message::Request(_) => Vec::new(),
        };
        self.write(&bytes);
    }

    /// The work running under the conversation, as records of its own: a task or a
    /// job each, from the board this chat already holds (issue 78).
    fn report_children(&mut self) {
        if self.reporter.is_on() {
            let bytes = self.reporter.children(self.chat.board.views.values());
            self.write(&bytes);
        }
    }

    /// What a `session.history` answer says of the conversation, for a client that
    /// opens one already under way or that read it again after a gap.
    fn seen(
        &self,
        purpose: &Purpose,
        result: &Result<serde_json::Value, RpcError>,
    ) -> Option<Seen> {
        if !self.reporter.is_on() {
            return None;
        }
        let (sid, recovery) = match purpose {
            Purpose::History(sid) => (sid, None),
            Purpose::Recover(sid, _) => (sid, Some(self.chat.recovering.contains(sid))),
            _ => return None,
        };
        let h =
            serde_json::from_value::<SessionHistoryResult>(result.as_ref().ok()?.clone()).ok()?;
        Some(Seen {
            sid: sid.clone(),
            recovery,
            running: h.turn_running?,
            confirms: h.pending_confirms,
        })
    }

    /// Tell the terminal what a read says, once the chat has taken it: a task's
    /// history is not the conversation's, and a recovery the chat found stale (an
    /// event came after it was asked for) is read again, not told.
    fn report_seen(&mut self, seen: &Seen) {
        if self.chat.main_session().as_deref() != Some(seen.sid.as_str()) {
            return;
        }
        let accepted = match seen.recovery {
            Some(was_waiting) => was_waiting && !self.chat.recovering.contains(&seen.sid),
            None => true,
        };
        if accepted {
            let bytes = self.reporter.observed(seen.running, &seen.confirms);
            self.write(&bytes);
        }
    }

    async fn message(&mut self, msg: Message) {
        self.report(&msg);
        let effects = match msg {
            Message::Notification(n) => self.chat.notified(&n.method, &n.params),
            Message::Response(r) => match self.pending.remove(&r.id) {
                Some(purpose) => {
                    let result = match r.error {
                        Some(e) => Err(e),
                        None => Ok(r.result.unwrap_or(serde_json::Value::Null)),
                    };
                    let seen = self.seen(&purpose, &result);
                    let effects = self.chat.answered(purpose, result);
                    if let Some(seen) = &seen {
                        self.report_seen(seen);
                    }
                    effects
                }
                None => Vec::new(),
            },
            Message::Request(_) => Vec::new(),
        };
        self.apply(effects).await;
        self.report_children();
        self.recovery_retries
            .retain(|sid, _| self.chat.recovering.contains(sid));
        self.dirty = true;
    }

    async fn terminal(&mut self, e: TermEvent) {
        let effects = match e {
            TermEvent::Key(k) => self.chat.key(k),
            // One event, never keys (theseus-8hcg).
            TermEvent::Paste(text) => self.chat.paste(&text),
            TermEvent::Resize(w, h) => {
                self.chat.resized(w, h);
                Vec::new()
            }
            _ => return,
        };
        self.apply(effects).await;
        self.dirty = true;
    }

    async fn apply(&mut self, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::RecoverLater(sid) => {
                    let (at, attempt) = self.recovery_retries.entry(sid).or_insert((None, 0));
                    *attempt = attempt.saturating_add(1);
                    *at = Some(Instant::now() + Duration::from_millis(retry_ms(*attempt)));
                }
                Effect::Quit => self.quit = true,
                Effect::Bell => self.write(b"\x07"),
                Effect::StoreLook(path, look) => {
                    drop(tokio::task::spawn_blocking(move || {
                        let _ = theseus_client::seen::record_store_look(&path, look);
                    }));
                }
                Effect::SaveHistory(messages) => self.save_history(messages),
                Effect::ReadImages(list) => {
                    let tx = self.images_tx.clone();
                    drop(tokio::task::spawn_blocking(move || {
                        let _ = tx.send(super::atfile::read_images(list));
                    }));
                }
                Effect::ListFiles { dir, roots } => {
                    let tx = self.files_tx.clone();
                    drop(tokio::task::spawn_blocking(move || {
                        let _ = tx.send(walk(std::path::Path::new(&dir), &roots));
                    }));
                }
                // A panel's pane asks for nothing but its reads, whatever made the call.
                Effect::Call(call)
                    if self.chat.is_pane() && !super::panel_pane::READS.contains(&call.method) => {}
                Effect::Call(call) => {
                    let Some(conn) = self.conn.as_mut() else {
                        // Not connected: the answer to a send is lost, and the
                        // person is told.
                        if matches!(call.purpose, Purpose::Submit(_)) {
                            self.chat.flash("not connected · the message was not sent");
                        }
                        continue;
                    };
                    match conn.send(call.method, call.params).await {
                        Ok(id) => {
                            // The owner interrupted: nothing runs now (issue 78).
                            if matches!(call.purpose, Purpose::Stop) {
                                let idle = self.reporter.interrupted();
                                self.write(&idle);
                            }
                            self.pending.insert(id, call.purpose);
                        }
                        Err(_) => self.lost_connection(),
                    }
                }
            }
        }
    }

    /// The directory's history, written off the loop's thread.
    fn save_history(&self, messages: Vec<String>) {
        // Each SaveHistory follows one editor.take(). Only that new entry
        // belongs to this write; other windows may have newer history already.
        let Some(message) = messages.last().cloned() else {
            return;
        };
        let (Some(path), dir) = (
            self.chat.cfg.history_path.clone(),
            self.chat.cfg.dir.clone(),
        ) else {
            return;
        };
        let errors = self.history_tx.clone();
        drop(tokio::task::spawn_blocking(move || {
            let _ =
                errors.send(env::save_history(&path, &dir, &[message]).map_err(|e| e.to_string()));
        }));
    }

    fn write(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            let _ = self.out.write_all(bytes).and_then(|()| self.out.flush());
        }
    }

    /// Draw if something changed and a frame is due; else ask for a deadline
    /// at the next frame.
    fn maybe_draw(&mut self) {
        if !self.dirty && self.chat.out.is_empty() {
            return;
        }
        let now = Instant::now();
        match self.last_draw {
            Some(last) if now < last + self.frame => self.draw_at = Some(last + self.frame),
            _ => self.draw(),
        }
    }

    fn draw(&mut self) {
        let width = usize::from(self.chat.width);
        let d = dock::build(&self.chat);
        let scroll = std::mem::take(&mut self.chat.out);
        let bytes = self.screen.frame(&scroll, &d, width, self.chat.cfg.color);
        self.write(&bytes);
        self.last_draw = Some(Instant::now());
        self.draw_at = None;
        self.dirty = false;
        self.frames += 1;
    }

    /// On the way out: the dock comes off, the last lines are written, and
    /// the cursor is left at the start of a fresh line.
    fn finish(&mut self) {
        let width = usize::from(self.chat.width);
        let clear = self.screen.clear();
        self.write(&clear);
        let rest = std::mem::take(&mut self.chat.out);
        let mut text = String::new();
        for l in rest {
            text.push_str(&l);
            text.push_str("\x1b[K\r\n");
        }
        let _ = width;
        self.write(text.as_bytes());
        let cleared = self.reporter.finish();
        self.write(&cleared);
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[tokio::test]
    async fn an_old_window_saves_only_its_new_line() {
        let folder = tempfile::tempdir().unwrap();
        let mut cfg = super::super::tests::cfg(folder.path().to_path_buf());
        cfg.dir = "/project".into();
        let recent: Vec<String> = (0..200).map(|i| format!("recent {i}")).collect();
        env::save_history(folder.path(), &cfg.dir, &recent).unwrap();
        let chat = Chat::new(cfg, super::super::tests::T0);
        let (_, events) = tokio::sync::mpsc::unbounded_channel();
        let connect: Connector = Box::new(|| Box::pin(std::future::pending()));
        let mut runner = Runner::new(chat, None, connect, events, || super::super::tests::T0);
        let mut old: Vec<String> = (0..199).map(|i| format!("old {i}")).collect();
        old.push("new line".into());
        runner.save_history(old);
        runner.history_rx.recv().await.unwrap().unwrap();
        let saved = env::load_history(folder.path(), "/project");
        assert_eq!(saved.len(), 200);
        assert_eq!(saved.first().map(String::as_str), Some("recent 1"));
        assert_eq!(saved.last().map(String::as_str), Some("new line"));
    }
}
