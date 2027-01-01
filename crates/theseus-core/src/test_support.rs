//! What the core's tests share: a scripted turn on a test core, the ledger's
//! rows of a kind (each helper named for the window it reads), a poll, and the
//! stand-in `theseus` that every test core's jobs find first (`stub_cli`).

pub(crate) mod people_rows;
pub(crate) mod stub_cli;

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_protocol::{SessionKind, TurnSubmitResult};
use theseus_store::{kinds, NewRecord};

use crate::bus::EventSink;
use crate::ledger::LedgerRow;
use crate::session::SessionRecord;
use crate::turn::TurnRequest;
use crate::Core;

/// The template's `sonnet` profile, and so its live one, on Sonnet 5.5: for a test of what that model does and the
/// current one does not, thinking that can be turned off (`Catalog::thinking_off`).
pub(crate) fn on_sonnet_5_5(c: &mut crate::Config) {
    c.model.model = "claude-sonnet-5-5".into();
    c.set_profile_model("sonnet", "claude-sonnet-5-5");
}

/// `sid`'s record holds a `flag` label, as a build before 316 left one on a conversation. Nothing asks for it.
pub(crate) fn label_session(core: &Core, sid: &str, flag: crate::content::Flag) {
    let mut f = crate::content::ContentFlags::default();
    f.raise(crate::content::deterministic::label(
        flag,
        "nod_test",
        crate::content::ItemKind::ToolResult,
        "google.call".into(),
        1,
    ));
    core.store
        .update_session(sid, |rec| {
            rec.data = Some(Box::new(f));
            Ok(vec![])
        })
        .unwrap();
}

/// The labels that stand on the items of `sid`, in the transcript's order: the item, the flag and its source.
pub(crate) fn item_flags(core: &Core, sid: &str) -> Vec<(String, String, String)> {
    let items = crate::item_labels::labelled_in(&core.store, sid).unwrap();
    (items.into_iter())
        .flat_map(|i| {
            let node = i.node;
            (i.flags.into_iter())
                .filter(|f| f.removed.is_none())
                .map(move |f| (node.clone(), f.flag, f.source))
        })
        .collect()
}

pub(crate) async fn turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    // The owner typed it in person, as `turn.submit` marks it (issue 44).
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    let sink = EventSink::new(core.bus.clone(), sid, None).with_arrival(Some(mark));
    core.runner
        .run(TurnRequest {
            prompt: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

/// The owner's turn, in `session` or a new one.
pub(crate) async fn turn_in(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
) -> TurnSubmitResult {
    turn_from(core, session, input, true).await
}

/// A turn that is not shown to be the owner's: its commands run under the mask.
pub(crate) async fn masked_turn_in(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
) -> TurnSubmitResult {
    turn_from(core, session, input, false).await
}

async fn turn_from(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    his: bool,
) -> TurnSubmitResult {
    let rec = match session {
        Some(id) => core
            .store
            .get_session::<SessionRecord>(id)
            .unwrap()
            .unwrap(),
        None => {
            let r = SessionRecord::new(SessionKind::Conversation, None);
            core.store.put_session(&r.session_id, &r).unwrap();
            r
        }
    };
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    // The owner typed it in person, as `turn.submit` marks it (issue 44).
    let mark = his.then(|| crate::view_gate::test_mark(&core.runner, &rec.session_id, true));
    let sink = EventSink::new(core.bus.clone(), &rec.session_id, None).with_arrival(mark);
    core.runner
        .run(TurnRequest {
            prompt: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

pub(crate) async fn try_turn(
    core: &Arc<Core>,
    sid: &str,
    input: &str,
) -> anyhow::Result<TurnSubmitResult> {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None)?;
    let sink = EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
}

pub(crate) fn rows(core: &Core, kind: &str) -> Vec<Value> {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(10_000)
        .unwrap()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .map(|r| r.data)
        .collect()
}

pub(crate) fn ledger_rows_2k(core: &Core, kind: &str) -> Vec<LedgerRow> {
    core.store
        .ledger_tail::<LedgerRow>(2000)
        .unwrap()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .collect()
}

pub(crate) fn rows_100k(core: &Core, kind: &str) -> Vec<Value> {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .filter(|(_, r)| r.is_kind(kind))
        .map(|(_, r)| r.data)
        .collect()
}

pub(crate) fn ledger_rows_100k(core: &Core, kind: &str) -> Vec<LedgerRow> {
    core.store
        .ledger_tail::<LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .collect()
}

/// The ledger rows of `kind` in the session, oldest first.
pub(crate) fn session_rows_1k(core: &Core, sid: &str, kind: &str) -> Vec<Value> {
    let rows: Vec<(u64, crate::ledger::LedgerRow)> = core.store.ledger_tail(1000).unwrap();
    rows.into_iter()
        .filter(|(_, r)| r.kind == kind && r.session_id.as_deref() == Some(sid))
        .map(|(_, r)| r.data)
        .collect()
}

/// The session's rows of `kind`, scoped to its recalls.
pub(crate) fn recall_rows(core: &Core, sid: &str, kind: &str) -> Vec<LedgerRow> {
    core.store
        .scope_after(&crate::fact::recall::scope(sid), 0)
        .unwrap()
        .iter()
        .map(|r| r.decode::<LedgerRow>().unwrap())
        .filter(|r| r.kind == kind)
        .collect()
}

/// The ledger rows of `kind`, oldest first.
pub(crate) fn rows_2k(core: &Core, kind: &str) -> Vec<Value> {
    let rows: Vec<(u64, crate::ledger::LedgerRow)> = core.store.ledger_tail(2000).unwrap();
    rows.into_iter()
        .filter(|(_, r)| r.kind == kind)
        .map(|(_, r)| r.data)
        .collect()
}

pub(crate) fn ledger_rows_5k(core: &Core, kind: &str) -> Vec<crate::ledger::LedgerRow> {
    let rows: Vec<(u64, crate::ledger::LedgerRow)> = core.store.ledger_tail(5000).unwrap();
    rows.into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .collect()
}

pub(crate) async fn until_within(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(
            t0.elapsed() < Duration::from_secs(secs),
            "no {what} in {secs} s"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Until `f` holds, with no clock: for a wait on the very event the next line reads, where a
/// slow host and a lost event differ only in how long it takes. A hang ends at nextest's
/// `slow-timeout` kill (`.config/nextest.toml`), never by a deadline of the test's own. A line
/// every 30 s of wall time says what is awaited, so a hang names itself in nextest's captured
/// output.
pub(crate) async fn until_event(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    let mut said = 0;
    while !f() {
        if t0.elapsed() >= Duration::from_secs(30 * (said + 1)) {
            said += 1;
            eprintln!("waiting for {what} ({} s)", t0.elapsed().as_secs());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "no {what} in 20 s");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) async fn until_within_10ms(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(
            t0.elapsed() < Duration::from_secs(secs),
            "no {what} in {secs} s"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Until the push board has applied every frame committed so far (theseus-fpvn8).
/// The board applies frames on a thread of its own, in the order their commits
/// returned, so a turn's return does not say its frames are on the board. One
/// more frame is committed, the session's own record unchanged, and the board's
/// feed waited on until it reaches that frame's position: frames queue in commit
/// order, so every frame committed before it is applied by then. The push must
/// be seeded, so that it watches.
pub(crate) async fn board_caught_up(core: &Arc<Core>, session_id: &str) {
    let rec: SessionRecord = core.store.get_session(session_id).unwrap().unwrap();
    let at = core
        .store
        .append(&[NewRecord::json(kinds::SESSION, Some(session_id), &rec).unwrap()])
        .unwrap()
        .into_iter()
        .max()
        .unwrap();
    let mut feed = core.push.feed();
    tokio::time::timeout(Duration::from_secs(20), feed.wait_for(|p| *p >= at))
        .await
        .expect("the board caught up within 20 s")
        .expect("the board's feed is open");
}

/// The owner at their own terminal: who the owner's acts are judged for.
pub(crate) fn owner_cli() -> crate::approval::Answerer {
    crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// A person in a shared channel nobody bound as private.
pub(crate) fn stranger() -> crate::approval::Answerer {
    crate::approval::Answerer {
        label: "discord:777".into(),
        surface: crate::approval::Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "777".into(),
            channel_id: "9001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    }
}

/// One hour, in milliseconds.
const HOUR_MS: u64 = 3_600_000;

/// What `pin_mid_period` holds: the process's clock on the time it moved it to, until this drops.
pub(crate) struct ClockPin;

impl Drop for ClockPin {
    fn drop(&mut self) {
        theseus_protocol::time::reset_clock();
    }
}

/// The test clock of a test whose answer is the hour's or the local day's (theseus-4vsrz): the clock moved to the middle
/// of a UTC hour near noon of today's local day, and running on from there. A test is seconds long, so it crosses neither
/// the hour's turn (half an hour off) nor midnight (eleven hours off), however near either the real clock is: a gate that
/// began at 23:41 and walked through midnight failed the day's tests, and one that ran across the hour failed the hour's.
/// It keeps the real local day, so the day a row is stamped in is the one the test reads. Held for the test
/// (`let _clock = pin_mid_period();`, first, before anything is stamped), and the process's, as `move_clock_to` says.
pub(crate) fn pin_mid_period() -> ClockPin {
    theseus_protocol::time::reset_clock();
    let noon = crate::learning::local_midnight(theseus_protocol::now_unix_ms()) + 12 * HOUR_MS;
    theseus_protocol::time::move_clock_to(noon - noon % HOUR_MS + HOUR_MS / 2);
    ClockPin
}

/// History from before the exchange ledger (issue 44), which no turn can make now: the session's nodes stay,
/// and every ledger record its turns wrote goes (each message's mark, each turn's exchange and touches), as
/// a store from before the ledger holds them.
pub(crate) fn before_the_ledger(store: &crate::store::Store, session: &str) {
    use crate::exchange::{EXCHANGE_PREFIX, SAID_PREFIX, SEP, TOUCH_PREFIX};
    use theseus_store::Store as _;
    let nodes = store.transcript(session).unwrap();
    let turns: std::collections::HashSet<String> = (nodes.iter())
        .filter_map(|(_, n)| n.turn_id.clone())
        .collect();
    let mut keys: Vec<String> = nodes
        .iter()
        .map(|(_, n)| format!("{SAID_PREFIX}{}", n.id))
        .chain(turns.iter().map(|t| format!("{EXCHANGE_PREFIX}{t}")))
        .collect();
    let touches = store.inner().latest_with_prefix(kinds::META, TOUCH_PREFIX);
    keys.extend(
        (touches.unwrap().into_iter())
            .filter_map(|r| r.key)
            .filter(|k| k.rsplit(SEP).next().is_some_and(|t| turns.contains(t))),
    );
    let present: Vec<String> = keys
        .into_iter()
        .filter(|k| store.get_meta::<Value>(k).ok().flatten().is_some())
        .collect();
    store.delete_meta_keys(&present).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_sits_mid_hour_on_todays_local_day_and_runs_on_from_there() {
        let before = theseus_protocol::now_unix_ms();
        let pin = pin_mid_period();
        let at = theseus_protocol::now_unix_ms();
        let after = theseus_protocol::now_unix_ms();
        let day = crate::learning::local_midnight(at);
        assert!(
            (HOUR_MS / 2..HOUR_MS / 2 + 5_000).contains(&(at % HOUR_MS)),
            "{} ms into the hour",
            at % HOUR_MS
        );
        assert!(
            [before, after]
                .map(crate::learning::local_midnight)
                .contains(&day),
            "the pin keeps the real local day"
        );
        assert!(
            (10 * HOUR_MS..14 * HOUR_MS).contains(&(at - day)),
            "{} h into the day",
            (at - day) / HOUR_MS
        );
        assert!(after >= at, "and the clock runs on");
        drop(pin);
        assert!(
            theseus_protocol::now_unix_ms().abs_diff(before) < 5_000,
            "a dropped pin gives the wall clock back"
        );
    }
}

/// A tracing writer that keeps what was written while [`Log::capture`] ran, on this thread.
#[derive(Clone, Default)]
pub(crate) struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

impl Log {
    /// `f`, with every tracing line written on this thread kept.
    pub(crate) fn capture<T>(&self, f: impl FnOnce() -> T) -> T {
        let sub = tracing_subscriber::fmt()
            .with_writer(self.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(sub, f)
    }

    /// What was kept.
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Log;
    fn make_writer(&'a self) -> Log {
        self.clone()
    }
}

/// A judge that reads a turn's last message for a test (issue 174): the first of `rules` (words, a question, a
/// probability) whose words the state holds answers that question; any other question leans nowhere.
pub(crate) fn jev_reads(rules: &[(&str, &str, f64)]) -> theseus_judge::fake::FakeJev {
    let jev = theseus_judge::fake::FakeJev::start().unwrap();
    for (words, question, p) in rules {
        let answer = theseus_judge::fake::Scripted::Noul(*p);
        jev.script_when(words, None, question, answer);
    }
    jev
}

/// `c` with the judge on against `jev`, the packs a stop and a stall ask judging alone.
pub(crate) fn judged_by(c: &mut crate::Config, jev: &theseus_judge::fake::FakeJev) {
    c.judge.enabled = true;
    c.judge.api_base = jev.base();
    c.judge.connect_secs = 5;
    c.judge.total_secs = 30;
    for p in crate::judge::WIRED {
        if ![crate::judge::LOOP_PACK, crate::judge::stuck::PACK].contains(p) {
            c.judge.packs.insert((*p).into(), crate::tests_judge::off());
        }
    }
}

/// The owner's made-up Discord id.
pub(crate) const OWNERS_ID: u64 = 800_000_000_000_000_077;

/// A stand-in for Jev on what may be public: whatever holds the owner's made-up id, or a made-up friend's address, reveals where
/// somebody is; anything else is clear. A test of the question itself takes it away again (`JudgeService::private_with`).
pub(crate) fn private_by_id(core: &crate::rpc::Core) {
    use crate::judge::private::Said;
    let his = OWNERS_ID.to_string();
    let judge = move |i: &theseus_judge::builders::PrivateInput| {
        let private = |t: &str| t.contains(&his) || t.contains("wren@harbour.org");
        Ok(match i.leaving.iter().any(|p| private(&p.text)) {
            true => Said::Private("whereabouts".into()),
            false => Said::Clear,
        })
    };
    core.runner
        .judge
        .private_with(Some(std::sync::Arc::new(judge)));
}

/// `core`'s ladder read, and its stops waiting for the stand-in judge however slow the host is.
pub(crate) fn patient(core: &crate::rpc::Core) {
    crate::tests_judge::warm(core);
    let _ = core
        .runner
        .judge
        .stop_wait
        .set(std::time::Duration::from_secs(25));
}

/// A task's session in progress, opened by the conversation `parent` for `principal`: its session and its record's id.
pub(crate) fn worker_of(
    core: &crate::rpc::Core,
    parent: &str,
    principal: &str,
) -> (String, String) {
    use crate::task_graph as graph;
    let mut rec = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent.into(),
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    let sid = rec.session_id.clone();
    core.store.put_session(&sid, &rec).unwrap();
    let task = graph::NewTask {
        id: graph::of_session(&sid),
        title: "Tidy the harbour notes",
        objective: "Tidy the harbour notes.".into(),
        acceptance: vec![],
        parent: None,
        deps: vec![],
        session: Some(sid.clone()),
        origin: graph::TaskOrigin {
            session: parent.into(),
            principal: principal.into(),
            ..Default::default()
        },
        state: theseus_protocol::tasks::TaskState::InProgress,
    }
    .build(theseus_protocol::now_unix_ms());
    core.store.append(&[graph::record(&task).unwrap()]).unwrap();
    (sid, task.id)
}

/// A copy of the directory `from` at `to`, every file and directory under it,
/// in this process: a `cp` would be a child process, which this crate starts
/// only through `children::spawn` (`tests_children_complete`).
pub(crate) fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_tree(&entry.path(), &target),
            false => {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
}
