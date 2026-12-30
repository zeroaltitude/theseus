//! The session event bus: every turn's notifications go to the connection that
//! asked for the turn and to every connection watching the session
//! (`session.watch`). Continuation turns, which no client asked for, reach
//! watchers only. Senders whose connection closed are pruned on publish.
//!
//! The push (theseus-in3): `execution.changed`, `confirm.requested`, and
//! `confirm.resolved` also go to every `executions.watch` subscriber, the
//! all-session watchers, once to a connection that is both. So do a
//! tightening and its undo (theseus-n9wa), which `publish_all` sends.
//!
//! Each notification is serialized once, at the first connection that queues
//! it, and every other queues the same line (theseus-celu.36): the
//! requester's, each watcher's, and each all-session watcher's.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use theseus_protocol::{notify, Event, Message, WorkChanged};

use crate::outbound::{Note, Outbound};
use crate::push::{WorkOut, WorkScope};
use crate::scrub::Scrubber;

/// A watcher: its connection id and where its messages go.
type Watcher = (String, Outbound);

/// A `work.watch` connection (theseus-hkx30): what it sees, and whether a
/// person is looking at its screen.
struct WorkWatcher {
    conn: String,
    tx: Outbound,
    scope: WorkScope,
    interactive: bool,
}

#[derive(Default)]
pub struct SessionBus {
    subs: Mutex<HashMap<String, Vec<Watcher>>>,
    /// The connections of a person's terminal or page that have a session open (`session.watch { open }`, issue 165), by
    /// session. Taken alone.
    open: Mutex<HashMap<String, HashSet<String>>>,
    /// The `executions.watch` subscribers (theseus-in3). The lock order is
    /// `subs`, then `all`.
    all: Mutex<Vec<Watcher>>,
    /// The `work.watch` subscribers (theseus-hkx30), each with its scope.
    /// Taken alone: never under `subs` or `all`.
    work: Mutex<Vec<WorkWatcher>>,
    /// The followed jobs' outputs (`action.output`, theseus-e1hu4): each
    /// connection's follower of each job, so `action.unfollow` and the
    /// connection's end stop it. Taken alone.
    follows: Mutex<HashMap<(String, String), tokio::task::AbortHandle>>,
    /// A test's tap: every message published, whoever watches (the output
    /// golden, theseus-j6qn).
    #[cfg(test)]
    pub(crate) tap: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Message>>>,
}

/// What goes to every session's watchers as well as the session's own: the
/// push's notifications.
fn wide(msg: &Message) -> bool {
    match msg {
        Message::Notification(n) => matches!(
            n.method.as_str(),
            notify::EXECUTION_CHANGED
                | notify::CONFIRM_REQUESTED
                | notify::CONFIRM_RESOLVED
                | notify::TASK_CHANGED
                | notify::WAKE_NOTICED
                | notify::SELF_CHANGED
                | notify::CALENDAR_CHANGED
                | notify::POLICY_TIGHTENED
                | notify::POLICY_UNTIGHTENED
        ),
        _ => false,
    }
}

impl SessionBus {
    /// Watch every session's executions and questions (`executions.watch`),
    /// replacing an earlier watch of the same connection.
    pub fn watch_all(&self, conn: &str, tx: impl Into<Outbound>) {
        let mut all = self.all.lock().unwrap();
        let tx = tx.into();
        if tx.watches_closed() {
            return;
        }
        all.retain(|(c, _)| c != conn);
        all.push((conn.to_string(), tx));
    }

    /// End a connection's `executions.watch`: true if it had one.
    pub fn unwatch_all(&self, conn: &str) -> bool {
        let mut all = self.all.lock().unwrap();
        let before = all.len();
        all.retain(|(c, _)| c != conn);
        all.len() < before
    }

    /// The connections with an `executions.watch`.
    pub fn all_watchers(&self) -> usize {
        self.all.lock().unwrap().len()
    }

    /// Watch the work board (`work.watch`), replacing an earlier watch of the
    /// same connection. `interactive` marks a screen a person is looking at.
    pub fn watch_work(
        &self,
        conn: &str,
        tx: impl Into<Outbound>,
        scope: WorkScope,
        interactive: bool,
    ) {
        let mut w = self.work.lock().unwrap();
        let tx = tx.into();
        if tx.watches_closed() {
            return;
        }
        w.retain(|x| x.conn != conn);
        w.push(WorkWatcher {
            conn: conn.to_string(),
            tx,
            scope,
            interactive,
        });
    }

    /// End a connection's `work.watch`: true if it had one.
    pub fn unwatch_work(&self, conn: &str) -> bool {
        let mut w = self.work.lock().unwrap();
        let before = w.len();
        w.retain(|x| x.conn != conn);
        w.len() < before
    }

    /// The connections with a `work.watch`.
    pub fn work_watchers(&self) -> usize {
        self.work.lock().unwrap().len()
    }

    /// Whether a `work.watch` sees `root`: one with no roots sees every root.
    pub fn work_watched(&self, root: &str) -> bool {
        self.work
            .lock()
            .unwrap()
            .iter()
            .any(|w| w.scope.roots.as_ref().is_none_or(|r| r.contains(root)))
    }

    /// The connections with a `work.watch` that are a screen a person is
    /// looking at. Counted here and nowhere else: a connection that
    /// closes, or watches again as a background reader, is no longer one.
    pub fn interactive_watchers(&self) -> usize {
        self.work
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.interactive)
            .count()
    }

    /// Send a frame's work changes and notices: one serialized line to every
    /// connection that sees the whole board, and to a scoped connection its
    /// own, cut to its roots and scrubbed.
    pub fn publish_work(&self, out: &WorkOut, scrubber: &Scrubber) {
        if self.work.lock().unwrap().is_empty() {
            return;
        }
        let changed = Message::from(Event::WorkChanged(WorkChanged {
            position: out.position,
            at_ms: out.at_ms,
            views: out.views.clone(),
            gone: out.gone.iter().map(|(id, _)| id.clone()).collect(),
        }));
        let notices: Vec<Message> = out
            .notices
            .iter()
            .map(|n| Message::from(Event::WorkNotice(n.clone())))
            .collect();
        #[cfg(test)]
        {
            self.tapped(&changed);
            notices.iter().for_each(|m| self.tapped(m));
        }
        let whole = Note::new(&changed);
        let whole_notices: Vec<Note<'_>> = notices.iter().map(Note::new).collect();
        self.work.lock().unwrap().retain(|w| {
            if w.scope.is_whole() {
                return w.tx.notify(&whole, "work")
                    && whole_notices.iter().all(|n| w.tx.notify(n, "work"));
            }
            let views = w.scope.cut(&out.views, scrubber);
            let gone = w.scope.gone(&out.gone);
            if !views.is_empty() || !gone.is_empty() {
                let msg = Message::from(Event::WorkChanged(WorkChanged {
                    position: out.position,
                    at_ms: out.at_ms,
                    views,
                    gone,
                }));
                if !w.tx.notify(&Note::new(&msg), "work") {
                    return false;
                }
            }
            for n in out.notices.iter().filter(|n| w.scope.sees(&n.root.id)) {
                let msg = Message::from(Event::WorkNotice(w.scope.notice(n, scrubber)));
                if !w.tx.notify(&Note::new(&msg), "work") {
                    return false;
                }
            }
            true
        });
    }

    pub fn watch(&self, session: &str, conn: &str, tx: impl Into<Outbound>) {
        let mut g = self.subs.lock().unwrap();
        let tx = tx.into();
        if tx.watches_closed() {
            return;
        }
        let v = g.entry(session.to_string()).or_default();
        v.retain(|(c, _)| c != conn);
        v.push((conn.to_string(), tx));
    }

    /// A person's terminal or page has `session` open: true when it is the first.
    pub fn open(&self, session: &str, conn: &str) -> bool {
        let mut o = self.open.lock().unwrap();
        let of = o.entry(session.to_string()).or_default();
        of.insert(conn.to_string()) && of.len() == 1
    }

    /// `conn` has `session` open no more: true when it was the last.
    pub fn shut(&self, session: &str, conn: &str) -> bool {
        let mut o = self.open.lock().unwrap();
        let last = o
            .get_mut(session)
            .is_some_and(|of| of.remove(conn) && of.is_empty());
        if last {
            o.remove(session);
        }
        last
    }

    /// Whether a person has `session` open now.
    pub fn opened(&self, session: &str) -> bool {
        self.open.lock().unwrap().contains_key(session)
    }

    /// The sessions `conn` has open.
    pub fn opened_by(&self, conn: &str) -> Vec<String> {
        let o = self.open.lock().unwrap();
        o.iter()
            .filter(|(_, of)| of.contains(conn))
            .map(|(s, _)| s.clone())
            .collect()
    }

    pub fn unwatch(&self, session: &str, conn: &str) {
        if let Some(v) = self.subs.lock().unwrap().get_mut(session) {
            v.retain(|(c, _)| c != conn);
        }
    }

    /// Keep a connection's follower of a job, ending the one it had.
    pub fn follow(&self, conn: &str, id: &str, h: tokio::task::AbortHandle, tx: &Outbound) {
        let mut f = self.follows.lock().unwrap();
        if tx.watches_closed() {
            h.abort();
            return;
        }
        if let Some(old) = f.insert((conn.to_string(), id.to_string()), h) {
            old.abort();
        }
    }

    /// End a connection's follower of a job: true if it had one.
    pub fn unfollow(&self, conn: &str, id: &str) -> bool {
        let old = self
            .follows
            .lock()
            .unwrap()
            .remove(&(conn.to_string(), id.to_string()));
        old.map(|h| h.abort()).is_some()
    }

    /// A follower that ended by itself leaves the table, if it is still the
    /// one held for the job.
    pub fn followed_ended(&self, conn: &str, id: &str) {
        self.follows
            .lock()
            .unwrap()
            .remove(&(conn.to_string(), id.to_string()));
    }

    /// How many followers run, for a test.
    #[cfg(test)]
    pub fn followers(&self) -> usize {
        self.follows.lock().unwrap().len()
    }

    /// Forget a closed connection everywhere.
    pub fn drop_conn(&self, conn: &str) {
        self.follows.lock().unwrap().retain(|(c, _), h| {
            let keep = c != conn;
            if !keep {
                h.abort();
            }
            keep
        });
        let mut g = self.subs.lock().unwrap();
        for v in g.values_mut() {
            v.retain(|(c, _)| c != conn);
        }
        g.retain(|_, v| !v.is_empty());
        self.all.lock().unwrap().retain(|(c, _)| c != conn);
        self.work.lock().unwrap().retain(|w| w.conn != conn);
    }

    /// Send to the session's watchers, but not to `except` (the connection
    /// that asked for the turn, which got it directly). The push's
    /// notifications go to the all-session watchers too, once each.
    pub fn publish(&self, session: &str, msg: &Message, except: Option<&str>) {
        self.deliver(session, &Note::new(msg), except);
    }

    /// `publish`, of a note the caller may already have queued (a turn's
    /// sink, to its requester): every queue shares its one line.
    fn deliver(&self, session: &str, note: &Note<'_>, except: Option<&str>) {
        #[cfg(test)]
        self.tapped(note.message());
        let mut g = self.subs.lock().unwrap();
        let mut sent = HashSet::new();
        let stream = format!("session:{session}");
        if let Some(v) = g.get_mut(session) {
            v.retain(|(c, tx)| {
                if Some(c.as_str()) == except {
                    return true;
                }
                sent.insert(c.clone());
                tx.notify(note, &stream)
            });
        }
        if wide(note.message()) {
            self.all.lock().unwrap().retain(|(c, tx)| {
                if Some(c.as_str()) == except || sent.contains(c) {
                    return true;
                }
                tx.notify(note, "executions")
            });
        }
    }

    /// Send to every connection that watches a session, once each: news that
    /// holds for every session, such as a tightening (theseus-sgh). A wide
    /// message goes to the all-session watchers too, once to a connection
    /// that is both: the cockpit watches no session, and a Policy page that
    /// heard no tightening made elsewhere kept reading the old posture
    /// (theseus-n9wa).
    pub fn publish_all(&self, msg: &Message) {
        #[cfg(test)]
        self.tapped(msg);
        let note = Note::new(msg);
        let mut g = self.subs.lock().unwrap();
        let mut sent = std::collections::HashSet::new();
        for v in g.values_mut() {
            v.retain(|(c, tx)| !sent.insert(c.clone()) || tx.notify(&note, "policy"));
        }
        if wide(msg) {
            self.all
                .lock()
                .unwrap()
                .retain(|(c, tx)| sent.contains(c) || tx.notify(&note, "executions"));
        }
    }

    /// Send to the connections that watch every session (`executions.watch`)
    /// and to no one else: news for a surface's overview, such as the self
    /// switch's move (theseus-pw1q.19). `msg` must be a wide one.
    pub fn publish_watchers(&self, msg: &Message) {
        debug_assert!(wide(msg), "a message for the overview watchers is wide");
        self.deliver("", &Note::new(msg), None);
    }

    /// How many connections watch every session (`executions.watch`).
    pub fn watching_all(&self) -> usize {
        self.all.lock().unwrap().len()
    }

    pub fn watchers(&self, session: &str) -> usize {
        self.subs
            .lock()
            .unwrap()
            .get(session)
            .map(Vec::len)
            .unwrap_or(0)
    }

    #[cfg(test)]
    fn tapped(&self, msg: &Message) {
        if let Some(tx) = &*self.tap.lock().unwrap() {
            let _ = tx.send(msg.clone());
        }
    }
}

/// Where a turn's notifications go: the requesting connection, if any, and the bus.
#[derive(Clone)]
pub struct EventSink {
    pub direct: Option<(String, Outbound)>,
    pub bus: Arc<SessionBus>,
    pub session_id: String,
    /// The code of the surface the requester wrote from
    /// (`surface::code_of`), which the turn's input node records.
    pub surface: Option<String>,
    /// The input came from the owner, in a private place, and not from a
    /// job (`Core::owner_input`): a task takes it as a steer
    /// (theseus-slmj1).
    pub owner: bool,
    /// The input is an MCP prompt the owner chose himself (`Core::owner_prompt`;
    /// issue 76): its turn's input is his, though the words are the server's.
    pub owner_prompt: bool,
    /// The agent's process behind the connection the input came from, when
    /// there is one (`peer_proc`): what an agent typed is not the owner's own
    /// word for an act that is the owner's alone (`mcp.attach`, issue 22).
    pub agent: Option<String>,
    /// This submission's owner's mark (issue 44): made where its live proof
    /// is, and written beside the node it becomes, never matched by text.
    pub arrival: Option<Box<crate::exchange::OwnerMark>>,
    /// The ids of the surface's messages this submission is made of
    /// (`crate::taken`), marked as taken in the frame of the node it becomes.
    pub messages: Vec<String>,
    /// What this submission is answered with while a turn that runs works on
    /// (`crate::at_once`), if it finds one.
    pub at_once: Arc<crate::at_once::AtOnce>,
}

impl EventSink {
    pub fn new(bus: Arc<SessionBus>, session_id: &str, direct: Option<(String, Outbound)>) -> Self {
        Self {
            direct,
            bus,
            session_id: session_id.to_string(),
            surface: None,
            owner: false,
            owner_prompt: false,
            agent: None,
            arrival: None,
            messages: Vec::new(),
            at_once: Arc::default(),
        }
    }

    /// The sink of a submission made of the surface's `messages`.
    pub fn with_messages(mut self, messages: Vec<String>) -> Self {
        self.messages = messages;
        self
    }

    /// The sink of a submission whose mark is `arrival`.
    pub fn with_arrival(mut self, arrival: Option<crate::exchange::OwnerMark>) -> Self {
        self.arrival = arrival.map(Box::new);
        self
    }

    /// The sink of the owner's own input (theseus-slmj1).
    pub fn from_owner(mut self, owner: bool) -> Self {
        self.owner = owner;
        self
    }

    /// The sink of an MCP prompt the owner chose himself (issue 76).
    pub fn from_owner_prompt(mut self, yes: bool) -> Self {
        self.owner_prompt = yes;
        self
    }

    /// The sink of an input that came through an agent's process.
    pub fn from_agent(mut self, agent: Option<String>) -> Self {
        self.agent = agent;
        self
    }

    /// The sink of a requester who wrote from `surface`.
    pub fn from_surface(mut self, surface: Option<String>) -> Self {
        self.surface = surface;
        self
    }

    /// To the requester and every watcher, as one line serialized once.
    pub fn send(&self, e: Event) {
        let m = Message::from(e);
        let note = Note::new(&m);
        if let Some((_, tx)) = &self.direct {
            tx.notify(&note, &format!("session:{}", self.session_id));
        }
        self.bus.deliver(
            &self.session_id,
            &note,
            self.direct.as_ref().map(|(c, _)| c.as_str()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    /// Force both sides of cleanup without a scheduler race. Late watch
    /// requests retain the closed queue, not a reusable connection label.
    #[tokio::test]
    async fn closed_connections_cannot_register_after_cleanup() {
        let bus = SessionBus::default();
        let (tx, _rx) = crate::outbound::channel(Arc::default());
        bus.watch("session", "conn", tx.clone());
        bus.watch_all("conn", tx.clone());
        bus.watch_work("conn", tx.clone(), WorkScope::default(), true);
        tx.stop_watching();
        bus.drop_conn("conn");
        bus.watch("session", "conn", tx.clone());
        bus.watch_all("conn", tx.clone());
        bus.watch_work("conn", tx.clone(), WorkScope::default(), true);
        assert_eq!(bus.watchers("session"), 0);
        assert_eq!(bus.all_watchers(), 0);
        assert_eq!(bus.work_watchers(), 0);
        let h = tokio::spawn(std::future::pending::<()>());
        bus.follow("conn", "job", h.abort_handle(), &tx);
        assert_eq!(bus.followers(), 0);
        assert!(h.await.unwrap_err().is_cancelled());
        assert!(
            tx.respond(Message::Response(theseus_protocol::Response::ok(
                theseus_protocol::Id::Num(1),
                true
            ))),
            "EOF still permits an accepted act's answer"
        );
    }

    #[test]
    fn publish_reaches_watchers_but_not_the_requester_twice_and_prunes_closed() {
        let bus = Arc::new(SessionBus::default());
        let (tx_a, mut rx_a) = unbounded_channel();
        let (tx_b, mut rx_b) = unbounded_channel();
        let (tx_c, rx_c) = unbounded_channel();
        bus.watch("s", "a", tx_a.clone());
        bus.watch("s", "b", tx_b);
        bus.watch("s", "c", tx_c);
        drop(rx_c);
        let sink = EventSink::new(bus.clone(), "s", Some(("a".into(), tx_a.into())));
        sink.send(Event::NodeWritten(Default::default()));
        assert!(rx_a.try_recv().is_ok(), "direct delivery");
        assert!(rx_a.try_recv().is_err(), "not again through the bus");
        assert!(rx_b.try_recv().is_ok());
        assert_eq!(bus.watchers("s"), 2, "closed watcher pruned");
        bus.drop_conn("b");
        assert_eq!(bus.watchers("s"), 1);
    }

    /// News for every session reaches each watching connection once, however
    /// many sessions it watches.
    #[test]
    fn publish_all_reaches_each_connection_once() {
        let bus = SessionBus::default();
        let (tx_a, mut rx_a) = unbounded_channel();
        let (tx_b, mut rx_b) = unbounded_channel();
        bus.watch("s1", "a", tx_a.clone());
        bus.watch("s2", "a", tx_a);
        bus.watch("s2", "b", tx_b);
        bus.publish_all(&Message::from(Event::NodeWritten(Default::default())));
        assert!(rx_a.try_recv().is_ok());
        assert!(
            rx_a.try_recv().is_err(),
            "once, though it watches two sessions"
        );
        assert!(rx_b.try_recv().is_ok());
    }

    /// A tightening, which holds for every session, reaches the all-session
    /// watchers too, once to a connection that is both; news that is not wide
    /// stays with the session watchers.
    #[test]
    fn a_tightening_reaches_the_all_session_watchers_once() {
        use theseus_protocol::TightenResult;
        let bus = SessionBus::default();
        let (tx_a, mut rx_a) = unbounded_channel();
        let (tx_b, mut rx_b) = unbounded_channel();
        bus.watch("s", "a", tx_a.clone());
        bus.watch_all("a", tx_a);
        bus.watch_all("b", tx_b);
        bus.publish_all(&Message::from(Event::PolicyTightened(TightenResult {
            tool: "proc.run".into(),
            ..Default::default()
        })));
        let tools = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Message>| {
            std::iter::from_fn(|| rx.try_recv().ok())
                .filter_map(|m| match m {
                    Message::Notification(n) if n.method == notify::POLICY_TIGHTENED => {
                        Some(n.params["tool"].as_str().unwrap_or_default().to_string())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(tools(&mut rx_a), ["proc.run"], "once, though it is both");
        assert_eq!(tools(&mut rx_b), ["proc.run"], "an all-session watcher");
        bus.publish_all(&Message::from(Event::NodeWritten(Default::default())));
        assert!(rx_b.try_recv().is_err(), "news that is not wide stays put");
    }

    /// The push's notifications reach the session's watchers and every
    /// all-session watcher, once to a connection that is both, and never the
    /// requester twice; anything else stays with the session's watchers.
    #[test]
    fn the_push_reaches_all_session_watchers_once() {
        use theseus_protocol::{ConfirmResolved, ExecutionView};
        let bus = SessionBus::default();
        let (tx_a, mut rx_a) = unbounded_channel();
        let (tx_b, mut rx_b) = unbounded_channel();
        let (tx_c, mut rx_c) = unbounded_channel();
        bus.watch("s", "a", tx_a.clone());
        bus.watch_all("a", tx_a);
        bus.watch_all("b", tx_b.clone());
        bus.watch_all("b", tx_b);
        bus.watch_all("c", tx_c);
        assert_eq!(bus.all_watchers(), 3, "a second watch replaces the first");
        let view: ExecutionView = serde_json::from_value(serde_json::json!({
            "execution_id": "exe_1", "session_id": "s", "kind": "task", "state": "running",
            "attention": {"level": "working", "label": "turn 1", "since_ms": 0}
        }))
        .unwrap();
        bus.publish(
            "s",
            &Message::from(Event::ExecutionChanged(view)),
            Some("c"),
        );
        let count = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Message>| {
            std::iter::from_fn(|| rx.try_recv().ok()).count()
        };
        assert_eq!(count(&mut rx_a), 1, "once, though it is both");
        assert_eq!(count(&mut rx_b), 1);
        assert_eq!(count(&mut rx_c), 0, "the requester got it directly");
        bus.publish(
            "s2",
            &Message::from(Event::ConfirmResolved(ConfirmResolved::default())),
            None,
        );
        assert_eq!((count(&mut rx_a), count(&mut rx_b)), (1, 1));
        bus.publish(
            "s",
            &Message::from(Event::NodeWritten(Default::default())),
            None,
        );
        assert_eq!(
            (count(&mut rx_a), count(&mut rx_b)),
            (1, 0),
            "a node is the session's"
        );
        assert!(bus.unwatch_all("b") && !bus.unwatch_all("b"));
        bus.drop_conn("a");
        assert_eq!(bus.all_watchers(), 1);
    }
}
