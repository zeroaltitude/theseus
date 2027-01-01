//! One function per `theseus` subcommand (theseus-0g4, finding 11). Each
//! makes its requests and prints the answer: as the daemon sent it under
//! `--json`, and as lines otherwise (`output`). `run` in `main.rs` only
//! matches; what the lines say is the library's `render`, and `print.rs`
//! writes them.

use std::io::{self, Write};

use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use theseus_client::render::{self, Frame};
use theseus_client::{outcome, resolve, CallError, Conn};
use theseus_protocol::judge::{JudgeGetParams, JudgeGetResult, JudgeListParams, JudgeListResult};
use theseus_protocol::ops::{
    PinnedSession, ProfilePinsResult, ProfileUnpinParams, ProfileUnpinResult,
};
use theseus_protocol::{
    method, notify, CatalogListResult, ConfirmListResult, Event, HealthResult, LedgerTailParams,
    LedgerTailResult, Message, ProfileListResult, ProfileReleaseResult, ProfileUseParams,
    SessionHistoryParams, SessionHistoryResult, SessionListParams, SessionListResult,
    SessionOpenParams, ToolListResult, TurnSubmitParams, TurnSubmitResult,
};

use crate::pages::PageArgs;
use crate::print::{self, Mode, Printer};
use crate::same_build::{command_line, Mine};
use crate::{AskArgs, AwsCmd, IndexCmd, JudgeCmd, MemoryCmd, PolicyCmd, ProfileCmd, SessionsCmd};

/// The nodes `theseus history` reads without `-n`, the newest of them: the
/// daemon's own page past a cursor (theseus-7bee).
const HISTORY_PAGE: usize = 200;

/// `session.list`'s params for the newest session alone.
pub(crate) const NEWEST: SessionListParams = SessionListParams {
    ids: None,
    n: Some(1),
    before: None,
    state: None,
    dir: None,
    with_text: false,
    shelves: None,
};

/// The answer as the daemon sent it under `--json`; else `lines`, given it
/// decoded.
pub(crate) fn output<T: DeserializeOwned>(
    json: bool,
    v: Value,
    lines: impl FnOnce(T) -> Result<()>,
) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string(&v)?);
        return Ok(());
    }
    lines(serde_json::from_value(v)?)
}

/// `theseus ask`: one turn, streamed (theseus-9g2 for `--attach`). A turn
/// the model did not end returns how it ended as an `outcome::Ended`, which
/// the process's exit code says (theseus-n88g.2). `spawned`: the daemon is
/// this process's own (`--spawn`), so a signal stops the turn
/// (`submit_stoppable`).
pub async fn ask(
    conn: &mut Conn,
    json: bool,
    no_stream: bool,
    a: AskArgs,
    spawned: bool,
) -> Result<()> {
    let attachments = a
        .attach
        .iter()
        .map(|p| theseus_client::attach::attachment_for(p))
        .collect::<Result<Vec<_>>>()?;
    let prompt = match a.prompt.as_deref() {
        None | Some("-") => read_stdin_prompt()?,
        Some(p) => p.to_string(),
    };
    // A thread named by `--thread` or by the shell (`THESEUS_THREAD`) is ignored: threads are
    // gone (2026-11-22), and the turn runs here. The one line says so.
    let thread = a.thread.or_else(|| {
        a.session
            .is_none()
            .then(theseus_client::current::from_env)
            .flatten()
    });
    if thread.is_some() {
        eprintln!("{THREADS_GONE}");
    }
    let dir = ask_dir(a.dir.as_deref(), a.session.is_some())?;
    let params = serde_json::to_value(TurnSubmitParams {
        surface: None,
        dir,
        carried: false,
        prompt: None,
        session_id: a.session,
        input: prompt,
        profile: a.profile,
        provider: a.provider,
        model: a.model,
        author: None,
        attachments,
        reply_to: None,
        // Inside a job, its session (theseus-b5cl).
        opened_from: theseus_client::client::job_session(),
        thread: None,
        speaking: None,
        in_reply_to: None,
        route_at_ms: a.route_at_ms,
        deadline_secs: a.deadline,
        via: Some("ask".into()),
        messages: vec![],
    })?;
    let follow_for = spawned.then_some(a.follow_for);
    let shown = (a.thinking, a.trace, a.planning);
    stream_turn(conn, json, no_stream, params, shown, spawned, follow_for).await
}

/// What `ask` says when it was given a thread: it is ignored, and the turn runs here.
pub(crate) const THREADS_GONE: &str = "threads are gone; this ran here";

/// The directory `ask` sends (theseus-aab7): `--dir`, made absolute, else
/// this process's own when it starts a session; a session it continues
/// keeps its own.
fn ask_dir(dir: Option<&std::path::Path>, continues: bool) -> Result<Option<String>> {
    let dir = match dir {
        Some(d) => std::path::absolute(d)?,
        None if continues => return Ok(None),
        None => std::env::current_dir()?,
    };
    Ok(Some(dir.display().to_string()))
}

/// Which thread a turn ran in, with a way to move it when the router was
/// unsure (theseus-rha2); nothing when its place had no threads to choose from.
fn ran_in(r: &theseus_protocol::TurnSubmitResult) {
    if let Some(t) = r.thread.as_ref().and_then(|t| t.words()) {
        eprintln!("{t}");
    }
}

/// One `turn.submit`, streamed as `ask` prints it: the reply as it comes (or
/// as JSON, or quiet), the status line, the trace, and the exit code that
/// says how the turn ended. `theseus prompt` shares it.
pub(crate) async fn stream_turn(
    conn: &mut Conn,
    json: bool,
    no_stream: bool,
    params: Value,
    (thinking, trace, planning): (bool, bool, bool),
    spawned: bool,
    follow_for: Option<std::time::Duration>,
) -> Result<()> {
    let stream = !no_stream && !json;
    let dir = params
        .get("dir")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mode = match (json, stream) {
        (true, _) => Mode::Json,
        (false, true) => Mode::Text,
        (false, false) => Mode::Quiet,
    };
    let mut printer = Printer::new(mode, thinking)
        .reporting(true)
        .planning(planning);
    if stream {
        printer.mark_cites();
    }
    let mut signalled = false;
    // Under --spawn, one listener for the turn and its follow, so no signal
    // falls between them.
    let mut signals = spawned.then(crate::follow::Signals::new).transpose()?;
    let call = match signals.as_mut() {
        Some(sig) => submit_stoppable(conn, params, &mut printer, sig, &mut signalled).await,
        None => {
            conn.call(method::TURN_SUBMIT, params, |m, p| printer.on(m, p))
                .await
        }
    };
    printer.call_returned(&call);
    let result = match call {
        Ok(v) => v,
        Err(err) => {
            if trace {
                failure_trace(&err);
            }
            return Err(err);
        }
    };
    let r: TurnSubmitResult = serde_json::from_value(result.clone())?;
    // Started outside the workspace roots: said once (theseus-aab7).
    if let (Some(roots), Some(dir), false) = (&r.outside_roots, &dir, json) {
        eprintln!("{}", render::session_dir::outside_line(dir, roots));
    }
    // What the turn left for later, under `--spawn` (theseus-mqxk).
    let modes = (json, stream);
    let first = (result, r);
    let (result, r, error) = crate::follow::after(
        conn,
        &mut printer,
        follow_for,
        first,
        modes,
        (signals.as_mut(), signalled),
    )
    .await?;
    if json {
        println!("{}", serde_json::to_string(&result)?);
    } else {
        if stream {
            printer.footnotes(&r.cites);
        } else {
            let (text, order) = render::cite::mark(r.reply(), &r.cites);
            print::reply(&mut io::stdout(), &text)?;
            print::lines(&mut io::stdout(), &render::cite::footnotes(&order))?;
        }
        // A refusal's fallback and a nudge say so in lines of their own
        // (theseus-7gir.18, theseus-fh0u).
        for line in r.harness_lines() {
            eprintln!("{line}");
        }
        crate::print::footer(&render::status_line(&r));
        ran_in(&r);
    }
    if let (Some(corr), false) = (&r.awaiting_confirm, json) {
        eprintln!(
            "[parked: waiting for your answer on {corr} · `theseus answer {corr} approve` or `decline`; the turn resumes on its own]"
        );
    }
    if trace && !json {
        if let Some(t) = &r.trace {
            eprintln!("--- trace ({} total)", render::fmt_us(t.duration_us()));
            print::lines(
                &mut io::stderr(),
                &render::span_lines(t, 0, &Frame::turn(t)),
            )?;
        }
    }
    if let Some(e) = error {
        return Err(e);
    }
    match outcome::TurnEnd::of(&r) {
        outcome::TurnEnd::Done => Ok(()),
        end => Err(outcome::Ended {
            end,
            stop_reason: r.stop_reason,
        }
        .into()),
    }
}

/// `turn.submit` under `--spawn`, whose daemon ends with this process
/// (theseus-n88g.2): the first SIGINT or SIGTERM stops the turn as `/stop`
/// does (`execution.stop`, once `turn.started` has named its execution). The
/// turn then ends `stopped`, with what it spent, and nothing is left for the
/// store's next open to resume. A second signal ends the run at once
/// (`outcome::Signalled`); the daemon still gets its clean stop after.
/// `signalled` says a first signal came, which the follow reads.
async fn submit_stoppable(
    conn: &mut Conn,
    params: Value,
    printer: &mut Printer,
    signals: &mut crate::follow::Signals,
    signalled: &mut bool,
) -> Result<Value> {
    let id = conn.send(method::TURN_SUBMIT, params).await?;
    let mut execution: Option<String> = None;
    // The signal that asked for the stop, and whether it was sent.
    let mut stop: Option<(i32, bool)> = None;
    loop {
        let signal = tokio::select! {
            msg = conn.next() => {
                match msg? {
                    None => return Err(anyhow!("connection closed before response")),
                    Some(Message::Response(r)) if r.id == id => {
                        return theseus_client::client::answer(r);
                    }
                    Some(Message::Notification(n)) => {
                        if n.method == notify::TURN_STARTED && execution.is_none() {
                            execution = n.params["execution_id"].as_str().map(str::to_string);
                        }
                        printer.on(&n.method, &n.params);
                    }
                    Some(_) => {}
                }
                None
            }
            s = signals.recv() => Some(s),
        };
        if let Some(s) = signal {
            if stop.is_some() {
                return Err(outcome::Signalled { signal: s }.into());
            }
            eprintln!(
                "theseus: {}: stopping the turn; a second signal ends the run at once",
                outcome::signal_name(s)
            );
            stop = Some((s, false));
            *signalled = true;
        }
        if let (Some((s, false)), Some(exec)) = (stop, &execution) {
            let author = format!("cli:{}", outcome::signal_name(s));
            let params = serde_json::json!({"execution_id": exec, "author": author});
            conn.send(method::EXECUTION_STOP, params).await?;
            stop = Some((s, true));
        }
    }
}

/// A failed turn's trace, from its error's data, when the daemon sent one.
fn failure_trace(err: &anyhow::Error) {
    let Some(ce) = err.downcast_ref::<CallError>() else {
        return;
    };
    if let Ok(t) = serde_json::from_value::<theseus_protocol::Span>(
        ce.data.get("trace").cloned().unwrap_or(Value::Null),
    ) {
        eprintln!(
            "--- trace up to the failure ({} total)",
            render::fmt_us(t.duration_us())
        );
        let _ = print::lines(
            &mut io::stderr(),
            &render::span_lines(&t, 0, &Frame::turn(&t)),
        );
    }
}

/// `theseus history`: a session's transcript, and what waits in it; with
/// `--after` or `--before`, one page of it either way (theseus-xo0m).
pub async fn history(
    conn: &mut Conn,
    json: bool,
    session: Option<String>,
    (n, after, before): (Option<usize>, Option<u64>, Option<u64>),
    full: bool,
) -> Result<()> {
    if let Some(handle) = session.as_deref().and_then(crate::cite::handle_of) {
        return crate::cite::open(conn, json, handle).await;
    }
    let session_id = match session {
        Some(s) => resolve::session(conn, &s).await?,
        None => latest_session(conn).await?,
    };
    let v = conn
        .request(
            method::SESSION_HISTORY,
            SessionHistoryParams {
                session_id: session_id.clone(),
                n: Some(n.unwrap_or(HISTORY_PAGE)),
                after,
                before,
            },
        )
        .await?;
    // Shown to the end of the session: not a page back, not one that goes on.
    let to_the_end = before.is_none() && v.get("next").is_none_or(Value::is_null);
    let shown = output(json, v, |h: SessionHistoryResult| {
        let mut out = io::stdout().lock();
        writeln!(out, "{}", render::session_header(&h.session))?;
        // A fork's inherited prefix, marked as the source's (theseus-2qzx).
        let marks = render::fork::history_marks(&h.session.session_id, &h.nodes);
        for (i, node) in h.nodes.iter().enumerate() {
            for (_, mark) in marks.iter().filter(|(at, _)| *at == i) {
                print::lines(&mut out, std::slice::from_ref(mark))?;
            }
            match render::cite::cited_node(node, &h.cites) {
                Some((marked, notes)) => {
                    print_node(&mut out, &marked, full)?;
                    print::lines(&mut out, &notes)?;
                }
                None => print_node(&mut out, node, full)?,
            }
        }
        for c in &h.pending_confirms {
            print::lines(&mut out, &render::confirm_lines(c))?;
        }
        print::lines(&mut out, &render::history::page_lines(&h))?;
        Ok(())
    });
    if shown.is_ok() && to_the_end {
        theseus_client::shown::shown(conn, &[session_id]).await;
    }
    shown
}

/// One node of `history`: its lines, a reply's text drawn as markdown on a
/// terminal (theseus-rn7s).
fn print_node(out: &mut impl Write, n: &theseus_protocol::NodeInfo, full: bool) -> Result<()> {
    if theseus_client::render::style::styled_stdout() {
        let width = theseus_client::render::style::terminal_width();
        for l in render::history::styled_node_lines(n, full, width) {
            writeln!(out, "{l}")?;
        }
        return Ok(());
    }
    print::lines(out, &render::history::node_lines(n, full))?;
    Ok(())
}

/// `theseus watch`: a session's events as they come, until the connection
/// closes.
pub async fn watch(
    conn: &mut Conn,
    json: bool,
    session: Option<String>,
    thinking: bool,
) -> Result<()> {
    let sid = match session {
        Some(s) => resolve::existing_session(conn, &s).await?,
        None => latest_session(conn).await?,
    };
    conn.request(
        method::SESSION_WATCH,
        theseus_protocol::sessions::SessionWatchParams {
            session_id: sid.clone(),
            open: true,
        },
    )
    .await?;
    // The handler first: a Ctrl-C after the line below must end in a record.
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    eprintln!("watching {sid} (Ctrl-C to stop)");
    let mut printer = Printer::new(Mode::Watch, thinking);
    loop {
        // Ctrl-C ends the watch, and what it showed is recorded first.
        let msg = tokio::select! {
            m = conn.next() => m?,
            _ = sigint.recv() => {
                printer.settle();
                theseus_client::shown::shown(conn, std::slice::from_ref(&sid)).await;
                return Ok(());
            }
        };
        let Some(msg) = msg else { break };
        if let Message::Notification(n) = msg {
            if json {
                println!("{}", serde_json::to_string(&n)?);
            } else if n.method == notify::EVENTS_LOST {
                // This terminal fell behind (theseus-in3): what it missed is
                // in the history; the watch goes on.
                let lost: theseus_protocol::EventsLost = serde_json::from_value(n.params)?;
                printer.settle();
                eprintln!(
                    "{} · `theseus history {sid}` shows what happened",
                    render::lost_line(&lost)
                );
            } else {
                printer.on(&n.method, &n.params);
            }
        }
    }
    // The daemon closed the connection: end a reply's open line (theseus-1n2l).
    printer.settle();
    Ok(())
}

/// The snapshot's limit for a read of every view.
const EVERY: u32 = u32::MAX;

/// `theseus watch --all` (theseus-in3): the board's snapshot, then each
/// change. A view is printed only if its position is greater than the last
/// one printed for its execution, so an event that came before the snapshot,
/// or one the snapshot already holds, prints once.
pub async fn watch_all(conn: &mut Conn, json: bool) -> Result<()> {
    let mut early: Vec<(String, Value)> = Vec::new();
    let v = conn
        .call(method::EXECUTIONS_WATCH, serde_json::json!({}), |m, p| {
            early.push((m.to_string(), p.clone()))
        })
        .await?;
    let mut seen: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    let show =
        |m: &str, p: &Value, seen: &mut std::collections::HashMap<String, u64>| -> Result<()> {
            if json {
                println!("{}", serde_json::json!({"method": m, "params": p}));
                return Ok(());
            }
            match theseus_protocol::Event::from_notification(m, p)? {
                Some(theseus_protocol::Event::ExecutionChanged(view)) => {
                    let last = seen.entry(view.execution_id.clone()).or_default();
                    if view.position > *last {
                        *last = view.position;
                        println!("{}", render::view_line(&view).text);
                    }
                }
                Some(e) => {
                    if let Some(line) = render::question_line(&e) {
                        println!("{line}");
                    }
                }
                None => {}
            }
            Ok(())
        };
    let snap: theseus_protocol::ExecutionsWatchResult = serde_json::from_value(v.clone())?;
    if json {
        println!("{}", serde_json::json!({"result": v}));
    } else {
        eprintln!(
            "watching every conversation's and task's executions: {} of {} at position {}, {} question(s) waiting (Ctrl-C to stop)",
            snap.executions.len(),
            snap.total,
            snap.position,
            snap.confirms.len()
        );
    }
    for view in &snap.executions {
        let last = seen.entry(view.execution_id.clone()).or_default();
        if view.position > *last {
            *last = view.position;
            if !json {
                println!("{}", render::view_line(view).text);
            }
        }
    }
    for (m, p) in early {
        show(&m, &p, &mut seen)?;
    }
    while let Some(msg) = conn.next().await? {
        let Message::Notification(n) = msg else {
            continue;
        };
        show(&n.method, &n.params, &mut seen)?;
        // This terminal fell behind (theseus-in3): say so, and read the board
        // again; the position rule prints only what changed.
        if n.method == notify::EVENTS_LOST && !json {
            let lost: theseus_protocol::EventsLost = serde_json::from_value(n.params.clone())?;
            eprintln!("{}", render::lost_line(&lost));
            // Every view this time, not the default 200: a session that
            // changed while this terminal was behind prints, however idle.
            let v = conn
                .call(
                    method::EXECUTIONS_WATCH,
                    serde_json::json!({"limit": EVERY}),
                    |m, p| {
                        let _ = show(m, p, &mut seen);
                    },
                )
                .await?;
            let snap: theseus_protocol::ExecutionsWatchResult = serde_json::from_value(v)?;
            for view in &snap.executions {
                let last = seen.entry(view.execution_id.clone()).or_default();
                if view.position > *last {
                    *last = view.position;
                    println!("{}", render::view_line(view).text);
                }
            }
        }
    }
    Ok(())
}

/// Everything waiting for an answer, across sessions (`confirm.list`).
pub(crate) async fn confirm_list(
    conn: &mut Conn,
    json: bool,
    shown: &mut Vec<String>,
) -> Result<()> {
    let waiting = serde_json::from_value::<ConfirmListResult>(
        conn.request(method::CONFIRM_LIST, Value::Null).await?,
    )?
    .confirms;
    shown.extend(waiting.iter().map(|c| c.session_id.clone()));
    if json {
        println!("{}", serde_json::to_string(&waiting)?);
    } else if waiting.is_empty() {
        println!("nothing is waiting for confirmation");
    } else {
        let mut out = io::stdout().lock();
        for c in &waiting {
            print::lines(&mut out, &render::confirm_lines(c))?;
        }
    }
    Ok(())
}

/// The turn an answer resumed: the server subscribed this connection before
/// waking the execution, so read until the continuation turn ends, fails,
/// or parks on another confirm, for 15 minutes at most.
pub(crate) async fn follow_resumed(
    conn: &mut Conn,
    json: bool,
    printer: &mut Printer,
    session_id: &str,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(900);
    loop {
        let msg = match tokio::time::timeout_at(deadline, conn.next()).await {
            Ok(m) => m?,
            Err(_) => {
                printer.settle();
                eprintln!(
                    "[still running after 15 min · follow it with `theseus watch {session_id}`]"
                );
                return Ok(());
            }
        };
        let Some(Message::Notification(n)) = msg else {
            if msg.is_none() {
                return Err(anyhow!(
                    "connection closed while following {session_id}; outcome is unknown"
                ));
            }
            continue;
        };
        let event = Event::from_notification(&n.method, &n.params)
            .ok()
            .flatten();
        if let Some(e) = &event {
            printer.on_event(e);
        }
        match event {
            Some(Event::TurnEnded(t)) => {
                printer.settle();
                if json {
                    println!("{}", serde_json::to_string(&t)?);
                } else {
                    for line in t.harness_lines() {
                        eprintln!("{line}");
                    }
                    crate::print::footer(&render::status_line(&t));
                    if let Some(c) = &t.awaiting_confirm {
                        eprintln!("[parked again: `theseus answer {c} approve` or `decline`]");
                    }
                }
                return Ok(());
            }
            Some(Event::TurnFailed(f)) => {
                printer.settle();
                anyhow::bail!("the resumed turn failed: {}", f.error);
            }
            // An end this build cannot read still ends the turn.
            _ if n.method == notify::TURN_ENDED => {
                printer.settle();
                return Ok(());
            }
            _ if n.method == notify::TURN_FAILED => {
                printer.settle();
                anyhow::bail!("the resumed turn failed: ?");
            }
            _ => {}
        }
    }
}

/// `theseus tools`: the toollets, their postures, and calls so far.
pub async fn tools(conn: &mut Conn, json: bool, verbose: bool) -> Result<()> {
    let v = conn.request(method::TOOL_LIST, Value::Null).await?;
    // An older daemon has no `tool.defer`: the list is the tools alone.
    let families = match conn.request(method::TOOL_DEFER, Value::Null).await {
        Ok(d) if !json => serde_json::from_value::<theseus_protocol::defer::DeferListResult>(d)
            .map(|d| render::defer::defer_list(&d, verbose))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    output(json, v, |l: ToolListResult| {
        println!(
            "{:<12} {:<12} {:<6} {:<7} {:<8} {:>6}",
            "tool", "wire name", "class", "backend", "posture", "calls"
        );
        for t in &l.tools {
            // `*`: a "should have asked" press set it (theseus policy list).
            let posture = match &t.tightened {
                Some(_) if t.policy != t.config_posture => format!("{}*", t.policy),
                _ => t.policy.clone(),
            };
            println!(
                "{:<12} {:<12} {:<6} {:<7} {:<8} {:>6}",
                t.name, t.wire_name, t.class, t.backend, posture, t.calls
            );
            if t.invalid_json > 0 {
                println!(
                    "    {} call(s) whose input was not valid JSON",
                    t.invalid_json
                );
            }
            if verbose {
                println!("    {}", t.description);
                println!("    input: {}", serde_json::to_string(&t.input_schema)?);
            }
        }
        // The families each kind of place loads, from a daemon that has them.
        for line in &families {
            println!("{line}");
        }
        eprintln!(
            "[roots: {} · {} call(s) · shell-fallback ratio {:.0}% (proc.run / all calls)]",
            l.roots.join(", "),
            l.calls_total,
            l.shell_fallback_ratio * 100.0
        );
        Ok(())
    })
}

/// `theseus aws bootstrap` (AWS design §5, C2): the plan, read-only; then,
/// on a terminal and when the plan changes something, the question, and the
/// apply of exactly that plan, bound to its digest.
pub async fn aws(conn: &mut Conn, json: bool, cmd: AwsCmd) -> Result<()> {
    use std::io::IsTerminal;
    let (account, alert_email, trail_key, apply, plan) = match cmd {
        AwsCmd::Bootstrap {
            account,
            alert_email,
            trail_key,
            apply,
            plan,
        } => (account, alert_email, trail_key, apply, plan),
        AwsCmd::ConfirmAlerts { token, account } => {
            return confirm_alerts(conn, json, token, account).await
        }
    };
    let params = |apply: Option<String>| theseus_protocol::AwsBootstrapParams {
        account: account.clone(),
        alert_email: alert_email.clone(),
        trail_key: trail_key.clone(),
        apply,
    };
    let applying = apply.is_some();
    let v = match conn.request(method::AWS_BOOTSTRAP, params(apply)).await {
        Err(e) if plan && needs_account(&e) => {
            print!(
                "{}",
                theseus_protocol::AwsBootstrapResult::no_account().shown(json)
            );
            return Ok(());
        }
        v => v?,
    };
    if json && !plan {
        println!("{}", serde_json::to_string(&v)?);
        return Ok(());
    }
    let r: theseus_protocol::AwsBootstrapResult = serde_json::from_value(v)?;
    if plan && json {
        let given = [
            ("--account", &account),
            ("--alert-email", &alert_email),
            ("--trail-key", &trail_key),
        ];
        let with: String = (given.iter())
            .filter_map(|(k, v)| v.as_ref().map(|v| format!(" {k} {v}")))
            .collect();
        print!("{}", r.plan(&with).shown(true));
        return Ok(());
    }
    for line in render::bootstrap_lines(&r) {
        println!("{line}");
    }
    if applying || plan || !r.changes || !io::stdin().is_terminal() {
        return Ok(());
    }
    print!(
        "Apply this plan to account {}? It writes the stacks above. [y/N] ",
        r.account
    );
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        println!("Nothing was applied.");
        return Ok(());
    }
    println!(
        "Applying plan {}: each stack takes a few minutes.",
        r.digest
    );
    let v = conn
        .request(method::AWS_BOOTSTRAP, params(Some(r.digest.clone())))
        .await?;
    let done: theseus_protocol::AwsBootstrapResult = serde_json::from_value(v)?;
    for line in render::bootstrap_lines(&done) {
        println!("{line}");
    }
    Ok(())
}

/// Whether the bootstrap was refused for want of an account in the settings.
fn needs_account(e: &anyhow::Error) -> bool {
    (e.downcast_ref::<CallError>())
        .is_some_and(|c| c.data["needs"] == theseus_protocol::NEEDS_ACCOUNT)
}

/// `theseus aws confirm-alerts` (theseus-9p40): the token from SNS's
/// confirmation email (or its link), from the command line or stdin, sent to
/// the daemon, which confirms the subscription authenticated on
/// unsubscribe. The token is never printed.
async fn confirm_alerts(
    conn: &mut Conn,
    json: bool,
    token: Option<String>,
    account: Option<String>,
) -> Result<()> {
    use std::io::IsTerminal;
    let token = match token {
        Some(t) => t,
        None => {
            if io::stdin().is_terminal() {
                eprint!("Paste the confirmation link's address, or its Token=… value: ");
                io::stderr().flush()?;
            }
            let mut line = String::new();
            io::stdin().read_line(&mut line)?;
            line
        }
    };
    let v = conn
        .request(
            method::AWS_CONFIRM_ALERTS,
            theseus_protocol::AwsConfirmAlertsParams {
                account,
                token,
                ..Default::default()
            },
        )
        .await?;
    let authenticated =
        serde_json::from_value::<theseus_protocol::AwsConfirmAlertsResult>(v.clone())?
            .authenticated;
    output(json, v, |r: theseus_protocol::AwsConfirmAlertsResult| {
        println!(
            "Confirmed {}'s subscription to {} ({}).",
            r.endpoint.as_deref().unwrap_or("the alert address"),
            r.topic,
            r.subscription
        );
        if r.authenticated {
            println!(
                "SNS says ConfirmationWasAuthenticated = true: only the account can unsubscribe \
                 it, so an alert's unsubscribe link, or a scanner that follows it, cannot."
            );
        }
        Ok(())
    })?;
    if authenticated {
        Ok(())
    } else {
        Err(anyhow!(
            "SNS says ConfirmationWasAuthenticated = false: the subscription was confirmed \
                 before without authentication (its link was opened), so an alert's unsubscribe \
                 link still works. Subscribe the address again and confirm the new token here."
        ))
    }
}

/// `theseus policy`: the postures, and a tightening and its undo.
pub async fn policy(conn: &mut Conn, json: bool, cmd: PolicyCmd) -> Result<()> {
    match cmd {
        PolicyCmd::List => policy_list(conn, json).await,
        PolicyCmd::Explain { session, tool } => {
            crate::policy_explain::explain(conn, json, session, tool).await
        }
        PolicyCmd::Tighten { tool, call } => {
            let v = conn
                .request(
                    method::POLICY_TIGHTEN,
                    theseus_protocol::PolicyTightenParams {
                        tool,
                        correlation_id: call,
                        author: None,
                        discord: None,
                    },
                )
                .await?;
            output(json, v, |r| {
                println!("{}", render::tightened_line(&r, true));
                Ok(())
            })
        }
        PolicyCmd::Untighten { tool } => {
            let v = conn
                .request(
                    method::POLICY_UNTIGHTEN,
                    theseus_protocol::PolicyUntightenParams {
                        tool,
                        author: None,
                        discord: None,
                    },
                )
                .await?;
            output(json, v, |r| {
                println!("{}", render::tightened_line(&r, false));
                Ok(())
            })
        }
    }
}

/// Every tool's posture now and what set it, with the tightenings.
async fn policy_list(conn: &mut Conn, json: bool) -> Result<()> {
    let tools = conn.request(method::TOOL_LIST, Value::Null).await?;
    let health = conn.request(method::HEALTH, Value::Null).await?;
    if json {
        let out =
            serde_json::json!({"tools": tools["tools"], "tightenings": health["tightenings"]});
        println!("{out}");
        return Ok(());
    }
    let l: ToolListResult = serde_json::from_value(tools)?;
    let h: HealthResult = serde_json::from_value(health)?;
    print!("{}", render::policy_list(&l, &h.tightenings));
    Ok(())
}

/// `theseus catalog`: models, windows, and prices, the code's unless the
/// config's `[catalog]` tables change them, and a line for each such table.
pub async fn catalog(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn.request(method::CATALOG_LIST, Value::Null).await?;
    output(json, v, |l: CatalogListResult| {
        for line in render::catalog_table_lines(&l) {
            println!("{line}");
        }
        eprintln!(
            "[catalog {} · prices are USD per million tokens]",
            l.version
        );
        for line in render::catalog_tier_lines(&l) {
            eprintln!("[{line}]");
        }
        for line in render::catalog_config_lines(&l) {
            eprintln!("[{line}]");
        }
        Ok(())
    })
}

/// `theseus health`.
pub async fn health(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn.request(method::HEALTH, Value::Null).await?;
    output(json, v, |h: HealthResult| {
        let out = &mut io::stdout().lock();
        print::lines(
            out,
            &render::health_lines(&h, theseus_protocol::now_unix_ms()),
        )?;
        if let Some(line) = Mine::here().and_then(|mine| command_line(&mine, &h)) {
            writeln!(out, "{line}")?;
        }
        Ok(())
    })
}

/// `theseus memory index status` and `theseus memory index search` (roadmap row 51): the
/// core answers each by asking its index tender.
pub async fn index(conn: &mut Conn, json: bool, cmd: IndexCmd) -> Result<()> {
    use theseus_protocol::index::{IndexHealth, IndexQueryParams, IndexQueryResult};
    match cmd {
        IndexCmd::Status => {
            let v = conn.request(method::INDEX_STATUS, Value::Null).await?;
            output(json, v, |h: IndexHealth| {
                print::lines(&mut io::stdout().lock(), &render::index_status_lines(&h))?;
                Ok(())
            })
        }
        IndexCmd::Rebuild => {
            let v = conn.request(method::INDEX_REBUILD, Value::Null).await?;
            output(json, v, |r: theseus_protocol::index::IndexRebuildResult| {
                println!(
                    "{}",
                    if r.accepted {
                        "the index is being rebuilt from the WAL: theseus tasks shows it"
                    } else {
                        "the tender did not accept the rebuild"
                    }
                );
                Ok(())
            })
        }
        IndexCmd::Search {
            query,
            k,
            as_of,
            sources,
        } => {
            let text = query.join(" ");
            let mut p = IndexQueryParams::new(&text);
            p.k = k;
            p.as_of = as_of;
            p.sources = sources;
            let v = conn
                .request(method::INDEX_QUERY, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: IndexQueryResult| {
                print::lines(
                    &mut io::stdout().lock(),
                    &render::index_hits_lines(&text, &r),
                )?;
                Ok(())
            })
        }
    }
}

/// `theseus memory search` and `theseus memory recalled` (M6 step 30a):
/// recall's pipeline for a query, and a session's recalls.
pub async fn memory(conn: &mut Conn, json: bool, cmd: MemoryCmd) -> Result<()> {
    use theseus_protocol::memory::{
        MemoryLabelParams, MemoryLabelResult, MemoryRecallsParams, MemoryRecallsResult,
        MemorySearchParams, RecallManifest,
    };
    match cmd {
        MemoryCmd::Index { cmd } => index(conn, json, cmd).await,
        MemoryCmd::Search {
            query,
            session,
            k,
            arm,
            as_of,
        } => {
            let p = MemorySearchParams {
                query: query.join(" "),
                session_id: session,
                k: Some(k),
                arm,
                as_of,
            };
            let v = conn
                .request(method::MEMORY_SEARCH, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |m: RecallManifest| {
                print::lines(&mut io::stdout().lock(), &render::recall_lines(&m))?;
                Ok(())
            })
        }
        MemoryCmd::Recalled { session, limit } => {
            let p = MemoryRecallsParams {
                session_id: session,
                limit: Some(limit),
            };
            let v = conn
                .request(method::MEMORY_RECALLS, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: MemoryRecallsResult| {
                print::lines(&mut io::stdout().lock(), &render::recalls_lines(&r))?;
                Ok(())
            })
        }
        MemoryCmd::Label {
            node,
            label,
            recall,
            note,
        } => {
            let p = MemoryLabelParams {
                node_id: node,
                label,
                recall_id: recall,
                note,
            };
            let v = conn
                .request(method::MEMORY_LABEL, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: MemoryLabelResult| {
                let then = if r.excluded {
                    "recall leaves it out from the next turn on"
                } else {
                    "recall may offer it"
                };
                println!("{} labeled {}: {then}", r.node_id, r.label);
                Ok(())
            })
        }
    }
}

/// `theseus sessions`: list, open, or recompile.
pub async fn sessions(
    conn: &mut Conn,
    json: bool,
    page: PageArgs,
    cmd: Option<SessionsCmd>,
) -> Result<()> {
    match cmd.unwrap_or(SessionsCmd::List(page)) {
        SessionsCmd::List(page) => crate::pages::sessions(conn, json, &page).await,
        SessionsCmd::Explain { id } => explain(conn, json, &id).await,
        SessionsCmd::Open { label } => {
            let v = conn
                .request(
                    method::SESSION_OPEN,
                    SessionOpenParams {
                        dir: None,
                        kind: None,
                        label,
                        opened_from: theseus_client::client::job_session(),
                        persona: None,
                    },
                )
                .await?;
            output(json, v, |v: Value| {
                println!(
                    "{}",
                    v.get("session_id").and_then(Value::as_str).unwrap_or("")
                );
                Ok(())
            })
        }
        SessionsCmd::Retire { session } => {
            let p = theseus_protocol::sessions::SessionRetireParams {
                session_id: session,
            };
            let v = conn.request(method::SESSION_RETIRE, p).await?;
            output(json, v, |s: theseus_protocol::SessionInfo| {
                println!("{}", render::sessions::session_state_line(&s));
                Ok(())
            })
        }
        SessionsCmd::Reopen { session } => {
            let p = theseus_protocol::sessions::SessionReopenParams {
                session_id: session,
            };
            let v = conn.request(method::SESSION_REOPEN, p).await?;
            output(json, v, |s: theseus_protocol::SessionInfo| {
                println!("{}", render::sessions::session_state_line(&s));
                Ok(())
            })
        }
        SessionsCmd::Model {
            session,
            profile,
            off: _,
        } => crate::ops_cmd::model(conn, json, &session, profile).await,
        SessionsCmd::Nudge { session, state } => {
            let p = theseus_protocol::nudge::SessionNudgeParams {
                session_id: session,
                on: state == "on",
            };
            let v = conn.request(method::SESSION_NUDGE, p).await?;
            output(json, v, |r: theseus_protocol::nudge::SessionNudgeResult| {
                println!("{}", render::sessions::nudge_line(&r));
                Ok(())
            })
        }
    }
}

/// `theseus sessions explain ID` (theseus-in3): one execution in full,
/// from four reads.
async fn explain(conn: &mut Conn, json: bool, id: &str) -> Result<()> {
    resolve::long_enough(id, "conversation")?;
    let e = explain_target(&resolve::executions(conn).await?, id)?;
    let confirms: ConfirmListResult =
        serde_json::from_value(conn.request(method::CONFIRM_LIST, Value::Null).await?)?;
    let wakes: theseus_protocol::WakeListResult = serde_json::from_value(
        conn.request(
            method::WAKE_LIST,
            theseus_protocol::WakeListParams {
                session_id: Some(e.session_id.clone()),
                target: None,
            },
        )
        .await?,
    )?;
    let rows: LedgerTailResult = serde_json::from_value(
        conn.request(
            method::LEDGER_TAIL,
            LedgerTailParams {
                n: Some(8),
                kind: None,
                session_id: Some(e.session_id.clone()),
                after: None,
                ..Default::default()
            },
        )
        .await?,
    )?;
    let asks: Vec<_> = confirms
        .confirms
        .into_iter()
        .filter(|c| c.execution_id == e.execution_id)
        .collect();
    if json {
        // Its actions, each a job's with its completion's egress (18c).
        let params = theseus_protocol::ActionListParams {
            execution_id: Some(e.execution_id.clone()),
            n: None,
            ..Default::default()
        };
        let actions = conn.request(method::ACTION_LIST, params).await?;
        println!(
            "{}",
            serde_json::json!({"execution": e, "confirms": asks, "wakes": wakes.wakes, "rows": rows.rows,
                "actions": actions["actions"]})
        );
        return Ok(());
    }
    let now = theseus_protocol::now_unix_ms();
    let mut out = io::stdout().lock();
    print::lines(&mut out, &render::explain_lines(&e, &wakes.wakes, now))?;
    if asks.is_empty() {
        writeln!(out, "questions: none")?;
    } else {
        writeln!(out, "questions:")?;
        for c in &asks {
            print::lines(&mut out, &render::confirm_lines(c))?;
        }
    }
    writeln!(out, "its last rows:")?;
    for r in &rows.rows {
        writeln!(out, "  {}", ledger_row(r)?)?;
    }
    Ok(())
}

/// The execution `explain` names: an execution's or a session's id, or a
/// unique end of either (`resolve`'s rule, theseus-0n1v).
fn explain_target(
    execs: &[theseus_protocol::ExecutionInfo],
    id: &str,
) -> Result<theseus_protocol::ExecutionInfo> {
    Ok(resolve::session_of(id, execs)?[0].clone())
}

/// `theseus wait SESSION` (theseus-in3): `session.wait`, then the state it
/// reached. A timeout exits 4.
pub async fn wait(
    conn: &mut Conn,
    json: bool,
    session: String,
    until: String,
    after: Option<u64>,
    timeout: Option<String>,
) -> Result<()> {
    resolve::long_enough(&session, "conversation")?;
    let execs = resolve::executions(conn).await?;
    let session_id = resolve::session_of(&session, &execs)?[0].session_id.clone();
    let timeout_ms = timeout.as_deref().map(parse_duration_ms).transpose()?;
    let until = match until.as_str() {
        "blocked" => theseus_protocol::WaitUntil::Blocked,
        "terminal" => theseus_protocol::WaitUntil::Terminal,
        _ => theseus_protocol::WaitUntil::Settled,
    };
    let v = conn
        .request(
            method::SESSION_WAIT,
            theseus_protocol::SessionWaitParams {
                session_id,
                until,
                after_position: after,
                timeout_ms,
            },
        )
        .await?;
    let r: theseus_protocol::SessionWaitResult = serde_json::from_value(v.clone())?;
    if json {
        println!("{v}");
    } else {
        println!("{}", render::waited_line(&r).text);
        let mut out = io::stdout().lock();
        for c in &r.confirms {
            print::lines(&mut out, &render::confirm_lines(c))?;
        }
    }
    if r.reached == "timeout" {
        // Exit 4: the wait timed out (0 ok, 1 error, 2 usage, 3 cannot connect).
        std::process::exit(4);
    }
    Ok(())
}

/// `90s`, `10m`, `2h`, `1500ms`, or bare seconds, in milliseconds.
pub(crate) fn parse_duration_ms(s: &str) -> Result<u64> {
    let t = s.trim();
    let (n, unit) = t
        .find(|c: char| !c.is_ascii_digit())
        .map_or((t, ""), |i| t.split_at(i));
    let n: u64 = n
        .parse()
        .map_err(|_| anyhow!("`{s}` is no duration: write 90s, 10m, or 2h"))?;
    Ok(match unit {
        "" | "s" => n * 1000,
        "ms" => n,
        "m" => n * 60_000,
        "h" => n * 3_600_000,
        _ => anyhow::bail!("`{s}` is no duration: write 90s, 10m, or 2h"),
    })
}

/// `theseus stop SESSION`: the session's execution, as Discord's `/stop`
/// (W1). With `all`, the conversation's tasks are cancelled too
/// (theseus-cdcwr), which a job's shell may not do.
pub async fn stop(conn: &mut Conn, json: bool, session: String, all: bool) -> Result<()> {
    if all {
        theseus_client::client::refuse_stop_all_in_a_job(
            theseus_client::client::job_session().as_deref(),
        )?;
    }
    // The session's open execution: one per session (W1).
    resolve::long_enough(&session, "conversation")?;
    let execution_id = stop_target(&resolve::executions(conn).await?, &session)?;
    let v = conn
        .request(
            method::EXECUTION_STOP,
            theseus_protocol::ExecutionStopParams {
                execution_id,
                author: None,
                tasks: all,
                keep_jobs: false,
                discord: None,
            },
        )
        .await?;
    output(json, v, |r: theseus_protocol::ExecutionStopResult| {
        println!("{}", render::stop_line(&r));
        if all && r.cancelled.is_empty() {
            println!("no tasks under it to cancel");
        }
        for line in render::verdict_lines("stopped", &r.verdicts) {
            println!("{line}");
        }
        Ok(())
    })
}

/// `theseus tasks`.
pub async fn tasks(conn: &mut Conn, json: bool, session: Option<String>) -> Result<()> {
    let v = conn
        .request(
            method::TASK_LIST,
            theseus_protocol::TaskListParams {
                session_id: session,
                target: None,
                ..Default::default()
            },
        )
        .await?;
    output(json, v, |l: theseus_protocol::TaskListResult| {
        if l.tasks.is_empty() && l.records.is_empty() {
            println!("no tasks");
        }
        let now = theseus_protocol::now_unix_ms();
        for t in l.tasks {
            println!("{}", render::task_line(&t, now).text);
            for p in render::task_pieces(&t) {
                println!("{p}");
            }
            // A check's basis (M5 28a).
            for c in render::task_check(&t) {
                println!("{c}");
            }
        }
        // The plans and steps (39a): every record, as a tree.
        for line in render::task_tree_lines(&l.records) {
            println!("{line}");
        }
        Ok(())
    })
}

/// `theseus wake`.
pub async fn wakes(conn: &mut Conn, json: bool, session: Option<String>) -> Result<()> {
    let v = conn
        .request(
            method::WAKE_LIST,
            theseus_protocol::WakeListParams {
                session_id: session,
                target: None,
            },
        )
        .await?;
    output(json, v, |l: theseus_protocol::WakeListResult| {
        if l.wakes.is_empty() {
            println!("no pending wakes");
        }
        let now = theseus_protocol::now_unix_ms();
        for w in l.wakes {
            println!("{}", render::wake_line(&w, now));
        }
        Ok(())
    })
}

/// `theseus reach NODE` (theseus-n4m, step 12a): where a node went.
pub async fn reach(
    conn: &mut Conn,
    json: bool,
    node: String,
    generations: Option<u32>,
) -> Result<()> {
    let v = conn
        .request(
            method::NODE_REACH,
            theseus_protocol::NodeReachParams {
                node_id: node,
                max_generations: generations,
            },
        )
        .await?;
    output(json, v, |r: theseus_protocol::NodeReachResult| {
        print::lines(&mut io::stdout().lock(), &render::reach_lines(&r))?;
        Ok(())
    })
}

/// `theseus publish NODE|FILE --to PLACE` (the place rule): `place.publish`.
/// A FILE is an argument that starts with `/`, `~`, or `.`, or names a file
/// here; anything else is a node's id. `--text` publishes a message.
pub async fn publish(
    conn: &mut Conn,
    json: bool,
    what: Option<String>,
    to: String,
    text: Option<String>,
    note: Option<String>,
) -> Result<()> {
    let (node_id, path) = match what {
        None => (None, None),
        Some(w) if w.starts_with('/') || w.starts_with('~') => (None, Some(w)),
        Some(w) if w.starts_with('.') || std::path::Path::new(&w).is_file() => {
            let abs = std::env::current_dir()?.join(&w);
            (None, Some(abs.display().to_string()))
        }
        Some(w) => (Some(w), None),
    };
    let v = conn
        .request(
            method::PLACE_PUBLISH,
            theseus_protocol::PlacePublishParams {
                node_id,
                path,
                text,
                to,
                note,
                author: None,
                discord: None,
            },
        )
        .await?;
    output(json, v, |r: theseus_protocol::PublishResult| {
        println!(
            "Published {} into {} ({}): node {} in {}, {} bytes, digest {}.",
            r.what,
            r.name,
            r.class.as_str(),
            r.node_id,
            r.session_id,
            r.bytes,
            r.digest
        );
        Ok(())
    })
}

/// `theseus places` (the place rule, theseus-nbsh): health's places, a
/// line each.
pub async fn places(conn: &mut Conn, json: bool) -> Result<()> {
    let h: HealthResult = serde_json::from_value(conn.request(method::HEALTH, Value::Null).await?)?;
    let places = h.places.unwrap_or_default();
    if json {
        println!("{}", serde_json::to_string(&places)?);
        return Ok(());
    }
    for line in render::places_lines(&places) {
        println!("{line}");
    }
    Ok(())
}

/// `theseus judge log` (M5 23a, on `judge.list` since 23b): the newest
/// judgments; `theseus judge show <id>` (23b): one, with its state.
pub async fn judge(conn: &mut Conn, json: bool, cmd: JudgeCmd) -> Result<()> {
    match cmd {
        JudgeCmd::Latency(a) => crate::onto_cmd::latency(conn, json, a).await,
        JudgeCmd::Log { n, session, pack } => {
            let v = conn
                .request(
                    method::JUDGE_LIST,
                    JudgeListParams {
                        pack,
                        session_id: session,
                        since: None,
                        limit: Some(n as u64),
                    },
                )
                .await?;
            output(json, v, |r: JudgeListResult| {
                for line in render::judge_log_lines(&r.judgments) {
                    println!("{line}");
                }
                if let Some(line) = render::judge_log_footer(&r) {
                    println!("{line}");
                }
                Ok(())
            })
        }
        JudgeCmd::Show { id } => {
            let v = conn
                .request(method::JUDGE_GET, JudgeGetParams { id })
                .await?;
            output(json, v, |r: JudgeGetResult| {
                for line in render::judge_show_lines(&r) {
                    println!("{line}");
                }
                Ok(())
            })
        }
        JudgeCmd::Label {
            id,
            label,
            question,
            note,
        } => {
            use theseus_protocol::learning::{JudgeLabelParams, JudgeLabelResult};
            let p = JudgeLabelParams {
                judgment: id,
                question,
                label: Value::String(label),
                note,
                discord: None,
            };
            let v = conn
                .request(method::JUDGE_LABEL, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: JudgeLabelResult| {
                println!("{}", render::judge_label_line(&r));
                Ok(())
            })
        }
        JudgeCmd::Correct(a) => crate::judge_correct::correct(conn, json, a).await,
        JudgeCmd::Replay(a) => crate::judge_runs::replay(conn, json, a).await,
        JudgeCmd::Audit(a) => crate::judge_runs::audit(conn, json, a).await,
        JudgeCmd::Backfill(a) => crate::judge_runs::backfill(conn, json, a).await,
        JudgeCmd::Learn(a) => crate::judge_runs::learn(conn, json, a).await,
        JudgeCmd::Report { pack, date } => {
            use theseus_protocol::learning::{LearningReport, LearningReportParams};
            let v = conn
                .request(
                    method::LEARNING_REPORT,
                    serde_json::to_value(LearningReportParams { pack, date })?,
                )
                .await?;
            output(json, v, |r: LearningReport| {
                for line in render::learning_report_lines(&r) {
                    println!("{line}");
                }
                Ok(())
            })
        }
    }
}

/// `theseus cancel ID`: a pending wake first (DD8), then a task. Each is
/// named by the end of its id, and the daemon refuses a name that means
/// both.
pub async fn cancel(conn: &mut Conn, json: bool, name: String) -> Result<()> {
    // The daemon resolves the name by the same rule (`resolve`); one too
    // short is refused before anything is sent.
    resolve::long_enough(&name, "task or a wake")?;
    let wake = conn
        .request(
            method::WAKE_CANCEL,
            theseus_protocol::WakeCancelParams {
                wake: name.clone(),
                author: None,
            },
        )
        .await;
    let no_wake = match wake {
        Ok(v) => {
            return output(json, v, |r: theseus_protocol::WakeCancelResult| {
                println!(
                    "wake {} cancelled: it was due {}: {}",
                    r.wake.short, r.wake.due_local, r.wake.note
                );
                Ok(())
            });
        }
        Err(e) if not_found(&e) => call_message(&e),
        Err(e) => return Err(e),
    };
    let task = conn
        .request(
            method::TASK_CANCEL,
            theseus_protocol::TaskCancelParams {
                task: name.clone(),
                author: None,
            },
        )
        .await;
    let v = match task {
        Ok(v) => v,
        Err(e) if not_found(&e) => {
            // Why each lookup failed, unless it only says so.
            let why: Vec<String> = [call_message(&e), no_wake]
                .into_iter()
                .filter(|m| {
                    !m.starts_with("no task is named") && !m.starts_with("no pending wake is named")
                })
                .collect();
            let why = match why.as_slice() {
                [] => String::new(),
                w => format!(": {}", w.join("; ")),
            };
            return Err(anyhow!("`{name}` names no task and no pending wake{why}"));
        }
        Err(e) => return Err(e),
    };
    output(json, v, |r: theseus_protocol::TaskCancelResult| {
        println!(
            "task {} {} · {} action(s) asked to stop{}",
            r.task.short,
            r.task.state,
            r.cancelled_actions.len(),
            r.task
                .ended_reason
                .map(|x| format!(" · {x}"))
                .unwrap_or_default()
        );
        for line in render::verdict_lines("cancelled", &r.verdicts) {
            println!("{line}");
        }
        Ok(())
    })
}

/// `theseus profile`: list, switch the live one, release the switch, or unpin.
pub async fn profile(conn: &mut Conn, json: bool, cmd: ProfileCmd) -> Result<()> {
    match cmd {
        ProfileCmd::List => {
            let v = conn.request(method::PROFILE_LIST, Value::Null).await?;
            output(json, v, |l: ProfileListResult| {
                for p in l.profiles {
                    println!(
                        "{} {:<12} {:<10} {:<28} max_output_tokens={}{}",
                        if p.live { "*" } else { " " },
                        p.name,
                        p.provider,
                        p.model,
                        p.max_output_tokens,
                        if p.has_system { "  +system" } else { "" }
                    );
                }
                eprintln!("[live: {} (from {})]", l.live, l.live_source);
                Ok(())
            })
        }
        ProfileCmd::Use { name } => {
            let v = conn
                .request(method::PROFILE_USE, ProfileUseParams { name })
                .await?;
            output(json, v, |v: Value| {
                println!(
                    "live profile: {} (was {})",
                    v.get("live").and_then(Value::as_str).unwrap_or("?"),
                    v.get("previous").and_then(Value::as_str).unwrap_or("?")
                );
                Ok(())
            })
        }
        ProfileCmd::Pins => {
            let v = conn.request(method::PROFILE_PINS, Value::Null).await?;
            output(json, v, |p: ProfilePinsResult| {
                print_pins(&p);
                Ok(())
            })
        }
        ProfileCmd::Unpin { all } => unpin(conn, json, all).await,
        ProfileCmd::Release => {
            let v = conn.request(method::PROFILE_RELEASE, Value::Null).await?;
            output(json, v, |r: ProfileReleaseResult| {
                match r.released {
                    true => println!(
                        "released the pin on {}; the live profile is {} (from config), and Jev chooses the model when routing acts",
                        r.previous, r.live
                    ),
                    false => println!(
                        "nothing to release: the live profile {} was already the config's",
                        r.live
                    ),
                }
                Ok(())
            })
        }
    }
}

/// How many of `p`'s `task_pins` are of `kind`.
fn task_pins_of(p: &ProfilePinsResult, kind: &str) -> usize {
    p.task_pins.iter().filter(|t| t.kind == kind).count()
}

/// The one headline of a `profile.pins` answer, as `pins` and `unpin` print it. It leads with every task
/// no brief or checkpoint routes, not the holds alone, so a reader who stops at it before a flip is not told
/// "nothing is pinned" beside a pinned task: tasks held to a profile, tasks the owner started on one, and
/// tasks Theseus made on a model of its own choosing, each counted once in the total and again in its part.
fn pinned_line(what: &str, p: &ProfilePinsResult) -> String {
    let mut tasks: std::collections::HashSet<&str> = p
        .pins
        .iter()
        .filter(|t| t.kind == "task")
        .map(|t| t.session_id.as_str())
        .collect();
    tasks.extend(p.task_pins.iter().map(|t| t.session_id.as_str()));
    let unknown = task_pins_of(p, "task-unknown");
    format!(
        "{what}: {} of {} tasks, {} of {} conversations ({} held to a profile, {} started by you on a profile, {} on a fixed model Theseus chose{})",
        tasks.len(),
        p.tasks,
        p.pinned_sessions,
        p.sessions,
        p.pinned_sessions + p.pinned_tasks,
        task_pins_of(p, "task-start"),
        task_pins_of(p, "task-fixed"),
        match unknown {
            0 => String::new(),
            n => format!(", {n} of unknown origin"),
        }
    )
}

/// One task of `task_pins`, as `pins` and `unpin` name it: who made it decides the words.
fn task_pin_text(pin: &PinnedSession) -> String {
    let id = render::short_id(&pin.session_id);
    let gone = if pin.configured {
        ""
    } else {
        " (no longer configured)"
    };
    match pin.kind.as_str() {
        "task-start" => format!(
            "task {id} started by you on {} (task start --profile){gone}",
            pin.profile
        ),
        "task-fixed" => format!(
            "task {id} made by Theseus on a fixed model, {} (a child task, a check, a reviewer, a routine run or a retry){gone}",
            pin.profile
        ),
        _ => format!(
            "task {id} on {}, maker not known (the ledger could not say who made it){gone}",
            pin.profile
        ),
    }
}

/// What letting go of a started-on-a-profile task changes, by where the task is in its life: the brief runs
/// on a first turn only, and a turn's checkpoints are read once, when it starts. A pin that does not say
/// where gets the one thing true of every stage.
fn let_go_effect(c: &PinnedSession) -> String {
    match c.state.as_deref() {
        Some("pending") => {
            "the brief may choose its model when it starts, once routing acts".into()
        }
        Some("asleep") => format!(
            "the brief does not run again, so only Jev's checkpoints may move it, from its next turn; until routing acts they never go below {}",
            c.profile
        ),
        Some("running") => format!(
            "its current turn finishes on {}, and Jev's checkpoints may move it from its next turn",
            c.profile
        ),
        _ => "Jev may move it from a later turn".into(),
    }
}

/// What the daemon calls a `session` is a conversation to whoever reads it.
fn kind_word(kind: &str) -> &str {
    match kind {
        "session" => "conversation",
        k => k,
    }
}

/// `theseus profile pins`: what is held, one line each, then the count.
fn print_pins(p: &ProfilePinsResult) {
    for pin in &p.pins {
        println!(
            "{} {} held to {}{}",
            kind_word(&pin.kind),
            render::short_id(&pin.session_id),
            pin.profile,
            if pin.configured {
                ""
            } else {
                " (no longer configured)"
            }
        );
    }
    for pin in &p.task_pins {
        println!("{}", task_pin_text(pin));
    }
    println!("{}", pinned_line("pinned", p));
    eprintln!("[live: {} (from {})]", p.live, p.live_source);
}

/// `theseus profile unpin [--all]`: the live pin released as `release` does, and with `--all` each held
/// profile let go. A hold that could not be let go is printed and the exit is 1.
async fn unpin(conn: &mut Conn, json: bool, all: bool) -> Result<()> {
    let v = conn
        .request(method::PROFILE_UNPIN, ProfileUnpinParams { all })
        .await?;
    let mut failed = 0;
    output(json, v.clone(), |r: ProfileUnpinResult| {
        match r.released {
            true => println!(
                "released the pin on {}; the live profile is {} (from config), and Jev chooses the model when routing acts",
                r.previous, r.live
            ),
            false => println!(
                "nothing to release: the live profile {} was already the config's",
                r.live
            ),
        }
        println!("{}", pinned_line("before", &r.before));
        for c in &r.cleared {
            match c.kind.as_str() {
                "task-start" => println!(
                    "let go: task {} (was started on {}; {})",
                    render::short_id(&c.session_id),
                    c.profile,
                    let_go_effect(c)
                ),
                _ => println!(
                    "let go: {} {} (was held to {})",
                    kind_word(&c.kind),
                    render::short_id(&c.session_id),
                    c.profile
                ),
            }
        }
        for f in &r.failed {
            match f.session_id.is_empty() {
                true => println!("not let go: ({})", f.error),
                false => println!(
                    "not let go: {} ({})",
                    render::short_id(&f.session_id),
                    f.error
                ),
            }
        }
        for pin in r.after.task_pins.iter().filter(|p| p.kind != "task-start") {
            println!(
                "not cleared: {}: {}",
                task_pin_text(pin),
                match pin.kind.as_str() {
                    "task-fixed" => "Theseus's own choice, not yours to drop; there is no --profile on it, so leave it",
                    _ => "left alone; find out what made it before cancelling anything",
                }
            );
        }
        println!("{}", pinned_line("after", &r.after));
        if r.all {
            eprintln!(
                "[not touched: routing's own moves (Jev's verdicts) and one-turn route.correct steers; these are not holds]"
            );
            let running = r
                .cleared
                .iter()
                .filter(|c| c.state.as_deref() == Some("running"))
                .count();
            match running {
                0 => {}
                1 => eprintln!("[1 running turn finishes on the model it started on]"),
                n => eprintln!("[{n} running turns finish on the models they started on]"),
            }
        }
        let starts = task_pins_of(&r.after, "task-start");
        if !r.all && !(r.after.pins.is_empty() && starts == 0) {
            eprintln!(
                "[still pinned: {} held, {starts} started on a profile; `theseus profile unpin --all` lets go of them]",
                r.after.pins.len()
            );
        }
        failed = r.failed.len();
        Ok(())
    })?;
    if json {
        failed = v["failed"].as_array().map_or(0, Vec::len);
    }
    match failed {
        0 => Ok(()),
        n => anyhow::bail!("{n} held profile(s) not let go"),
    }
}

/// `theseus ledger`: the newest rows, or a call's (`--call`).
pub async fn ledger(
    conn: &mut Conn,
    json: bool,
    (n, call): (usize, Option<String>),
    kind: Option<String>,
    session: Option<String>,
    window: (Option<String>, Option<String>),
) -> Result<()> {
    let now = theseus_protocol::now_unix_ms();
    let when = |t: &Option<String>| {
        t.as_deref()
            .map(|t| crate::postmortem::when(t, now))
            .transpose()
    };
    let (since_ms, until_ms) = (when(&window.0)?, when(&window.1)?);
    if let (Some(s), Some(u)) = (since_ms, until_ms) {
        anyhow::ensure!(u >= s, "--until is before --since");
    }
    let p = LedgerTailParams {
        n: Some(n),
        kind,
        session_id: session,
        after: None,
        since_ms,
        until_ms,
        ..Default::default()
    };
    let v = match call {
        Some(id) => call_rows(conn, p, &id).await?,
        None => conn.request(method::LEDGER_TAIL, p).await?,
    };
    output(json, v, |t: LedgerTailResult| {
        for r in t.rows {
            println!("{}", ledger_row(&r)?);
        }
        eprintln!("[{} rows total]", t.total);
        Ok(())
    })
}

/// The rows `p` asks for that carry the call `id`: read back from the newest, a page at a time, to the
/// first page that holds one.
async fn call_rows(conn: &mut Conn, mut p: LedgerTailParams, id: &str) -> Result<Value> {
    p.n = Some(1000);
    let mut before = Some(i64::MAX as u64);
    while before.is_some() {
        p.before = before;
        let v = conn.request(method::LEDGER_TAIL, p.clone()).await?;
        let mut t: LedgerTailResult = serde_json::from_value(v)?;
        before = t.older.take();
        t.rows.retain(|r| r.data["correlation_id"] == id);
        if !t.rows.is_empty() {
            return Ok(serde_json::to_value(t)?);
        }
    }
    anyhow::bail!("no ledger row of the call {id} was found (just after a start the ledger's index may still be building: ask again)")
}

/// `theseus rpc METHOD [PARAMS]`: one raw request; its notifications echo
/// to stderr, and its result is printed pretty.
pub async fn rpc(
    conn: &mut Conn,
    json: bool,
    method: String,
    params: Option<String>,
) -> Result<()> {
    let params: Value = match params {
        Some(p) => serde_json::from_str(&p).context("PARAMS must be JSON")?,
        None => Value::Null,
    };
    let v = conn
        .call(&method, params, |m, p| {
            if !json {
                eprintln!("<- {m} {p}");
            }
        })
        .await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

/// `theseus shutdown`: the daemon stops cleanly.
pub async fn shutdown(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn.request(method::SHUTDOWN, Value::Null).await?;
    if json {
        println!("{}", serde_json::to_string(&v)?);
    }
    Ok(())
}

/// `theseus init` (issue 121): become `theseusd init`, found beside this binary, then on PATH, with every argument.
/// The setup needs the Discord gateway, which the daemon's binary carries and this thin client does not. Returns
/// only when the exec fails, saying where it looked.
pub fn init(args: &[String]) -> Result<()> {
    become_theseusd("init", args)
}

/// `theseus <what>` as `theseusd <what>`: the setups are the daemon's program's, and run before any daemon does.
/// Returns only when the exec fails.
pub fn become_theseusd(what: &str, args: &[String]) -> Result<()> {
    become_program(
        "theseusd",
        std::iter::once(what.to_string()).chain(args.iter().cloned()),
        "Install Theseus first (scripts/setup.sh from a checkout), then run this again",
    )
}

/// `theseus lsp` (issue 161): become `theseus-lspd`, the language-server broker, whose own program sets it up. Returns only
/// when the exec fails.
pub fn lsp(args: &[String]) -> Result<()> {
    let help = args.is_empty().then(|| "--help".to_string());
    become_program(
        "theseus-lspd",
        help.into_iter().chain(args.iter().cloned()),
        "scripts/setup.sh from a checkout installs it",
    )
}

/// Become the program `name` with `args`: found beside this binary, then on PATH, then where `scripts/setup.sh` puts it
/// (a root-owned install has its own folder, which does not hold every program).
fn become_program(name: &str, args: impl Iterator<Item = String>, missing: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;

    let runs = |p: &std::path::PathBuf| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let beside = std::env::current_exe().map(|exe| exe.with_file_name(name));
    let mut cmds = vec![beside.ok().filter(runs).unwrap_or_else(|| name.into())];
    if let Some(h) = std::env::var_os("HOME") {
        cmds.push(std::path::Path::new(&h).join(".local/bin").join(name));
    }
    let args: Vec<String> = args.collect();
    for program in cmds {
        let err = std::process::Command::new(&program).args(&args).exec();
        if err.kind() != io::ErrorKind::NotFound {
            return Err(err).with_context(|| format!("running {}", program.display()));
        }
    }
    anyhow::bail!("{name} is not installed: not beside this binary, and not on PATH. {missing}")
}

/// `theseus tui` (theseus-7yx, step 10f): become `theseus-tui`, the way git
/// runs its subcommands. It is looked for beside this binary, then on PATH,
/// and runs with this command's `--socket` and every further argument. This
/// returns only when the exec fails; a `theseus-tui` found nowhere exits 2,
/// saying where it looked and how to install it.
pub fn tui(socket: &str, spawn: bool, args: &[String]) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;

    const TUI: &str = "theseus-tui";
    if spawn {
        eprintln!(
            "theseus: tui shows a running theseusd's conversations over its socket: it has no --spawn"
        );
        std::process::exit(2);
    }
    let here = std::env::current_exe().map(|exe| exe.with_file_name(TUI));
    let beside = here.as_ref().ok().filter(|p| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    });
    // Beside this binary, by its path; else by its name, which the exec looks
    // up on PATH.
    let program = beside.cloned().unwrap_or_else(|| TUI.into());
    let err = std::process::Command::new(&program)
        .arg("--socket")
        .arg(socket)
        .args(args)
        .exec();
    if beside.is_none() && err.kind() == io::ErrorKind::NotFound {
        let (looked, dir) = match &here {
            Ok(p) => (
                p.display().to_string(),
                p.parent()
                    .map_or_else(|| ".".into(), |d| d.display().to_string()),
            ),
            Err(e) => (format!("unknown: {e}"), "~/.local/bin".into()),
        };
        eprintln!(
            "theseus: {TUI} is not installed: not beside this binary ({looked}), and not on PATH.\n\
             Install it beside theseus, from a checkout of Theseus:\n  \
             cargo build --release -p {TUI}\n  \
             install -m 755 target/release/{TUI} {dir}/"
        );
        std::process::exit(2);
    }
    Err(err).with_context(|| format!("running {}", program.display()))
}

/// The session a command means when it names none: the newest opened. One
/// page of one: the daemon reads that session, not every one (theseus-7bee).
pub(crate) async fn latest_session(conn: &mut Conn) -> Result<String> {
    let l: SessionListResult =
        serde_json::from_value(conn.request(method::SESSION_LIST, NEWEST).await?)?;
    l.sessions
        .first()
        .map(|s| s.session_id.clone())
        .ok_or_else(|| anyhow!("there is nothing yet"))
}

/// The daemon said no such thing (`NOT_FOUND`).
fn not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<CallError>()
        .is_some_and(|c| c.code == theseus_protocol::error_code::NOT_FOUND)
}

/// What the daemon said, without its code.
fn call_message(e: &anyhow::Error) -> String {
    e.downcast_ref::<CallError>()
        .map_or_else(|| e.to_string(), |c| c.message.clone())
}

/// The execution `theseus stop SESSION` stops (W1): the one of the session
/// named by its id, or a unique end of it (`resolve`'s rule, theseus-0n1v);
/// of a session's executions, its conversation's before a task's.
fn stop_target(execs: &[theseus_protocol::ExecutionInfo], session: &str) -> Result<String> {
    let found = resolve::session_of(session, execs)?;
    Ok(found
        .iter()
        .find(|e| e.kind != "task")
        .unwrap_or(&found[0])
        .execution_id
        .clone())
}

fn read_stdin_prompt() -> Result<String> {
    use std::io::Read;
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    let s = s.trim().to_string();
    if s.is_empty() {
        eprintln!("theseus: no prompt given (pass PROMPT or pipe it on stdin)");
        std::process::exit(2);
    }
    Ok(s)
}

/// One ledger row, as `theseus ledger` lists it: its data cut at 160
/// characters.
fn ledger_row(r: &theseus_protocol::LedgerEntry) -> serde_json::Result<String> {
    let data = serde_json::to_string(&r.data)?;
    let data: String = data.chars().take(160).collect();
    Ok(format!(
        "{:>6}  {}  {:<16} {:<36} {}",
        r.position,
        render::fmt_time(r.at_unix_ms),
        r.kind,
        r.turn_id.as_deref().unwrap_or_default(),
        data
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_client::render::*;

    /// `theseus stop SESSION` (W1): the session named by its id or its end,
    /// its conversation's execution, and what the line says.
    #[test]
    fn stop_names_a_session_by_its_end_and_says_what_goes_on() {
        let e = |exe: &str, ses: &str, kind: &str| theseus_protocol::ExecutionInfo {
            execution_id: exe.into(),
            session_id: ses.into(),
            kind: kind.into(),
            state: "waiting".into(),
            turns: 1,
            interrupted: 0,
            outstanding: 0,
            queued_results: 0,
            budget: Default::default(),
            wake: Value::Null,
            waiting_on: None,
            reports_to: None,
            ended_reason: None,
            created_at_ms: 0,
            updated_at_ms: 0,
            attention: None,
        };
        let execs = [
            e("exe_a1b2c3", "ses_a1b2c3", "conversation"),
            e("exe_d4e5f6", "ses_d4e5f6", "task"),
            e("exe_99e5f6", "ses_99e5f6", "conversation"),
        ];
        assert_eq!(stop_target(&execs, "a1b2c3").unwrap(), "exe_a1b2c3");
        assert_eq!(stop_target(&execs, "ses_99e5f6").unwrap(), "exe_99e5f6");
        let many = stop_target(&execs, "e5f6").unwrap_err().to_string();
        assert!(many.contains("names 2 conversations"), "{many}");
        assert!(stop_target(&execs, "zzzz").is_err());
        assert!(stop_target(&execs, "c3").is_err(), "too short");
        let r = theseus_protocol::ExecutionStopResult {
            execution: execs[0].clone(),
            stopped: true,
            stopped_actions: vec!["act_1".into()],
            declined: vec![],
            turn_running: false,
            tasks_running: 1,
            wakes_pending: 0,
            agents_running: vec![],
            verdicts: vec![],
            cancelled: vec![],
            left_ended: vec![],
            left_kept: vec![],
        };
        assert_eq!(
            stop_line(&r),
            "stopped the work of ses_a1b2c3 · 1 action(s) told to stop · 0 declined · the \
             conversation goes on · 1 task(s) and 0 wake(s) go on (theseus cancel <id>)"
        );
        // A task the stopped turn handed to a profile is said to be an agent still working, with its cancel.
        let mut handed = r.clone();
        handed.agents_running = vec![theseus_protocol::StopAgent {
            profile: "haiku".into(),
            model: "claude-haiku-5-5".into(),
            task: "d4e5f6".into(),
        }];
        assert_eq!(
            stop_line(&handed),
            format!(
                "{} · The agent haiku, handed work (claude-haiku-5-5), is still working: \
                 `theseus cancel d4e5f6` stops it.",
                stop_line(&r)
            )
        );
    }

    /// Health's executions say what the waiting ones wait on, and keep every
    /// state's count as it was.
    #[test]
    fn the_executions_line_splits_the_waiting_count_by_wake() {
        let mut k = theseus_protocol::KernelStatus {
            executions_by_state: [("cancelled", 4), ("complete", 33), ("waiting", 189)]
                .map(|(s, n)| (s.to_string(), n))
                .into(),
            ..Default::default()
        };
        assert_eq!(
            render::external::executions(&k),
            "4 cancelled, 33 complete, 189 waiting",
            "a daemon that sends no split"
        );
        k.waiting_split = theseus_protocol::notice::WaitingSplit {
            at_rest: 180,
            retired: 9,
            work: 0,
            time: 0,
        };
        assert_eq!(
            render::external::executions(&k),
            "4 cancelled, 33 complete, 189 waiting: 180 at rest on input, 9 retired, 0 on work, \
             0 on a time"
        );
        k.executions_by_state.clear();
        assert_eq!(render::external::executions(&k), "none");
    }
}
