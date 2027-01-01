//! The binding hears the work engine (theseus-2j2ka): one task model for all
//! its places, seeded by `work.watch` from the binding's own connection
//! (`interactive: false`, so the daemon does not count it as a screen a person
//! looks at), kept by `work.changed` under the position rule, and read again
//! after `events.lost`. A child of `runtime`.
//!
//! - **The watch names its roots.** The Discord surface reads no private text,
//!   so `work.watch` takes the conversations it asks for: each place's session.
//!   They change (a place opens a session, `/new`, a rebind), so a change of
//!   routes only says so (`Tasks::rewatch`), and one loop asks again, once for
//!   a burst of them.
//! - **A task goes to its place by its root.** A view's `root` is the
//!   execution at the top of its tree, and that conversation's session is a
//!   place's: `place_of_root`. The place gets a `PlaceMsg::Tasks` and draws
//!   its own board from `Tasks::project`; the counts for the bot's status line
//!   (`Counts`) are the whole model's, one number each.
//! - **Home's tasks are the owner's DM's.** A task the CLI starts before the DM
//!   has a session lives under the "Reminders" Home conversation
//!   (`wake_home.rs`), a root no place runs on. The owner's DM place adopts it
//!   (`Tasks::set_home`): the watch names that conversation too, and its tasks
//!   are the DM's for the board, the forum and the commands, since every task
//!   has its post and its row (the owner: "threads === tasks").
//! - **Nothing is stored.** The model is a projection of the engine's; what
//!   "since you looked" means is one number a place, the time of its last
//!   Clear, in memory (a restart shows today's done tasks again, once). Only
//!   `/tasks show:done` and `show:all` read further back: `finished` asks
//!   `task.list` for the tasks that reported to the place (theseus-ypnxt.5).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use theseus_protocol::work::panel;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::work::{WorkKind, WorkView};
use theseus_protocol::{WorkChanged, WorkWatchParams, WorkWatchResult};
use tokio::sync::{watch, Notify};

use super::{PlaceMsg, Shared};
use crate::render::snapshot::{Drawers, Show};

/// How long an ended task stays on a board as done and not yet seen.
pub(crate) const DONE_SHOWN_MS: u64 = 24 * 3_600_000;

/// The finished tasks not reviewed that a watch's snapshot brings.
const ENDED_READ: u32 = 30;

/// The whole model's numbers, for the status line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub needs_you: u32,
    pub running: u32,
    /// The next reminder due today, as minutes into the local day
    /// (theseus-j90w2): a time, never a word of it.
    pub reminder: Option<u16>,
}

/// What one place shows, newest information first within each part.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Projection {
    /// Waiting on the owner, the longest waiting first.
    pub needs: Vec<WorkView>,
    /// Working: queued, running, or waiting on calls; the oldest first.
    pub working: Vec<WorkView>,
    /// Ended since the place's last Clear, the newest first.
    pub done: Vec<WorkView>,
    /// The tasks of the panels it shows (`work::panel::groups`), with what waits or works under them (issue 156).
    pub panels: Vec<WorkView>,
    /// What works here and no person takes part in (issue 165): on no board, and in `/tasks show: agents`.
    pub agents: Vec<WorkView>,
}

impl Projection {
    /// The parts as `/tasks show:` lists them: in the drawer Agents, what works there stands where the rest's does.
    pub fn shown(mut self, show: Show, kept: Drawers) -> Self {
        if matches!(show, Show::Drawers(d) if d.has(Shelf::Agents)) {
            self.working = std::mem::take(&mut self.agents);
        } else if show == Show::Open && kept.has(Shelf::Agents) {
            // The drawer he keeps open stands beside what is now, never in its place.
            self.working.append(&mut self.agents);
        }
        self
    }

    /// Every task it shows.
    pub fn views(&self) -> impl Iterator<Item = &WorkView> {
        (self.needs.iter())
            .chain(&self.working)
            .chain(&self.done)
            .chain(&self.panels)
    }

    pub fn is_empty(&self) -> bool {
        self.needs.is_empty()
            && self.working.is_empty()
            && self.done.is_empty()
            && self.panels.is_empty()
    }
}

#[derive(Default)]
struct Model {
    views: HashMap<String, WorkView>,
    /// When each place last pressed Clear done, by its session id: what reads the items that are no task's.
    cleared: HashMap<String, u64>,
    /// The Home conversation's session and the session of the place that
    /// adopts its tasks, when both exist (`Tasks::set_home`).
    home: Option<(String, String)>,
    /// The ticket of the newest snapshot applied (`Tasks::snapshot`).
    applied: u64,
    /// A test holds the model as not loaded (`Tasks::loaded_for_tests`), whatever answer of a watch
    /// asked before then is applied meanwhile: a place's first session is watched again 100 ms on.
    #[cfg(test)]
    unloaded: bool,
}

pub(crate) struct Tasks {
    model: Mutex<Model>,
    /// The tickets `ask` hands out, one a `work.watch` call, in the order the calls begin.
    tickets: AtomicU64,
    again: Notify,
    counts: watch::Sender<Counts>,
    /// The board moved: what waits for the owner is counted again (`presence`).
    moved: watch::Sender<u64>,
    /// Discord refused a V2 message from this bot: the text board takes over.
    v2_refused: AtomicBool,
    /// The status line's task runs.
    pub(super) presence_started: AtomicBool,
    /// A fresh gateway session wants the status sent again.
    resend: Notify,
    /// Each place's task pings are quiet until then (unix ms), by its target.
    quiet: Mutex<HashMap<String, u64>>,
    /// The future (theseus-j90w2): the board's Coming up, Routines and Projects.
    pub(super) future: super::horizon::Future,
    /// Finished work that nobody landed, by title (`presence`).
    pub(super) not_landed: Mutex<Vec<String>>,
    /// The briefs of the replies that offered to make a task (theseus-bh3t.5).
    pub(crate) offers: super::start_task::Offers,
}

impl Default for Tasks {
    fn default() -> Self {
        Self {
            model: Mutex::default(),
            tickets: AtomicU64::new(0),
            again: Notify::new(),
            counts: watch::channel(Counts::default()).0,
            moved: watch::channel(0).0,
            v2_refused: AtomicBool::new(false),
            presence_started: AtomicBool::new(false),
            resend: Notify::new(),
            not_landed: Mutex::default(),
            quiet: Mutex::default(),
            future: Default::default(),
            offers: Default::default(),
        }
    }
}

/// Whether a view is one the board and the status line count: a task. The
/// chat's own question is a card in that chat already, and a place with no
/// task has no board for it (task status only).
fn counted(v: &WorkView) -> bool {
    v.kind == WorkKind::Task
}

/// What runs. How many wait for the owner is the daemon's one list, and is not counted here (`Tasks::set_needs`).
fn counts_of(m: &Model) -> Counts {
    let mut c = Counts::default();
    for v in m.views.values().filter(|v| counted(v)) {
        // The daemon's one rule: a waiting task is in flight, one set to start later is not.
        if v.in_flight() && !crate::render::task_view::waits_to_start(v) {
            c.running += 1;
        }
    }
    c
}

impl Tasks {
    /// The next ask's ticket: later than every ticket taken before.
    fn ticket(&self) -> u64 {
        self.tickets.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// A test says the model is, or is not, loaded. Not loaded holds until the test says loaded:
    /// a watch's answer on its way does not load it under the test.
    #[cfg(test)]
    pub fn loaded_for_tests(&self, loaded: bool) {
        let mut m = self.model.lock().unwrap();
        (m.applied, m.unloaded) = (u64::from(loaded), !loaded);
    }

    /// Whether a `work.watch` answer has been applied: before it the model
    /// knows of nothing, and an item missing from it is not an item gone.
    pub fn loaded(&self) -> bool {
        let m = self.model.lock().unwrap();
        #[cfg(test)]
        if m.unloaded {
            return false;
        }
        m.applied > 0
    }

    /// Ask for the watch again, once for a burst of reasons.
    pub fn rewatch(&self) {
        self.again.notify_one();
        self.future.dirty();
    }

    /// The next `rewatch`, or one nobody has answered yet.
    #[cfg(test)]
    pub(super) async fn asked_again(&self) {
        self.again.notified().await;
    }

    /// The next reminder due today changed (theseus-j90w2): the status line
    /// says its time.
    pub fn set_reminder(&self, r: Option<u16>) {
        self.counts.send_if_modified(|c| {
            if c.reminder == r {
                return false;
            }
            c.reminder = r;
            true
        });
    }

    /// How many things wait for the owner, by the daemon's one list (`task.list`'s `needs`): the number that his pages show.
    pub fn set_needs(&self, n: u32) {
        self.counts
            .send_if_modified(|c| std::mem::replace(&mut c.needs_you, n) != n);
    }

    /// Hears each move of the board.
    pub fn moves(&self) -> watch::Receiver<u64> {
        self.moved.subscribe()
    }

    /// The owner's Home conversation (its session) and the place session that
    /// adopts its tasks, or none. True when it changed.
    pub fn set_home(&self, home: Option<(String, String)>) -> bool {
        let mut m = self.model.lock().unwrap();
        std::mem::replace(&mut m.home, home.clone()) != home
    }

    /// The numbers now, and a receiver that wakes when they change.
    pub fn counts(&self) -> watch::Receiver<Counts> {
        self.counts.subscribe()
    }

    /// The watch's snapshot: the roots it carries are replaced whole (a view
    /// of theirs that is not in it left the board, unless it is over: the
    /// snapshot carries no ended child, so its absence says nothing of one),
    /// a root it no longer carries loses its views that still looked active,
    /// and the position rule holds for the rest: a view newer than the
    /// snapshot came by an event while the answer was on its way, and stays.
    /// An ended view older than `DONE_SHOWN_MS` is dropped too: no board shows it, and a lost `gone`
    /// frame would otherwise keep it for good (theseus-0mq02). A snapshot is applied only when its
    /// `ticket` (from `ticket`, taken before its ask) is newer than the last applied: the RPC gives no
    /// reply order, and an older answer would undo a newer one (theseus-x4s7g); an older one touches
    /// nothing. The sessions of the roots touched.
    pub fn snapshot(&self, ticket: u64, r: WorkWatchResult) -> HashSet<String> {
        let mut m = self.model.lock().unwrap();
        if ticket <= m.applied {
            return HashSet::new();
        }
        m.applied = ticket;
        let stale_before = theseus_protocol::now_unix_ms().saturating_sub(DONE_SHOWN_MS);
        let roots: HashSet<&str> = r.views.iter().map(|v| v.root.as_str()).collect();
        let mut touched: HashSet<String> = HashSet::new();
        m.views.retain(|_, v| {
            let gone = v.position <= r.position
                && !v.state.ended()
                && (!roots.contains(v.root.as_str()) || !r.views.iter().any(|n| n.id == v.id))
                || v.state.ended() && v.ended_at_ms.unwrap_or(v.state_since_ms) < stale_before;
            if gone {
                touched.insert(v.root.clone());
            }
            !gone
        });
        // The snapshot carries no ended child (its absence says nothing of one),
        // so re-applying it cannot undo an ended view an event already brought.
        for v in r.views {
            apply(&mut m, v, &mut touched);
        }
        let sessions = sessions_of(&m, &touched);
        let c = counts_of(&m);
        drop(m);
        self.moved.send_modify(|n| *n += 1);
        self.counts.send_if_modified(|old| {
            let c = Counts {
                reminder: old.reminder,
                needs_you: old.needs_you,
                ..c
            };
            std::mem::replace(old, c) != c
        });
        // A task set for later has its card from the model alone
        // (`waiting_to_start`): the scheduled cards' worker reads it now, not
        // at its idle wake a minute on (issue 46).
        self.future.sched.notify_one();
        sessions
    }

    /// One frame's changes. The sessions of the roots they touch.
    pub fn changed(&self, c: WorkChanged) -> HashSet<String> {
        let mut m = self.model.lock().unwrap();
        let mut touched: HashSet<String> = HashSet::new();
        for id in &c.gone {
            if let Some(v) = m.views.remove(id) {
                touched.insert(v.root);
            }
        }
        for v in c.views {
            apply(&mut m, v, &mut touched);
        }
        let sessions = sessions_of(&m, &touched);
        let n = counts_of(&m);
        drop(m);
        self.moved.send_modify(|n| *n += 1);
        self.counts.send_if_modified(|old| {
            let n = Counts {
                reminder: old.reminder,
                needs_you: old.needs_you,
                ..n
            };
            std::mem::replace(old, n) != n
        });
        sessions
    }

    /// What the place whose conversation is `session_id` shows.
    pub fn project(&self, session_id: &str) -> Projection {
        self.project_with(session_id, &[])
    }

    /// What the place shows, and the tasks of the conversations of the
    /// places `also` (a voice place's tasks, on the task home's board).
    pub fn project_with(&self, session_id: &str, also: &[String]) -> Projection {
        let m = self.model.lock().unwrap();
        let mut roots = roots_of(&m, session_id);
        for s in also {
            roots.extend(roots_of(&m, s));
        }
        if roots.is_empty() {
            return Projection::default();
        }
        let now = theseus_protocol::now_unix_ms();
        project(&m.views, &roots, now)
    }

    /// The sessions of the conversations the place whose session is
    /// `session_id` shows the work of: its own, Home's when it adopts them,
    /// with no association from retired thread bindings.
    pub fn sessions_shown(&self, session_id: &str) -> HashSet<String> {
        let m = self.model.lock().unwrap();
        let mut own: HashSet<String> = HashSet::from([session_id.to_string()]);
        own.extend(
            m.home
                .iter()
                .filter(|h| h.1 == session_id)
                .map(|h| h.0.clone()),
        );
        own
    }

    /// The conversations that answer at another's place: `(session, the
    /// place's session)` for Home.
    pub fn adopted(&self) -> Vec<(String, String)> {
        let m = self.model.lock().unwrap();
        m.home.iter().cloned().collect()
    }

    /// Every wake view the model holds, whatever its state: a fired one is
    /// `Done`, a cancelled one `Cancelled`. A routine is not in this model; its
    /// facts are the future's snapshot's (`runtime/sched.rs`).
    pub fn scheduled(&self) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        m.views
            .values()
            .filter(|v| v.kind == WorkKind::Wake)
            .cloned()
            .collect()
    }

    /// The tasks set to start later that have not (`task_view::waits_to_start`).
    pub fn waiting_to_start(&self) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        m.views
            .values()
            .filter(|v| crate::render::task_view::waits_to_start(v))
            .cloned()
            .collect()
    }

    /// The projects the model holds, the soonest next step first.
    pub fn projects(&self) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        let mut v: Vec<WorkView> = m
            .views
            .values()
            .filter(|v| v.kind == WorkKind::Project && !v.state.ended())
            .cloned()
            .collect();
        v.sort_by_key(|v| {
            (
                v.project
                    .as_ref()
                    .and_then(|p| p.next.as_ref())
                    .and_then(|n| n.due_at_ms)
                    .unwrap_or(u64::MAX),
                v.id.clone(),
            )
        });
        v
    }

    /// Every view under the root of the place whose conversation is `session_id`.
    pub fn in_place(&self, session_id: &str) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        let roots = roots_of(&m, session_id);
        m.views
            .values()
            .filter(|v| roots.contains(&v.root))
            .cloned()
            .collect()
    }

    /// The tasks going now under the place whose conversation is `session_id`
    /// (`render::horizon::going`): what `/agenda` lists beside what is coming.
    pub fn going_in(&self, session_id: &str) -> Vec<WorkView> {
        crate::render::horizon::going(&self.in_place(session_id))
    }

    /// The view `id` if it is under the place's root: a command never opens
    /// another place's task by naming its id.
    pub fn view_in_place(&self, session_id: &str, id: &str) -> Option<WorkView> {
        let m = self.model.lock().unwrap();
        let roots = roots_of(&m, session_id);
        m.views.get(id).filter(|v| roots.contains(&v.root)).cloned()
    }

    /// The views of the place, and of the places `also`, that the panel `id` is drawn from: its tasks, and what they started.
    pub fn panel(&self, session_id: &str, also: &[String], id: &str) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        let mut roots = roots_of(&m, session_id);
        for s in also {
            roots.extend(roots_of(&m, s));
        }
        let of = (m.views.values())
            .find(|v| roots.contains(&v.root) && v.panel.as_ref().is_some_and(|p| p.id == id))
            .map(|v| v.root.clone());
        let mut all: Vec<WorkView> = (m.views.values())
            .filter(|v| Some(&v.root) == of.as_ref())
            .filter(|v| v.panel.as_ref().is_none_or(|p| p.id == id))
            .cloned()
            .collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    /// The place's task that `text` names: an id or its end, else the one task
    /// whose title holds the words (case aside), if there is exactly one.
    pub fn find_task(&self, session_id: &str, text: &str) -> Option<WorkView> {
        let t = text.trim().trim_start_matches('…').to_lowercase();
        if t.is_empty() {
            return None;
        }
        let tasks: Vec<WorkView> = self
            .in_place(session_id)
            .into_iter()
            .filter(|v| v.kind == WorkKind::Task)
            .collect();
        if let Some(v) = tasks.iter().find(|v| {
            v.id.to_lowercase() == t || (t.len() >= 4 && v.id.to_lowercase().ends_with(&t))
        }) {
            return Some(v.clone());
        }
        let mut by_title = tasks
            .into_iter()
            .filter(|v| v.title.to_lowercase().contains(&t));
        let first = by_title.next()?;
        by_title.next().is_none().then_some(first)
    }

    /// Quiet the place's task pings until `until` (unix ms), or end the quiet.
    pub fn set_quiet(&self, target: &str, until: Option<u64>) {
        let mut q = self.quiet.lock().unwrap();
        match until {
            Some(t) => q.insert(target.to_string(), t),
            None => q.remove(target),
        };
    }

    /// Every task under the conversation `session_id` is the session of,
    /// whatever its state and whether its done ones were cleared, the oldest
    /// first (the thread sync reads it, theseus-i3do6).
    pub fn all_of(&self, session_id: &str) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        let roots = roots_of(&m, session_id);
        let mut all: Vec<WorkView> = m
            .views
            .values()
            .filter(|v| roots.contains(&v.root) && counted(v))
            .cloned()
            .collect();
        all.sort_by_key(|v| (v.started_at_ms, v.id.clone()));
        all
    }

    /// Clear done, pressed at the place that shows its own work and that of the places `also`: the ended tasks to clear,
    /// which the daemon is asked for. A task is seen by the daemon's mark on it alone (`cleared_at_ms`), never by the press:
    /// the daemon refuses what still asks for the owner, and a clear taken back on another surface is taken back here.
    pub fn clear_done(&self, session_id: &str, also: &[String]) -> Vec<String> {
        let mut m = self.model.lock().unwrap();
        m.cleared
            .insert(session_id.to_string(), theseus_protocol::now_unix_ms());
        let mut roots = roots_of(&m, session_id);
        for s in also {
            roots.extend(roots_of(&m, s));
        }
        m.views
            .values()
            .filter(|v| roots.contains(&v.root) && counted(v) && v.state.ended())
            // Not seen for good: a failure that still asks, or a role of a panel that lives.
            .filter(|v| !panel::needs(v))
            .filter(|v| v.panel.as_ref().is_none_or(|p| p.ended.is_some()))
            .map(|v| v.id.clone())
            .collect()
    }

    /// Whether the task was cleared since its own end, here or on another surface: the owner has seen its end
    /// (theseus-wy8pt).
    pub fn cleared_since_end(&self, id: &str) -> bool {
        let m = self.model.lock().unwrap();
        (m.views.get(id)).is_some_and(|v| v.state.ended() && v.cleared_at_ms.is_some())
    }

    /// Whether any place cleared its done ones at or after `at_ms`: the owner
    /// has seen what ended by then, of the items that are no task's (a fired
    /// reminder's post; `forum::archive`).
    pub fn cleared_since(&self, at_ms: u64) -> bool {
        self.model
            .lock()
            .unwrap()
            .cleared
            .values()
            .any(|t| *t >= at_ms)
    }

    /// A view held, by its id.
    pub fn view(&self, id: &str) -> Option<WorkView> {
        self.model.lock().unwrap().views.get(id).cloned()
    }

    /// The sessions of the conversation the view `id` is under, as `notify_places` tells them; none when it is not held.
    pub fn sessions_over(&self, id: &str) -> HashSet<String> {
        let m = self.model.lock().unwrap();
        let root = m.views.get(id).map(|v| v.root.clone());
        sessions_of(&m, &root.into_iter().collect())
    }

    /// The open question of the task `id`: its own view, which carries the
    /// options, else the task's brief.
    pub fn question_of(&self, id: &str) -> Option<theseus_protocol::work::Question> {
        let m = self.model.lock().unwrap();
        m.views
            .values()
            .filter(|v| {
                v.kind == WorkKind::Question && v.parent.as_deref() == Some(id) && !v.state.ended()
            })
            .find_map(|v| v.question.clone())
            .or_else(|| m.views.get(id).and_then(|v| v.question.clone()))
    }

    /// The sessions the binding should watch, as `work.watch` names them.
    pub(super) fn roots(shared: &Shared) -> Vec<String> {
        let r = shared.routes.lock().unwrap();
        let mut roots: Vec<String> = r
            .by_session
            .keys()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        roots.extend(
            shared
                .tasks
                .model
                .lock()
                .unwrap()
                .home
                .as_ref()
                .map(|h| h.0.clone()),
        );
        roots
    }

    /// The status is due again (a fresh gateway session).
    pub fn resend(&self) {
        self.resend.notify_one();
    }

    /// Resolves when `resend` was called.
    pub async fn resent(&self) {
        self.resend.notified().await;
    }

    pub fn v2_refused(&self) -> bool {
        self.v2_refused.load(Ordering::Relaxed)
    }

    pub fn refuse_v2(&self) {
        self.v2_refused.store(true, Ordering::Relaxed);
    }

    /// When the place's task pings are quiet until, if they are.
    pub fn quiet_until(&self, target: &str) -> Option<u64> {
        let now = theseus_protocol::now_unix_ms();
        let mut q = self.quiet.lock().unwrap();
        match q.get(target) {
            Some(&t) if t > now => Some(t),
            Some(_) => {
                q.remove(target);
                None
            }
            None => None,
        }
    }

    /// Quiet an hour, or end the quiet. True when it is quiet now.
    pub fn toggle_quiet(&self, target: &str) -> bool {
        if self.quiet_until(target).is_some() {
            self.quiet.lock().unwrap().remove(target);
            return false;
        }
        let until = theseus_protocol::now_unix_ms() + 3_600_000;
        self.quiet.lock().unwrap().insert(target.to_string(), until);
        true
    }

    /// The views of `kind` under the task `id`, newest first.
    pub fn children_of(&self, id: &str, kind: WorkKind) -> Vec<WorkView> {
        let m = self.model.lock().unwrap();
        let mut v: Vec<WorkView> = m
            .views
            .values()
            .filter(|v| v.kind == kind && v.parent.as_deref() == Some(id))
            .cloned()
            .collect();
        v.sort_by_key(|v| std::cmp::Reverse(v.started_at_ms));
        v
    }
}

/// The tasks that reported to `target` and have ended, newest first, from the
/// store (`task.list`), each with its report's first line (read for the
/// newest `history::SHOWN` alone) and the post or channel it worked in; none
/// where `show` lists none. And how many are in each drawer, whatever it shows.
pub(super) async fn finished(
    shared: &Arc<Shared>,
    target: &str,
    show: Show,
    kept: Drawers,
) -> (Vec<crate::render::history::Row>, Vec<(Shelf, usize)>) {
    // Over what is now, the drawers he keeps open are listed too.
    let show = match show {
        Show::Open if !kept.is_empty() => Show::Drawers(kept),
        s => s,
    };
    use crate::render::history::{Ended, Row, SHOWN};
    let listed = shared
        .rpc
        .call::<_, theseus_protocol::TaskListResult>(
            theseus_protocol::method::TASK_LIST,
            theseus_protocol::TaskListParams {
                target: Some(target.to_string()),
                ..Default::default()
            },
        )
        .await;
    let Ok(mut listed) = listed else {
        return Default::default();
    };
    let drawers = theseus_protocol::work::shelf::drawers(listed.tasks.iter().map(|t| t.shelf));
    if !show.stored() {
        listed.tasks.clear();
    }
    let mut ended: Vec<_> = listed
        .tasks
        .into_iter()
        .filter(|t| {
            matches!(
                t.state.as_str(),
                "complete" | "failed" | "budget_exhausted" | "cancelled"
            )
        })
        .filter(|t| show.takes(t.shelf))
        .collect();
    ended.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
    let node_of = |session: &str| {
        listed
            .records
            .iter()
            .find(|r| r.session.as_deref() == Some(session))
            .and_then(|r| r.evidence.iter().rev().find(|e| e.by == "report"))
            .and_then(|e| e.node.clone())
    };
    let nodes: Vec<Option<String>> = ended
        .iter()
        .take(SHOWN)
        .map(|t| node_of(&t.task_id))
        .collect();
    let core = shared.core.clone();
    let said = tokio::task::spawn_blocking(move || {
        nodes
            .into_iter()
            .map(|n| {
                n.and_then(|n| core.outbox.said(&n)).and_then(|t| {
                    t.lines()
                        .find(|l| !l.trim().is_empty())
                        .map(|l| l.trim().to_string())
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let rows = (ended.into_iter().enumerate())
        .map(|(i, t)| {
            let why = t.ended_reason.clone();
            Row {
                short: t.short.clone(),
                title: t.title.clone().unwrap_or_default(),
                ended: match t.state.as_str() {
                    "complete" => Ended::Done,
                    "cancelled" => Ended::Stopped(why),
                    _ => Ended::Failed(why),
                },
                at_ms: t.updated_at_ms,
                cost_usd: t.cost_usd,
                said: said.get(i).cloned().flatten(),
                link: shared.place_of_task(&t.task_id, &t.execution_id),
                shelf: t.shelf,
            }
        })
        .collect();
    (rows, drawers)
}

/// The executions at the top of the conversations the place whose session is
/// `session_id` shows the tasks of: its own, and Home's when it adopts them.
fn roots_of(m: &Model, session_id: &str) -> HashSet<String> {
    let adopted = m
        .home
        .as_ref()
        .filter(|h| h.1 == session_id)
        .map(|h| h.0.as_str());
    m.views
        .values()
        .filter(|v| v.kind == WorkKind::Conversation)
        .filter(|v| {
            v.session_id
                .as_deref()
                .is_some_and(|s| s == session_id || Some(s) == adopted)
        })
        .map(|v| v.id.clone())
        .collect()
}

/// The position rule: a view older than the one held is dropped.
fn apply(m: &mut Model, v: WorkView, touched: &mut HashSet<String>) {
    if m.views
        .get(&v.id)
        .is_some_and(|old| old.position > v.position)
    {
        return;
    }
    touched.insert(v.root.clone());
    m.views.insert(v.id.clone(), v);
}

/// The sessions of the places whose tasks are under one of `roots`: a
/// conversation's own, and for Home the place that adopts its tasks.
fn sessions_of(m: &Model, roots: &HashSet<String>) -> HashSet<String> {
    m.views
        .values()
        .filter(|v| v.kind == WorkKind::Conversation && roots.contains(&v.id))
        .filter_map(|v| v.session_id.clone())
        .map(|s| match &m.home {
            Some((home, place)) if *home == s => place.clone(),
            _ => s,
        })
        .collect()
}

/// One place's three parts, from the views under `roots`.
fn project(views: &HashMap<String, WorkView>, roots: &HashSet<String>, now_ms: u64) -> Projection {
    let mut p = Projection::default();
    let here = || views.values().filter(|v| roots.contains(&v.root));
    let over = |v: &WorkView| {
        let at = v.ended_at_ms.unwrap_or(v.state_since_ms);
        v.cleared_at_ms.is_none() && now_ms.saturating_sub(at) < DONE_SHOWN_MS
    };
    // A panel shows whole while it lives; once it has ended and asks for nothing, as a done task does.
    let mut grouped: HashSet<&str> = HashSet::new();
    for g in panel::groups(here()) {
        let shown = !g.folds() && g.tasks().any(|v| v.cleared_at_ms.is_none());
        grouped.extend(g.tasks().map(|v| v.id.as_str()));
        if g.shelf() == Some(Shelf::Agents) {
            p.agents
                .extend(g.tasks().filter(|v| v.state.working()).cloned());
            continue;
        }
        if shown || g.tasks().any(over) {
            p.panels.extend(g.tasks().cloned());
        }
    }
    if !p.panels.is_empty() {
        let under = |v: &&WorkView| v.panel.is_none() && (panel::needs(v) || v.state.working());
        p.panels.extend(here().filter(under).cloned());
    }
    for v in here().filter(|v| counted(v)) {
        // What waits for the owner is here whatever its age, and no Clear takes it away (issue 155).
        if panel::needs(v) {
            p.needs.push(v.clone());
        } else if grouped.contains(v.id.as_str()) {
            continue;
        } else if v.shelf == Some(Shelf::Agents) {
            if v.state.working() {
                p.agents.push(v.clone());
            }
        } else if v.state.working() {
            p.working.push(v.clone());
        } else if v.state.ended() && over(v) {
            p.done.push(v.clone());
        }
    }
    p.panels.sort_by(|a, b| a.id.cmp(&b.id));
    p.needs.sort_by_key(|v| {
        (
            v.question
                .as_ref()
                .map_or(v.state_since_ms, |q| q.asked_at_ms),
            v.id.clone(),
        )
    });
    p.working.sort_by_key(|v| (v.started_at_ms, v.id.clone()));
    p.done.sort_by_key(|v| {
        (
            std::cmp::Reverse(v.ended_at_ms.unwrap_or(v.state_since_ms)),
            v.id.clone(),
        )
    });
    p
}

/// The loop that keeps the watch: asks at the start, and again whenever the
/// places' sessions change. It ends with the daemon's stop.
pub(super) fn watch_loop(shared: &Arc<Shared>) {
    super::horizon::start(shared);
    super::sched::start(shared);
    let s = shared.clone();
    tokio::spawn(async move {
        let stopped = s.core.outbox.stopped();
        tokio::pin!(stopped);
        let mut retry = Duration::ZERO;
        loop {
            retry = if ask(&s).await {
                Duration::ZERO
            } else {
                ask_again_after(retry)
            };
            tokio::select! {
                () = s.tasks.again.notified() => {}
                // A failed ask (the engine not ready at the start) is not left
                // until a rebind or a lost stream: it is asked again.
                () = async {
                    if retry.is_zero() {
                        std::future::pending::<()>().await;
                    } else {
                        tokio::time::sleep(retry).await;
                    }
                } => {}
                () = &mut stopped => return,
            }
            // A burst of binds is one ask.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
}

/// Home's session and the session of the owner's DM place that adopts its
/// tasks: both must exist, and the place must be one this binding draws.
fn home_of(shared: &Shared) -> Option<(String, String)> {
    let core = &shared.core;
    let home = core
        .store
        .get_meta::<String>(theseus_core::wake_home::HOME_SESSION)
        .ok()
        .flatten()?;
    let routes = shared.routes.lock().unwrap();
    core.runner
        .place_rule
        .owner_dm_places()
        .into_iter()
        .filter_map(|p| core.outbox.place_session(&p).ok().flatten())
        .find(|s| *s != home && routes.by_session.contains_key(s))
        .map(|s| (home, s))
}

/// Read the watch now: the roots the places have, as `work.watch` names them, and what the board holds.
/// False when the call failed (the loop asks again after a wait).
pub(super) async fn ask(shared: &Arc<Shared>) -> bool {
    shared.tasks.set_home(home_of(shared));
    let roots = Tasks::roots(shared);
    if roots.is_empty() {
        shared.look_for_ends(None);
        return true;
    }
    let p = WorkWatchParams {
        limit: Some(20),
        roots: Some(roots),
        interactive: Some(false),
        // So a panel or a task that ended is still told after a restart.
        ended: Some(ENDED_READ),
    };
    let ticket = shared.tasks.ticket();
    match shared
        .rpc
        .call::<_, WorkWatchResult>(theseus_protocol::method::WORK_WATCH, p)
        .await
    {
        Ok(r) => {
            shared.tasks.snapshot(ticket, r);
            // Every place draws again: a board pinned before a restart is
            // brought up to date, or says all clear.
            shared.broadcast(|| PlaceMsg::Tasks);
            shared.look_for_ends(None);
            true
        }
        Err(e) => {
            shared.board.error("work.watch", None, e);
            false
        }
    }
}

/// How long to wait before asking again after a failed ask: 2 s, doubling to a
/// minute.
fn ask_again_after(was: Duration) -> Duration {
    if was.is_zero() {
        Duration::from_secs(2)
    } else {
        (was * 2).min(Duration::from_secs(60))
    }
}

/// The engine's events the model takes (`route`): a frame's changes, and a
/// lost stream, which is read again. True when the event is the model's.
pub(super) fn heard(shared: &Arc<Shared>, e: &theseus_protocol::Event) -> bool {
    use theseus_protocol::Event;
    match e {
        Event::WorkChanged(c) => {
            let sessions = shared.tasks.changed(c.clone());
            notify_places(shared, sessions);
            shared.tasks.future.dirty();
            true
        }
        Event::WorkNotice(_) => true,
        // A reminder, a routine's or a watch's wake was told: the future moved.
        Event::WakeNoticed(_) => {
            shared.tasks.future.dirty();
            false
        }
        Event::EventsLost(_) => {
            shared.tasks.rewatch();
            true
        }
        // Every execution's, watched or not: a task no place tells of any more may have ended.
        Event::ExecutionChanged(x) => {
            shared.heard_end(x);
            false
        }
        _ => false,
    }
}

/// Tell the places whose tasks changed.
fn notify_places(shared: &Shared, sessions: HashSet<String>) {
    let r = shared.routes.lock().unwrap();
    for s in sessions {
        if let Some(tx) = r.by_session.get(&s) {
            let _ = tx.send(PlaceMsg::Tasks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::work::Rollup;
    use theseus_protocol::work::WorkState;
    use theseus_protocol::{Attention, Level};

    pub(crate) fn view(
        id: &str,
        kind: WorkKind,
        root: &str,
        state: WorkState,
        position: u64,
    ) -> WorkView {
        WorkView {
            moved_to: None,
            forum_url: None,
            id: id.into(),
            kind,
            position,
            at_ms: position,
            parent: None,
            root: root.into(),
            session_id: Some(format!("ses_{id}")),
            title: format!("title of {id}"),
            place: None,
            state,
            previous: None,
            attention: Attention {
                level: Level::Working,
                label: String::new(),
                since_ms: position,
            },
            started_at_ms: position,
            state_since_ms: position,
            ended_at_ms: state.ended().then_some(position),
            doing: None,
            progress: None,
            question: None,
            cost: None,
            eta: None,
            below: Some(Rollup::default()),
            why: None,
            report: None,
            woke: None,
            expect: None,
            flagged: false,
            dismissed: false,
            read: false,
            retry_of: None,
            forecast: None,
            purpose: None,
            next_at_ms: None,
            series: None,
            paused: false,
            routine: None,
            watch: None,
            project: None,
            panel: None,
            started: None,
            shelf: None,
            card: None,
            cleared_at_ms: None,
        }
    }

    impl Tasks {
        /// For the archive's test: `task` ended at `ended_ms` under the
        /// conversation whose session is `ses_exe_chat`.
        pub(crate) fn ended_for_tests(&self, task: &str, ended_ms: u64) {
            self.cleared_for_tests(task, ended_ms, None);
        }

        /// The same, with the daemon's mark of when it was cleared.
        pub(crate) fn cleared_for_tests(&self, task: &str, ended_ms: u64, cleared: Option<u64>) {
            let chat = view(
                "exe_chat",
                WorkKind::Conversation,
                "exe_chat",
                WorkState::Ready,
                1,
            );
            let mut done = view(task, WorkKind::Task, "exe_chat", WorkState::Done, 2);
            done.ended_at_ms = Some(ended_ms);
            done.cleared_at_ms = cleared;
            self.changed(changed_of(vec![chat, done], &[]));
        }
    }

    /// The drawer Agents, kept open, stands beside what works now; opened by itself, in its place.
    #[test]
    fn agents_kept_open_are_beside_what_works() {
        let v = |id: &str| view(id, WorkKind::Task, "r", WorkState::Running, 1);
        let p = || Projection {
            working: vec![v("his")],
            agents: vec![v("theirs")],
            ..Default::default()
        };
        let ids = |p: Projection| -> Vec<String> { p.working.into_iter().map(|v| v.id).collect() };
        let agents = Drawers::of([Shelf::Agents]);
        assert_eq!(ids(p().shown(Show::Open, agents)), ["his", "theirs"]);
        assert_eq!(ids(p().shown(Show::Open, Drawers::default())), ["his"]);
        assert_eq!(ids(p().shown(Show::Drawers(agents), agents)), ["theirs"]);
    }

    #[test]
    fn a_clear_after_the_tasks_end_has_seen_it() {
        let t = Tasks::default();
        let now = theseus_protocol::now_unix_ms();
        t.ended_for_tests("exe_a", now - 1000);
        assert!(!t.cleared_since_end("exe_a"), "never cleared");
        let asked = t.clear_done("ses_exe_chat", &[]);
        assert_eq!(asked, ["exe_a"]);
        assert!(
            !t.cleared_since_end("exe_a"),
            "pressed, and the daemon has not cleared it"
        );
        assert_eq!(t.project("ses_exe_chat").done.len(), 1);
        t.cleared_for_tests("exe_a", now - 1000, Some(now));
        assert!(t.cleared_since_end("exe_a"));
        assert!(t.project("ses_exe_chat").done.is_empty());
        // Taken back on another surface (`list.unclear`), it is back here, its end the same.
        t.ended_for_tests("exe_a", now - 1000);
        assert!(!t.cleared_since_end("exe_a"), "restored");
        assert_eq!(t.project("ses_exe_chat").done.len(), 1);
        t.ended_for_tests("exe_a", now + 60_000);
        assert!(!t.cleared_since_end("exe_a"), "ended again after the clear");
        assert!(!t.cleared_since_end("exe_none"));
    }

    fn changed_of(views: Vec<WorkView>, gone: &[&str]) -> WorkChanged {
        WorkChanged {
            position: views.iter().map(|v| v.position).max().unwrap_or(0),
            at_ms: 0,
            views,
            gone: gone.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn a_task_goes_to_the_place_of_its_roots_conversation() {
        let t = Tasks::default();
        let sessions = t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                view("exe_a", WorkKind::Task, "exe_chat", WorkState::Running, 2),
                view(
                    "exe_other",
                    WorkKind::Conversation,
                    "exe_other",
                    WorkState::Ready,
                    1,
                ),
                view("exe_b", WorkKind::Task, "exe_other", WorkState::Running, 2),
            ],
            &[],
        ));
        assert_eq!(sessions.len(), 2);
        let mine = t.project("ses_exe_chat");
        assert_eq!(mine.working.len(), 1);
        assert_eq!(mine.working[0].id, "exe_a");
        assert_eq!(t.project("ses_exe_other").working[0].id, "exe_b");
        assert!(t.project("ses_nobody").is_empty());
    }

    #[test]
    fn the_chats_own_question_is_no_task_and_makes_no_board() {
        let t = Tasks::default();
        let mut chat = view(
            "exe_chat",
            WorkKind::Conversation,
            "exe_chat",
            WorkState::NeedsYou,
            2,
        );
        chat.attention.level = Level::NeedsYou;
        t.changed(changed_of(vec![chat], &[]));
        assert!(t.project("ses_exe_chat").is_empty());
        assert_eq!(*t.counts().borrow(), Counts::default());
    }

    #[test]
    fn an_older_position_never_replaces_a_newer_view() {
        let t = Tasks::default();
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                view("exe_a", WorkKind::Task, "exe_chat", WorkState::Done, 9),
            ],
            &[],
        ));
        // A late frame says it still ran.
        t.changed(changed_of(
            vec![view(
                "exe_a",
                WorkKind::Task,
                "exe_chat",
                WorkState::Running,
                5,
            )],
            &[],
        ));
        assert_eq!(t.view("exe_a").unwrap().state, WorkState::Done);
    }

    #[test]
    fn counts_are_the_whole_models_and_a_gone_view_leaves_them() {
        let t = Tasks::default();
        let mut rx = t.counts();
        let mut ask = view("exe_a", WorkKind::Task, "exe_chat", WorkState::NeedsYou, 3);
        ask.attention.level = Level::NeedsYou;
        // What waits is the daemon's list, and no count of these views.
        t.set_needs(1);
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                ask,
                view("exe_b", WorkKind::Task, "exe_chat", WorkState::Running, 2),
                view("exe_c", WorkKind::Task, "exe_chat", WorkState::Waiting, 2),
                // A job is not a task.
                view("act_j", WorkKind::Job, "exe_chat", WorkState::Running, 2),
            ],
            &[],
        ));
        assert_eq!(
            *rx.borrow_and_update(),
            Counts {
                needs_you: 1,
                running: 2,
                reminder: None
            }
        );
        t.changed(changed_of(vec![], &["exe_b", "exe_c"]));
        assert_eq!(
            *rx.borrow_and_update(),
            Counts {
                needs_you: 1,
                running: 0,
                reminder: None
            }
        );
    }

    /// The model is loaded once a watch's answer is applied, and a failed ask
    /// is asked again after 2 s, doubling to a minute.
    #[test]
    fn the_model_is_loaded_by_a_snapshot_and_a_failed_ask_is_asked_again_with_backoff() {
        let t = Tasks::default();
        assert!(!t.loaded());
        let r: WorkWatchResult = serde_json::from_value(serde_json::json!({
            "position": 1, "views": [], "total": 0
        }))
        .unwrap_or_else(|e| panic!("a watch answer: {e}"));
        t.snapshot(1, r);
        assert!(t.loaded());
        let mut wait = Duration::ZERO;
        let mut seen = Vec::new();
        for _ in 0..8 {
            wait = ask_again_after(wait);
            seen.push(wait.as_secs());
        }
        assert_eq!(seen, [2, 4, 8, 16, 32, 60, 60, 60]);
    }

    /// The scheduled cards' worker is woken when the work model's answer is
    /// applied (issue 46): a task set for later is a card only once the model
    /// holds it, and nothing else woke the worker, which slept a minute.
    #[tokio::test]
    async fn the_card_worker_is_woken_when_the_work_model_first_answers() {
        let t = Tasks::default();
        let _ = tokio::time::timeout(Duration::ZERO, t.future.sched.notified()).await;
        let mut later = crate::render::task_view::tests::deferred(1_790_003_600_000);
        later.id = "exe_later".into();
        later.root = "exe_chat".into();
        t.snapshot(
            1,
            WorkWatchResult {
                position: 1,
                views: vec![later],
                total: 1,
            },
        );
        assert_eq!(t.waiting_to_start().len(), 1);
        tokio::time::timeout(Duration::from_millis(100), t.future.sched.notified())
            .await
            .expect("the card worker was not woken");
    }

    #[test]
    fn a_task_set_for_later_is_not_a_running_task_in_the_counts() {
        let t = Tasks::default();
        let mut rx = t.counts();
        let mut later = crate::render::task_view::tests::deferred(1_790_003_600_000);
        later.id = "exe_later".into();
        later.root = "exe_chat".into();
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                view("exe_b", WorkKind::Task, "exe_chat", WorkState::Running, 2),
                later,
            ],
            &[],
        ));
        assert_eq!(rx.borrow_and_update().running, 1, "only the one that runs");
        assert_eq!(t.waiting_to_start().len(), 1);
    }

    /// The bot's status line: a task that only waits for its start time is no
    /// running task, so with nothing else the status is cleared; one that works
    /// is as it was.
    #[test]
    fn the_status_line_says_running_only_for_work_that_works() {
        use crate::runtime::presence::line;
        let conversation = view(
            "exe_chat",
            WorkKind::Conversation,
            "exe_chat",
            WorkState::Ready,
            1,
        );
        let mut later = crate::render::task_view::tests::deferred(1_790_003_600_000);
        later.id = "exe_later".into();
        later.root = "exe_chat".into();
        let t = Tasks::default();
        t.changed(changed_of(vec![conversation, later.clone()], &[]));
        assert_eq!(line(*t.counts().borrow()), None, "only a scheduled task");
        t.changed(changed_of(
            vec![view(
                "exe_b",
                WorkKind::Task,
                "exe_chat",
                WorkState::Running,
                2,
            )],
            &[],
        ));
        assert_eq!(
            line(*t.counts().borrow()).as_deref(),
            Some("⚙️ 1 running"),
            "one that works, beside the scheduled one"
        );
        t.changed(changed_of(vec![], &["exe_b"]));
        let mut started = later;
        started.state = WorkState::Running;
        started.doing = None;
        t.changed(changed_of(vec![started], &[]));
        assert_eq!(
            line(*t.counts().borrow()).as_deref(),
            Some("⚙️ 1 running"),
            "the scheduled task once it has started"
        );
    }

    #[test]
    fn a_snapshot_replaces_its_roots_and_drops_the_active_views_of_roots_it_lost() {
        let t = Tasks::default();
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                view("exe_a", WorkKind::Task, "exe_chat", WorkState::Running, 2),
                view(
                    "exe_old",
                    WorkKind::Conversation,
                    "exe_old",
                    WorkState::Ready,
                    1,
                ),
                view("exe_x", WorkKind::Task, "exe_old", WorkState::Running, 2),
            ],
            &[],
        ));
        // While the binding was away: a ended, exe_old went cold and ended.
        t.snapshot(
            1,
            WorkWatchResult {
                position: 10,
                views: vec![
                    view(
                        "exe_chat",
                        WorkKind::Conversation,
                        "exe_chat",
                        WorkState::Ready,
                        8,
                    ),
                    view("exe_a", WorkKind::Task, "exe_chat", WorkState::Done, 9),
                ],
                total: 2,
            },
        );
        assert_eq!(t.view("exe_a").unwrap().state, WorkState::Done);
        assert!(
            t.view("exe_x").is_none(),
            "an active view of a lost root is stale"
        );
    }

    /// The watch is subscribed before the board is read, so a frame can reach the model while the snapshot
    /// is on its way: what the frame made is newer than the snapshot, which cannot have listed it
    /// (theseus-hzdlf).
    #[test]
    fn a_snapshot_keeps_the_views_newer_than_itself() {
        let t = Tasks::default();
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                // Born after the board was read for the snapshot below (position 10).
                view("exe_a", WorkKind::Task, "exe_chat", WorkState::Running, 12),
            ],
            &[],
        ));
        t.snapshot(
            2,
            WorkWatchResult {
                position: 10,
                views: vec![view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    8,
                )],
                total: 1,
            },
        );
        assert_eq!(t.view("exe_a").unwrap().state, WorkState::Running);
    }

    /// A snapshot carries no ended child, so it says nothing of an ended task the model holds: one that
    /// began and ended while the snapshot was on its way is still told to its place (theseus-hzdlf).
    #[test]
    fn a_snapshot_keeps_an_ended_task_it_does_not_carry() {
        let t = Tasks::default();
        // Ended a minute ago: a view ended over a day ago is dropped (below).
        let mut a = view("exe_a", WorkKind::Task, "exe_chat", WorkState::Done, 9);
        a.ended_at_ms = Some(theseus_protocol::now_unix_ms() - 60_000);
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                a,
            ],
            &[],
        ));
        t.snapshot(
            3,
            WorkWatchResult {
                position: 10,
                views: vec![view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    8,
                )],
                total: 1,
            },
        );
        assert_eq!(t.view("exe_a").unwrap().state, WorkState::Done);
    }

    /// A lost `gone` frame must not keep an ended view for good: a snapshot drops one ended over
    /// `DONE_SHOWN_MS` ago, whatever it carries, and keeps one ended a minute ago (theseus-0mq02).
    #[test]
    fn a_snapshot_drops_an_ended_view_older_than_done_shown() {
        let t = Tasks::default();
        let now = theseus_protocol::now_unix_ms();
        let ended = |id: &str, ago: u64| {
            let mut v = view(id, WorkKind::Task, "exe_chat", WorkState::Done, 9);
            v.ended_at_ms = Some(now - ago);
            v
        };
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                ended("exe_old", 2 * DONE_SHOWN_MS),
                ended("exe_new", 60_000),
            ],
            &[],
        ));
        let touched = t.snapshot(
            1,
            WorkWatchResult {
                position: 10,
                views: vec![view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    8,
                )],
                total: 1,
            },
        );
        assert!(
            t.view("exe_old").is_none(),
            "a day-old ended view is dropped"
        );
        assert!(t.view("exe_new").is_some(), "a recent one stays");
        assert!(!touched.is_empty(), "its root is touched");
    }

    /// The RPC gives no reply order: a snapshot from an older ask arriving after a newer one's is
    /// ignored, so it cannot drop the view of a root the newer one carried (theseus-x4s7g).
    #[test]
    fn an_older_snapshot_never_undoes_a_newer_one() {
        let t = Tasks::default();
        let chat =
            |root: &str, pos| view(root, WorkKind::Conversation, root, WorkState::Ready, pos);
        let (older, newer) = (t.ticket(), t.ticket());
        t.snapshot(
            newer,
            WorkWatchResult {
                position: 10,
                views: vec![
                    chat("exe_a", 5),
                    chat("exe_b", 5),
                    view("exe_bt", WorkKind::Task, "exe_b", WorkState::Running, 6),
                ],
                total: 3,
            },
        );
        let late = t.snapshot(
            older,
            WorkWatchResult {
                position: 9,
                views: vec![chat("exe_a", 5)],
                total: 1,
            },
        );
        assert!(late.is_empty());
        assert_eq!(t.view("exe_bt").unwrap().state, WorkState::Running);
    }

    #[test]
    fn done_tasks_show_until_the_place_clears_them() {
        let t = Tasks::default();
        let now = theseus_protocol::now_unix_ms();
        let mut done = view(
            "exe_a",
            WorkKind::Task,
            "exe_chat",
            WorkState::Done,
            now - 1000,
        );
        done.ended_at_ms = Some(now - 1000);
        let mut old = view(
            "exe_b",
            WorkKind::Task,
            "exe_chat",
            WorkState::Done,
            now - 2 * DONE_SHOWN_MS,
        );
        old.ended_at_ms = Some(now - 2 * DONE_SHOWN_MS);
        t.changed(changed_of(
            vec![
                view(
                    "exe_chat",
                    WorkKind::Conversation,
                    "exe_chat",
                    WorkState::Ready,
                    1,
                ),
                done,
                old,
            ],
            &[],
        ));
        assert_eq!(
            t.project("ses_exe_chat").done.len(),
            1,
            "a day-old one is not shown"
        );
        let mut asked = t.clear_done("ses_exe_chat", &[]);
        asked.sort();
        assert_eq!(asked, ["exe_a", "exe_b"]);
        let mut seen = t.view("exe_a").unwrap();
        seen.cleared_at_ms = Some(now);
        t.changed(changed_of(vec![seen], &[]));
        assert!(t.project("ses_exe_chat").done.is_empty());
    }

    /// Issue 155: a failure the owner has not dismissed is on the board whatever its age, and no Clear done takes it away;
    /// dismissed, it goes.
    #[test]
    fn a_failure_waits_on_the_board_past_its_day_and_past_a_clear() {
        let t = Tasks::default();
        let old = theseus_protocol::now_unix_ms() - 6 * DONE_SHOWN_MS;
        let mut v = view(
            "exe_gulls",
            WorkKind::Task,
            "exe_chat",
            WorkState::Failed,
            2,
        );
        v.ended_at_ms = Some(old);
        v.attention.level = theseus_protocol::Level::NeedsYou;
        let home = view(
            "exe_chat",
            WorkKind::Conversation,
            "exe_chat",
            WorkState::Ready,
            1,
        );
        t.changed(changed_of(vec![home, v.clone()], &[]));
        assert!(t.clear_done("ses_exe_chat", &[]).is_empty());
        let ids = |t: &Tasks| {
            t.project("ses_exe_chat")
                .needs
                .iter()
                .map(|v| v.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&t), ["exe_gulls"]);
        v.dismissed = true;
        v.attention.level = theseus_protocol::Level::Idle;
        v.position = 3;
        t.changed(changed_of(vec![v], &[]));
        assert!(ids(&t).is_empty());
    }

    /// A panel's tasks are one part of the board, in neither list beside it; a role that waits is under Needs you too.
    #[test]
    fn a_panels_tasks_are_one_part_and_a_role_that_waits_is_never_only_there() {
        let t = Tasks::default();
        let home = view(
            "exe_chat",
            WorkKind::Conversation,
            "exe_chat",
            WorkState::Ready,
            1,
        );
        let role = |id: &str, name: &str, order: u32, state: WorkState| {
            let mut v = view(id, WorkKind::Task, "exe_chat", state, 2);
            v.ended_at_ms = state.ended().then_some(1);
            v.attention.level = match state {
                WorkState::NeedsYou => theseus_protocol::Level::NeedsYou,
                WorkState::Done => theseus_protocol::Level::Idle,
                _ => theseus_protocol::Level::Working,
            };
            v.panel = Some(panel::PanelPart {
                id: "pnl_1".into(),
                title: "Cache design".into(),
                role: name.into(),
                order,
                round: 1,
                at_round: 1,
                rounds: 2,
                check_of: None,
                verdict: None,
                passed: None,
                finding: None,
                ended: None,
            });
            v
        };
        let views = vec![
            home,
            role("exe_a", "architect", 0, WorkState::Done),
            role("exe_w", "writer", 1, WorkState::NeedsYou),
        ];
        t.changed(changed_of(views, &[]));
        let p = t.project("ses_exe_chat");
        assert!(p.done.is_empty() && p.working.is_empty());
        assert_eq!(
            p.needs.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["exe_w"]
        );
        let lines = crate::render::board_v2::panel_lines(&p.panels, 1, 14).join("\n");
        assert!(
            lines.contains("⧉ Cache design · round 1 of 2 · Writer needs you"),
            "{lines}"
        );
        assert!(
            lines.contains("**Architect** · reported"),
            "an old report stays while the panel lives: {lines}"
        );
    }
}
