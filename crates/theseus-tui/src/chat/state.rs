//! The chat's state and every change to it. It does no I/O: a key, a paste, a
//! daemon message or the clock goes in, and the requests to send come out as
//! [`Effect`]s, with the finished lines in [`Chat::out`] for the scrollback
//! (the runner writes them once and never again).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::KeyEvent;
use serde_json::{json, Value};
use theseus_protocol::modes::{PlanItem, SessionMode};
use theseus_protocol::{method, warm::Typist, ConfirmRequest};

use super::atfile::Resolved;
use super::banner;
use super::commands;
use super::editor::Editor;
use super::keys::{self, Action};
use super::live::Live;
use super::render_seam::reply_lines;
use super::style::{one, render, span, wrap_words, Line, Sty};

/// What the chat's requests carry as their author.
pub const AUTHOR: &str = "theseus chat";

/// How the chat finds its conversation when none is named (theseus-6yka).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Start {
    /// A new conversation: bare `theseus`.
    #[default]
    New,
    /// This directory's last conversation: `theseus -c`.
    Continue,
    /// The picker: `theseus -r`.
    Pick,
}

/// What the chat is told when it starts.
#[derive(Debug, Clone)]
pub struct Cfg {
    /// The directory it works in, absolute.
    pub dir: String,
    /// `dir` with the home written `~`.
    pub shown_dir: String,
    pub branch: Option<String>,
    /// A conversation to go on with, as the person named it.
    pub resume: Option<String>,
    /// With none named: a new conversation, the last here, or a pick.
    pub start: Start,
    pub color: bool,
    /// This directory's messages, oldest first.
    pub history: Vec<String>,
    pub history_path: Option<PathBuf>,
    /// The machine's seen file (theseus-xock5); none keeps the chat apart from it.
    pub seen_path: Option<PathBuf>,
    /// `--task ID [--inspect]`: open a task's view, joined unless inspecting
    /// (theseus-rrkb7).
    pub task: Option<(String, bool)>,
    /// Be the read-only pane of this panel, and no chat.
    pub panel: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    Health,
    Open,
    /// `tool.list`, for the roots an `@` listing stays inside.
    AtRoots,
    /// The newest sessions, for the banner's last conversation.
    ListLast,
    /// All sessions, to find the one a person named.
    ListResume(String),
    /// This directory's sessions, for `-c`.
    ListContinue,
    /// This directory's sessions with their words, for the picker.
    ListPick,
    /// Every directory's, when Tab widens the picker.
    ListWide,
    /// The turns above the replay, for `/history`.
    Earlier(String),
    History(String),
    Recover(String, u64),
    Watch,
    Submit(String),
    Answer,
    Typing,
    /// `execution.stop`: Esc.
    Stop,
    /// `/context`: the session's last compile, by part.
    Context,
    /// One of `/why`'s four reads.
    Why(super::why::WhyPart),
    /// `/cost`: the day, from health.
    Cost,
    /// Rewind (theseus-23rk): the picker's messages, a restore of the files,
    /// and a fork at the node before the message.
    RewindPoints,
    RewindRestore(super::rewind::Rewinding),
    RewindFork(super::rewind::Rewinding),
    /// The conversation's work board (theseus-mnd9g).
    WorkWatch,
    /// A task's question answered: who asked, and with what.
    TaskAnswer {
        who: String,
        option: String,
    },
    /// `/cancel`: the id as typed.
    Cancel(String),
    /// `session.mode`: read when the conversation opens, set by Shift+Tab
    /// (theseus-lyxy).
    Mode,
    /// `work.digest` since the store's look (theseus-xock5, issue 46).
    Welcome,
    /// `work.look`: the operator was shown the board here (issue 46).
    Look,
    /// `chat --task ID`: every session, to find the task and its parent.
    ListTask {
        given: String,
        join: bool,
    },
    /// A line sent to the task joined: kept, to go to the mainline if the
    /// task has ended.
    TaskSubmit {
        text: String,
    },
    /// `turn.inspect` for the task's last turn: its link.
    TaskInspect,
    /// `f` on an ended task: `task.retry`.
    FollowUp,
    /// `/task new` and "make that a task": `task.start`, with the title the
    /// brief's first line gives (theseus-ypnxt.4).
    TaskStart {
        title: String,
    },
    /// `/pause`, `/resume`: `task.pause` or `task.resume` for the task `short`.
    Hold {
        on: bool,
        short: String,
    },
    /// `task.list` for the task picker's ended tasks, read once as it opens.
    PickerTasks,
    /// `panel.show`, for the pane of one panel (`panel_pane.rs`).
    Panel,
    /// A task dismissed or cleared from the chat: the words to say when it is done.
    TaskTidy(String),
}

#[derive(Debug, Clone)]
pub struct Call {
    pub method: &'static str,
    pub params: Value,
    pub purpose: Purpose,
}

#[derive(Debug)]
pub enum Effect {
    /// Retry a failed history reconciliation with the connection backoff.
    RecoverLater(String),
    Call(Call),
    /// Write this directory's history file.
    SaveHistory(Vec<String>),
    /// List the files under `dir`, if it is inside one of `roots`, off the
    /// loop's thread; the answer is `Chat::at_walked` (`atfile.rs`).
    ListFiles {
        dir: String,
        roots: Vec<String>,
    },
    /// A ping for an Interrupt: the terminal's bell.
    Bell,
    /// Read these images, `(name, absolute path)`, off the loop's thread; the
    /// answer is `atfile::read_images`' result, given to `Chat::images_read`.
    ReadImages(Vec<(String, String)>),
    /// A look this chat wrote: the seen file keeps it, for the terminal's next
    /// start to know the store by, and hands over the time an older build kept
    /// there, now that the store has taken a look (issue 46).
    StoreLook(PathBuf, theseus_protocol::Looked),
    Quit,
}

pub(super) fn call(method: &'static str, params: Value, purpose: Purpose) -> Effect {
    Effect::Call(Call {
        method,
        params,
        purpose,
    })
}

/// How long the banner waits for the store's answer about the last
/// conversation before it shows without it.
const BANNER_WAIT_MS: u64 = 250;
/// A notice (a line in the dock) stays this long.
const NOTICE_MS: u64 = 4_000;

pub struct Chat {
    pub cfg: Cfg,
    pub width: u16,
    pub height: u16,
    pub now_ms: u64,
    pub editor: Editor,
    /// Finished lines for the scrollback, in order.
    pub out: Vec<String>,
    pub session: Option<String>,
    pub(super) profile: Option<String>,
    /// The model in the status line and the turn lines.
    pub model: Option<String>,
    pub cost: f64,
    /// What the conversation spent in the last 24 hours and in its limit's
    /// window (issue 75): the status line says it in place of `cost`.
    pub recent: Option<theseus_protocol::RecentSpend>,
    /// The last request's tokens and the window it compiled against.
    pub fill: Option<(u64, u64)>,
    /// What each turn this chat saw end cost.
    pub(super) turn_costs: Vec<Option<f64>>,
    /// `/why`'s reads, while they are out.
    pub(super) why: Option<super::why::WhyRead>,
    /// The last turn's link in the cockpit (theseus-x9swu), which `/inspect` says again.
    pub last_inspect: Option<String>,
    /// The conversation's mode and approved plan (theseus-lyxy).
    pub mode: SessionMode,
    pub plan: Vec<PlanItem>,
    pub live: Live,
    pub question: Option<ConfirmRequest>,
    /// Where the person is in answering it (`ask.rs`).
    pub(super) ask: super::ask::AskState,
    /// The session's execution, which Esc stops.
    pub(super) execution: Option<String>,
    /// Messages typed while a turn ran, held for its end (`queue.rs`).
    pub queued: Vec<super::editor::Taken>,
    /// A queued message was sent and its turn has not begun.
    pub(super) released: bool,
    pub(super) uncertain_submits: HashMap<String, (String, u64)>,
    pub offline: bool,
    pub(super) recovery_epoch: u64,
    pub(super) recovering: HashSet<String>,
    /// Highest transcript node shown in each visited session.
    pub(super) shown_nodes: HashMap<String, u64>,
    /// Last turn actually rendered here, not merely observed while away.
    pub(super) shown_turns: HashMap<String, String>,
    /// Tasks this session started that are open, from the task changes seen
    /// since the chat began (cli-tasks brings the board's own count).
    pub tasks: u32,
    pub(super) task_open: std::collections::HashMap<String, bool>,
    /// The work board of this conversation: its tasks, the footer, the
    /// questions the keys answer.
    pub(super) board: super::tasks::Board,
    /// The `THESEUS_SESSION` of the job this chat runs inside, if it does:
    /// the operator's answers are refused there.
    pub job_session: Option<String>,
    pub(super) mine: HashSet<String>,
    pub(super) ended: HashSet<String>,
    /// The answers another profile gave the calls of a turn, by its id, until the turn ends: a turn
    /// that was stopped or failed says so under each (issue 28).
    pub(super) answers: std::collections::HashMap<String, Vec<theseus_protocol::SubagentAnswer>>,
    pub(super) answered_text: HashSet<String>,
    pub(super) proposed: std::collections::HashMap<String, (String, Value)>,
    pub(super) unsent: Vec<(String, Vec<theseus_protocol::Attachment>)>,
    /// The owner's last message in this conversation (never a task's), for
    /// `make that a task`.
    pub(super) last_said: Option<String>,
    pub(super) typist: Typist,
    pub(super) banner: Banner,
    /// `-r`: the list of conversations, in the dock in place of the input.
    pub(super) picker: Option<super::picker::Picker>,
    /// The position the replay began at, while turns remain above it.
    pub(super) earlier: Option<u64>,
    /// A line in the dock for a few seconds, and when it goes.
    pub notice: Option<(String, u64)>,
    quit_armed: bool,
    /// Esc was pressed once on an idle, empty line (a second opens the picker).
    pub(super) esc_armed: bool,
    /// The rewind picker, while it is open.
    pub(super) rewind_picker: Option<super::rewind::Picker>,
    /// The conversation a rewind left, named once under the fork's history.
    pub(super) rewound: Option<String>,
    pub menu: usize,
    /// The `@` file picker (`atfile.rs`).
    pub(super) at: super::atfile::AtFiles,
    /// Esc closed the slash menu; the next edit opens it again.
    pub(super) menu_closed: bool,
    pub(super) started_ms: u64,
    /// The digest line, held until the banner has printed.
    pub(super) welcome: Option<String>,
    /// When the connection was lost, while it is.
    offline_at: Option<u64>,
    /// The last key or paste, for how long the operator has been away.
    pub(super) last_input_ms: u64,
    /// When the owner last looked at this store's board, as this chat last
    /// heard it (issue 46), for how long they have been away.
    pub(super) looked_ms: u64,
    /// The position of the last `work.look` this chat sent, and when.
    pub(super) look_sent: (u64, u64),
    /// A task inspected or joined (theseus-rrkb7): the session is the task's,
    /// and the conversation's own state waits in the view's stash.
    pub(super) view: Option<super::task_view::TaskView>,
    /// The task picker (ctrl-t).
    pub(super) task_picker: Option<super::task_picker::Picker>,
    /// The pane of one panel: this whole screen is it, and it only reads.
    pub(super) pane: Option<super::panel_pane::Pane>,
    /// What the replay of the conversation we came back to adds.
    pub(super) back: Option<super::task_view::Back>,
    /// What turns wrote before they called their tools (`planning.rs`).
    pub(super) planning: super::planning::Planning,
}

/// The banner waits for the daemon's words: the model, and the newest
/// sessions.
#[derive(Default)]
pub(super) struct Banner {
    pub(super) printed: bool,
    pub(super) model: Option<String>,
    pub(super) last: Option<Option<theseus_protocol::SessionInfo>>,
}

impl Chat {
    pub fn new(cfg: Cfg, now_ms: u64) -> Self {
        let editor = Editor::with_history(cfg.history.clone());
        let pane = cfg.panel.clone().map(super::panel_pane::Pane::new);
        let banner = Banner {
            printed: pane.is_some(),
            ..Banner::default()
        };
        Self {
            cfg,
            width: 80,
            height: 24,
            now_ms,
            editor,
            out: Vec::new(),
            session: None,
            profile: None,
            model: None,
            cost: 0.0,
            recent: None,
            fill: None,
            turn_costs: Vec::new(),
            why: None,
            last_inspect: None,
            mode: SessionMode::default(),
            plan: Vec::new(),
            live: Live::default(),
            question: None,
            ask: Default::default(),
            execution: None,
            queued: Vec::new(),
            released: false,
            uncertain_submits: HashMap::new(),
            offline: false,
            recovery_epoch: 0,
            recovering: HashSet::new(),
            shown_nodes: HashMap::new(),
            shown_turns: HashMap::new(),
            tasks: 0,
            task_open: Default::default(),
            board: Default::default(),
            job_session: None,
            mine: HashSet::new(),
            ended: HashSet::new(),
            answers: Default::default(),
            answered_text: HashSet::new(),
            proposed: Default::default(),
            unsent: Vec::new(),
            last_said: None,
            typist: Typist::default(),
            banner,
            picker: None,
            earlier: None,
            notice: None,
            quit_armed: false,
            esc_armed: false,
            rewind_picker: None,
            rewound: None,
            menu: 0,
            at: super::atfile::AtFiles::default(),
            menu_closed: false,
            started_ms: now_ms,
            welcome: None,
            offline_at: None,
            last_input_ms: now_ms,
            looked_ms: 0,
            look_sent: (0, now_ms),
            view: None,
            task_picker: None,
            pane,
            back: None,
            planning: super::planning::Planning::default(),
        }
    }

    // ---------------------------------------------------------- writing

    /// A finished line, styled, to the scrollback.
    pub fn say(&mut self, line: &Line) {
        let w = usize::from(self.width);
        self.out.push(render(line, w, self.cfg.color));
    }

    pub fn say_plain(&mut self, sty: Sty, text: &str) {
        self.say(&one(sty, text));
    }

    /// Words of our own, wrapped to the width.
    pub fn say_words(&mut self, sty: Sty, text: &str) {
        for row in wrap_words(text, usize::from(self.width), 2) {
            self.say_plain(sty, &row);
        }
    }

    /// A blank line.
    pub fn gap(&mut self) {
        self.out.push(String::new());
    }

    /// A line in the dock, for a few seconds.
    pub fn flash(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), self.now_ms + NOTICE_MS));
    }

    /// The reply, through the seam, whole.
    pub(super) fn say_reply(&mut self, text: &str) {
        let rows = reply_lines(text, usize::from(self.width), self.cfg.color);
        self.out.extend(rows);
    }

    // ---------------------------------------------------------- the start

    /// Whether this screen is one panel's pane: no banner, no conversation, no input (`panel_pane.rs`).
    pub fn is_pane(&self) -> bool {
        self.pane.is_some()
    }

    /// A connection is up: what to ask. Again after a reconnect, when the
    /// session is known, it only watches it again.
    pub fn connected(&mut self, now_ms: u64) -> Vec<Effect> {
        if self.is_pane() {
            return self.pane_connected(now_ms);
        }
        self.now_ms = now_ms;
        // This daemon may serve another store, or a restored one: no look sent
        // before counts, and none goes before its digest has answered.
        self.look_sent = (0, now_ms);
        let was_offline = std::mem::take(&mut self.offline);
        if let Some(sid) = self.session.clone() {
            if was_offline {
                self.flash("reconnected");
            }
            let away = self
                .offline_at
                .take()
                .map_or(0, |at| now_ms.saturating_sub(at));
            let main = self.main_session().unwrap_or_else(|| sid.clone());
            let mut out = vec![
                call(
                    method::SESSION_WATCH,
                    json!({ "session_id": sid, "open": true }),
                    Purpose::Watch,
                ),
                Self::watch_work(&main),
            ];
            if main != sid {
                out.push(Self::watch_session(&main));
            }
            out.extend(self.recover_session(&sid));
            if main != sid {
                out.extend(self.recover_session(&main));
            }
            out.extend(self.reconnect_call(away));
            return out;
        }
        self.started_ms = now_ms;
        let mut out = vec![call(method::HEALTH, Value::Null, Purpose::Health)];
        out.extend(self.welcome_call());
        match self.cfg.resume.clone() {
            None if self.cfg.task.is_some() => {
                let (given, join) = self.cfg.task.clone().unwrap_or_default();
                out.push(call(
                    method::SESSION_LIST,
                    Value::Null,
                    Purpose::ListTask { given, join },
                ));
            }
            None if self.cfg.start != Start::New => out.extend(self.start_listing()),
            None => {
                out.push(call(
                    method::SESSION_OPEN,
                    json!({ "dir": self.cfg.dir }),
                    Purpose::Open,
                ));
                out.push(call(
                    method::SESSION_LIST,
                    json!({ "n": 100 }),
                    Purpose::ListLast,
                ));
            }
            Some(given) => out.push(call(
                method::SESSION_LIST,
                Value::Null,
                Purpose::ListResume(given),
            )),
        }
        out
    }

    pub fn disconnected(&mut self) {
        self.recovery_epoch = self.recovery_epoch.wrapping_add(1);
        self.at_lost();
        if let Some(sid) = self.session.clone() {
            self.recovering.insert(sid);
        }
        if let Some(sid) = self.main_session() {
            self.recovering.insert(sid);
        }
        // The four /why answers die with the connection's pending calls.
        self.why = None;
        if !self.offline {
            self.offline = true;
            self.offline_at = Some(self.now_ms);
            self.say_plain(Sty::Yellow, "connection to theseusd lost; reconnecting…");
        }
    }

    /// The soonest time the chat wants the clock for: the dock's timer while
    /// something runs, the banner's wait, a notice's end.
    pub fn deadline(&self) -> Option<u64> {
        let mut at = Vec::new();
        if self.live.active() {
            // The dock's clock: the spinner and the timer move together.
            at.push((self.now_ms / 100 + 1) * 100);
        }
        if !self.banner.printed {
            at.push(self.started_ms + BANNER_WAIT_MS);
        }
        if let Some((_, until)) = &self.notice {
            at.push(*until);
        }
        // The footer's clocks turn over on the minute, a question's
        // countdown each second: nothing else wakes the chat for the board.
        at.extend(self.board.repaint_at);
        at.extend(self.view_repaint_at());
        at.extend(self.pane_deadline());
        at.into_iter().min()
    }

    /// The clock moved: print the banner it was waiting for, drop a notice
    /// that ran out. True when the dock changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.now_ms = now_ms;
        if !self.banner.printed && now_ms >= self.started_ms + BANNER_WAIT_MS {
            self.print_banner();
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, until)| now_ms >= *until)
        {
            self.notice = None;
        }
        let board = self.board_tick();
        self.live.active() || self.notice.is_some() || board || self.view.is_some()
    }

    pub(super) fn print_banner(&mut self) {
        if self.banner.printed {
            return;
        }
        self.banner.printed = true;
        let model = self
            .banner
            .model
            .clone()
            .or_else(|| self.model.clone())
            .unwrap_or_else(|| "model unknown".to_string());
        if self.model.is_none() {
            self.model = self.banner.model.clone();
        }
        let last = self
            .banner
            .last
            .clone()
            .flatten()
            .filter(|s| self.session.as_deref() != Some(s.session_id.as_str()));
        let facts = banner::Facts {
            model: &model,
            shown_dir: &self.cfg.shown_dir,
            branch: self.cfg.branch.as_deref(),
            last: last.as_ref().map(|s| (s, self.now_ms)),
        };
        for l in banner::lines(&facts) {
            self.say(&l);
        }
        self.print_welcome();
    }

    pub(super) fn banner_ready(&mut self) {
        let model_known = self.banner.model.is_some();
        let list_known = self.banner.last.is_some() || self.cfg.resume.is_some();
        if model_known && list_known {
            self.print_banner();
        }
    }

    // ---------------------------------------------------------- keys

    pub fn resized(&mut self, w: u16, h: u16) {
        self.width = w.max(20);
        self.height = h.max(4);
    }

    /// A paste is one event, never keys: a pasted `q` or `y` is text.
    pub fn paste(&mut self, text: &str) -> Vec<Effect> {
        if self.is_pane() {
            return Vec::new();
        }
        if self.picker.is_some() {
            return self.picker_paste(text);
        }
        self.quit_armed = false;
        self.last_input_ms = self.now_ms;
        self.editor.paste(text);
        self.menu = 0;
        self.menu_closed = false;
        let mut effects = self.at_sync();
        effects.extend(self.typing());
        effects
    }

    pub fn key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let Some(action) = keys::map(k) else {
            return Vec::new();
        };
        self.last_input_ms = self.now_ms;
        if self.is_pane() {
            return self.pane_key(action);
        }
        if self.picker.is_some() {
            return self.picker_key(action);
        }
        if !matches!(action, Action::Interrupt) {
            self.quit_armed = false;
        }
        if !matches!(action, Action::Escape) {
            self.esc_armed = false;
        }
        if self.task_picker.is_some() {
            return self.task_picker_key(action);
        }
        if self.rewind_picker.is_some() {
            return self.rewind_key(action);
        }
        // A question waits and the line is empty: one key answers it; a task
        // only looked at takes its own keys.
        if self.editor.is_empty() {
            if let Action::Insert(c) = action {
                if let Some(effects) = self.question_key(c).or_else(|| self.view_key(c)) {
                    return effects;
                }
            }
        }
        let mut effects = self.act(action);
        effects.extend(self.at_sync());
        effects
    }

    fn act(&mut self, action: Action) -> Vec<Effect> {
        if self.at_key(&action) {
            return Vec::new();
        }
        let w = self.input_width();
        match action {
            Action::Insert('?') if self.editor.is_empty() => {
                self.help();
                return Vec::new();
            }
            Action::Insert(c) => {
                self.editor.insert(c);
                self.edited();
                return self.typing();
            }
            Action::Submit => {
                if self.editor.continue_line() {
                    return Vec::new();
                }
                if let Some(name) = self.completing().filter(|n| self.menu_open_choice(n)) {
                    // Enter on a half-typed command runs the one chosen.
                    self.editor.clear();
                    self.editor.insert_str(&format!("/{name}"));
                }
                return self.submit();
            }
            Action::Newline => self.editor.newline(),
            Action::Backspace => {
                self.editor.backspace();
                self.edited();
            }
            Action::Delete => {
                self.editor.delete();
                self.edited();
            }
            Action::Left => self.editor.left(),
            Action::Right => self.editor.right(),
            Action::Home => self.editor.home(),
            Action::End => self.editor.end(),
            Action::WordLeft => self.editor.word_left(),
            Action::WordRight => self.editor.word_right(),
            Action::KillToStart => self.editor.kill_to_start(),
            Action::KillToEnd => self.editor.kill_to_end(),
            Action::KillWord => self.editor.kill_word(),
            Action::Up => {
                if self.editor.is_empty() && self.unqueue() {
                    return Vec::new();
                }
                if !self.suggestions().is_empty() {
                    self.menu = self.menu.saturating_sub(1);
                } else if !self.editor.up(w) {
                    self.editor.history_prev();
                }
            }
            Action::Down => {
                let n = self.suggestions().len();
                if n > 0 {
                    self.menu = (self.menu + 1).min(n - 1);
                } else if !self.editor.down(w) {
                    self.editor.history_next();
                }
            }
            Action::CycleMode => return self.cycle_mode(),
            Action::Tab => {
                if self.focus_question() {
                    return Vec::new();
                }
                if let Some(name) = self.completing() {
                    self.editor.clear();
                    self.editor.insert_str(&format!("/{name} "));
                }
            }
            Action::DoubleEscape => {
                let mut effects = self.act(Action::Escape);
                effects.extend(self.act(Action::Escape));
                return effects;
            }
            Action::Escape => return self.escape(),
            Action::SendNow => return self.send_now(),
            Action::ShowPaste => self.show_paste(),
            Action::Tasks => return self.open_task_picker(),
            Action::Interrupt => return self.interrupt(),
            Action::EndOfInput => {
                if self.editor.is_empty() {
                    return self.leave();
                }
                self.editor.delete();
            }
        }
        Vec::new()
    }

    /// The folded paste under the cursor, shown whole.
    fn show_paste(&mut self) {
        if let Some(text) = self.editor.paste_at_cursor().map(str::to_string) {
            self.say_plain(Sty::Dim, "pasted text:");
            for l in text.lines() {
                let row = format!("  {l}");
                self.say_plain(Sty::Dim, &row);
            }
        } else {
            self.flash("nothing pasted here");
        }
    }

    /// The line was edited: the command list opens again, at its first row.
    fn edited(&mut self) {
        self.menu = 0;
        self.menu_closed = false;
    }

    /// Ctrl-C: clear the line; on an empty one, the second leaves.
    fn interrupt(&mut self) -> Vec<Effect> {
        if !self.editor.is_empty() {
            self.editor.clear();
            self.quit_armed = false;
            return Vec::new();
        }
        if self.quit_armed {
            return self.leave();
        }
        self.quit_armed = true;
        self.flash("ctrl+c again to leave · the conversation goes on");
        Vec::new()
    }

    /// Leave, saying the conversation goes on.
    pub fn leave(&mut self) -> Vec<Effect> {
        if self.is_pane() {
            return self.pane_leave();
        }
        if !self.queued.is_empty() {
            self.say_plain(
                Sty::Dim,
                &if self.queued.len() == 1 {
                    "1 queued message was not sent".into()
                } else {
                    format!("{} queued messages were not sent", self.queued.len())
                },
            );
        }
        if let Some(sid) = self.main_session() {
            let end: String = sid
                .chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let busy = self.live.active();
            let text = if busy {
                format!(
                    "left · the conversation and its work go on · theseus -c · theseus chat {end}"
                )
            } else {
                format!("left · the conversation goes on · theseus -c · theseus chat {end}")
            };
            self.say_plain(Sty::Dim, &text);
        }
        vec![Effect::Quit]
    }

    // ---------------------------------------------------------- commands

    /// The commands whose names begin as the line does, when the line is a
    /// single word after a slash.
    pub fn suggestions(&self) -> Vec<&'static commands::Command> {
        if self.menu_closed {
            return Vec::new();
        }
        let text = self.editor.text();
        match text.strip_prefix('/') {
            Some(rest) if !rest.contains(char::is_whitespace) => commands::matching(rest),
            _ => Vec::new(),
        }
    }

    fn completing(&self) -> Option<&'static str> {
        let s = self.suggestions();
        s.get(self.menu.min(s.len().saturating_sub(1)))
            .map(|c| c.name)
    }

    /// Enter chooses a suggestion only while the line is not already a
    /// whole command's name.
    fn menu_open_choice(&self, name: &str) -> bool {
        self.editor.text().trim_start_matches('/') != name
    }

    fn help(&mut self) {
        self.gap();
        for l in commands::help_lines() {
            self.say_plain(Sty::Dim, &l);
        }
        self.gap();
    }

    // ---------------------------------------------------------- sending

    /// Enter: a command runs, a message goes as one `turn.submit`.
    pub fn submit(&mut self) -> Vec<Effect> {
        self.submit_with_policy(false)
    }

    pub(super) fn submit_with_policy(&mut self, now: bool) -> Vec<Effect> {
        if self.ask.note {
            return self.send_note();
        }
        // A message that names @files must name listed ones, or it is not sent;
        // a command line skips the `@` rule, its re-read too -- `!` is a command
        // line too (its whole rest is a shell command, never an @ file name).
        let mut resolved = if matches!(
            self.editor.text().trim_start().chars().next(),
            Some('/') | Some('!')
        ) {
            Resolved::default()
        } else {
            if let Some(effects) = self.at_reread() {
                return effects;
            }
            match self.at_resolve() {
                Ok(r) => r,
                Err(why) => {
                    self.flash(why);
                    return Vec::new();
                }
            }
        };
        resolved.send_now = now;
        if !resolved.images.is_empty() {
            if self.view.is_some() {
                self.flash("an image is not carried to a task · /back to the conversation");
                return Vec::new();
            }
            if self.image_reading() {
                self.flash("still reading the image · one moment");
                return Vec::new();
            }
            return self.image_read_started(resolved);
        }
        self.send_resolved(resolved)
    }

    /// The send half of Enter, for a line whose `@` names are resolved (and
    /// whose images, if any, are read).
    pub(super) fn send_resolved(&mut self, resolved: Resolved) -> Vec<Effect> {
        let mut taken = self.editor.take();
        taken.text.push_str(&resolved.footer);
        taken.attachments = resolved.attachments;
        taken.note = resolved.note;
        let (text, trimmed) = (taken.text.clone(), taken.text.trim());
        if trimmed.is_empty() {
            return Vec::new();
        }
        self.menu = 0;
        self.menu_closed = false;
        self.view_line(trimmed);
        if let Some(rest) = trimmed.strip_prefix('/') {
            let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if let Some(effects) = commands::run(self, name, args.trim()) {
                return effects;
            }
            // Not ours: a path or a sentence that starts with a slash goes
            // to the model; a word alone is a mistyped command.
            if !rest.contains('/') && !rest.contains(char::is_whitespace) && rest.len() <= 24 {
                self.flash(format!("no command /{name} · / lists them"));
                return Vec::new();
            }
        }
        // `!`'s whole rest is the shell command, never a name to look up: unlike `/`, there is
        // no "not ours" fallback to the model -- a bang line is always the shell command.
        if let Some(rest) = trimmed.strip_prefix('!') {
            if let Some(effects) = commands::run(self, "shell", rest.trim_start()) {
                return effects;
            }
        }
        if Self::is_make_that(trimmed) {
            return self.new_task("");
        }
        if let Some(effects) = self.view_submit(&taken) {
            return effects;
        }
        self.last_said = Some(text.clone());
        let mut effects = vec![Effect::SaveHistory(self.editor.history().to_vec())];
        if resolved.send_now {
            effects.extend(self.dispatch_now(taken));
            return effects;
        }
        if self.must_queue() {
            self.enqueue(taken);
            return effects;
        }
        self.echo_taken(&taken);
        match self.session.clone() {
            Some(sid) => effects.push(self.submit_call(&sid, text, &taken.attachments)),
            None => self.unsent.push((text, taken.attachments)),
        }
        effects
    }

    /// The message in the transcript, and under it what went by reference.
    pub(super) fn echo_taken(&mut self, taken: &super::editor::Taken) {
        self.echo(&taken.shown);
        if !taken.note.is_empty() {
            self.say_plain(Sty::Dim, &taken.note);
        }
    }

    /// The message in the transcript: `›` and its lines.
    pub(super) fn echo(&mut self, text: &str) {
        self.gap();
        let mut first = true;
        for raw in text.trim_end().lines() {
            let rows = wrap_words(raw, usize::from(self.width).saturating_sub(2), 0);
            for row in rows {
                let lead = if first { "› " } else { "  " };
                first = false;
                let line = vec![
                    span(
                        if lead == "› " {
                            Sty::Cyan
                        } else {
                            Sty::Plain
                        },
                        lead,
                    ),
                    span(Sty::Bold, row),
                ];
                self.say(&line);
            }
        }
    }

    /// The one place a `turn.submit` of the conversation is built; `attachments`
    /// (images named by `@path`) ride as the protocol's `attachments`.
    pub(super) fn submit_call(
        &mut self,
        sid: &str,
        text: String,
        attachments: &[theseus_protocol::Attachment],
    ) -> Effect {
        self.uncertain_submits.insert(
            sid.into(),
            (
                text.clone(),
                self.shown_nodes.get(sid).copied().unwrap_or(0),
            ),
        );
        let mut params = json!({ "session_id": sid, "input": text, "author": AUTHOR });
        if !attachments.is_empty() {
            params["attachments"] = json!(attachments);
        }
        if let Some(p) = &self.profile {
            params["profile"] = json!(p);
            params["carried"] = json!(true);
        }
        call(method::TURN_SUBMIT, params, Purpose::Submit(sid.into()))
    }

    /// Shift+Tab: the next mode, asked of the daemon, which says whether it
    /// counts; its notification then sets the status line.
    fn cycle_mode(&mut self) -> Vec<Effect> {
        if self.view.is_some() {
            self.flash("the mode is the conversation's · esc goes back to main");
            return Vec::new();
        }
        let Some(sid) = self.session.clone() else {
            self.flash("open a conversation first");
            return Vec::new();
        };
        vec![call(
            method::SESSION_MODE,
            json!({ "session_id": sid, "mode": self.mode.next() }),
            Purpose::Mode,
        )]
    }

    /// The first key of an idle spell: one cheap `session.typing`.
    fn typing(&mut self) -> Vec<Effect> {
        let Some(sid) = self.session.clone() else {
            return Vec::new();
        };
        if !self.typist.keystroke(&sid, self.now_ms) {
            return Vec::new();
        }
        vec![call(
            method::SESSION_TYPING,
            json!({ "session_id": sid, "author": AUTHOR }),
            Purpose::Typing,
        )]
    }
}
