//! The network's side of the partners (374): this server listening for others, where `[server] listen` says so; each partner with an
//! address tried until a connection stands; and the one request to be paired on its way through both owners.
//!
//! Nothing here waits before the daemon serves, and nothing here decides what a partner may do: a proven connection is given
//! [`served`], and that is `rpc::partners`'.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::FutureExt as _;
use theseus_mcp::link::{Kind, Line, Link, Me, Pairing, Peer, Said, Stream};
use theseus_protocol::now_unix_ms;
use theseus_protocol::outbox::Receipt;
use theseus_protocol::partners::PartnerAsked;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, Semaphore};
use tokio::time::{sleep, timeout, Instant};

use super::{groups, newer_stays, short, target, Open, Record, Step, Up};
use crate::fact::partners::{PartnerPaired, PartnerRefused};
use crate::server_name;
use crate::Core;

/// How long both owners have to say yes.
const TO_ANSWER: Duration = Duration::from_secs(600);
/// A stranger's time for what no person has a part in.
const PROMPT: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(10);
/// The wait after a try that failed: the first, and the longest.
const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(300);
/// A connection this old is made anew once nothing runs on it, so that its keys are not old.
const RENEW: Duration = Duration::from_secs(4 * 3600);
/// Connections at once that nobody is proven on yet: any, and those from where a partner last came from; and new ones a second.
const STRANGERS: usize = 12;
const FRIENDS: usize = 4;
/// Of those nobody is proven on, as many from one network at once.
const FROM_ONE: usize = 3;
/// A connection that stood for so long was a real one: after its end the next try is at once.
const STOOD_MS: u64 = 60_000;
const A_SECOND: u32 = 50;
/// What this owner's own no comes to.
const NO: &str = "You said no. Nothing was kept.";

/// Begin, once the daemon serves: with an identity and a name that others may be told.
pub fn start(core: &Arc<Core>) {
    if core.partners_lack().is_some() {
        return;
    }
    let me = || {
        let i = core.identity.get()?.identity.as_ref()?;
        i.shown(core.cfg.server.name.as_deref()?)
    };
    let Some(me) = me() else { return };
    if core.partners.me.set(Arc::new(me)).is_err() {
        return;
    }
    let c = core.clone();
    tokio::spawn(async move {
        c.shutdown.notified().await;
        c.partners.stop.cancel();
        let up = std::mem::take(&mut c.partners.lock().up);
        up.values().for_each(|u| u.link.close());
    });
    tokio::spawn(settle(core.clone()));
    match core.partners() {
        Ok(all) => all.iter().for_each(|r| tend(core, r)),
        Err(e) => tracing::error!(error = %format!("{e:#}"), "the partners could not be read"),
    }
    if let Some(at) = core.cfg.server.listen.clone() {
        tokio::spawn(listen(core.clone(), at));
    }
}

/// What a partner's talk posts to its place goes to the partner as its question's answer, and nobody else delivers there: so each such
/// post is done as it is written.
async fn settle(core: Arc<Core>) {
    let mut news = core.outbox.subscribe();
    loop {
        for t in core.outbox.open_targets() {
            for a in t
                .starts_with(super::PREFIX)
                .then(|| core.outbox.open_for(&t))
                .into_iter()
                .flatten()
            {
                let done = theseus_kernel::Outcome::Succeeded;
                let none = serde_json::json!({});
                let r = core.outbox.settle(
                    &a.correlation_id,
                    done,
                    Receipt::Posted,
                    None,
                    none,
                    "partners",
                );
                if let Err(e) = r {
                    tracing::warn!(error = %format!("{e:#}"), "a partner's post was not settled");
                }
            }
        }
        tokio::select! {
            r = news.changed() => if r.is_err() { return },
            () = core.partners.stop.cancelled() => return,
        }
    }
}

fn kept_alive(io: TcpStream) -> Box<dyn Stream> {
    let _ = io.set_nodelay(true);
    let alive = socket2::TcpKeepalive::new()
        .with_time(Duration::from_secs(60))
        .with_interval(Duration::from_secs(20));
    let _ = socket2::SockRef::from(&io).set_tcp_keepalive(&alive);
    Box::new(io)
}

// ---- listening ----

async fn listen(core: Arc<Core>, at: String) {
    let l = match TcpListener::bind(&at).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(at, error = %e, "other servers cannot reach this one: it does not listen");
            core.partners.lock().listens = Some(Err(format!("{at}: {e}")));
            return;
        }
    };
    let said = l.local_addr().map_or(at, |a| a.to_string());
    tracing::info!(at = %said, "listening for other servers");
    {
        let all = core.partners().unwrap_or_default();
        let mut inner = core.partners.lock();
        inner.listens = Some(Ok(said));
        for r in all {
            inner.seen.entry(r.id).or_default().from = r.from;
        }
    }
    // Who is at the door just now that nobody is proven on, by the network each comes from.
    let waiting: Arc<std::sync::Mutex<Vec<IpAddr>>> = Arc::default();
    let (strangers, friends) = (
        Arc::new(Semaphore::new(STRANGERS)),
        Arc::new(Semaphore::new(FRIENDS)),
    );
    let mut second = (Instant::now(), 0);
    loop {
        let (io, from) = tokio::select! {
            r = l.accept() => match r {
                Ok(r) => r,
                // Out of files, say: not a loop that turns as fast as it can.
                Err(_) => { sleep(FIRST).await; continue }
            },
            () = core.partners.stop.cancelled() => return,
        };
        if second.0.elapsed() > FIRST {
            second = (Instant::now(), 0);
        }
        second.1 += 1;
        let ip = from.ip().to_canonical();
        let friend = core
            .partners
            .lock()
            .seen
            .values()
            .any(|s| s.from == Some(ip));
        let place = friend
            .then(|| friends.clone().try_acquire_owned().ok())
            .flatten();
        let place = place.or_else(|| strangers.clone().try_acquire_owned().ok());
        let house = super::house(ip);
        let many = {
            let all = waiting.lock().unwrap_or_else(|e| e.into_inner());
            all.iter().filter(|i| **i == house).count() >= FROM_ONE
        };
        let fits = friend || (second.1 <= A_SECOND && !many);
        let Some(place) = place.filter(|_| fits) else {
            core.sent_away("busy", ip);
            continue;
        };
        waiting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(house);
        let waiting = waiting.clone();
        let core = core.clone();
        tokio::spawn(async move {
            let me = core
                .partners
                .me
                .get()
                .expect("it listens with an identity")
                .clone();
            let came = timeout(PROMPT, me.take(kept_alive(io))).await;
            {
                let mut all = waiting.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(n) = all.iter().position(|i| *i == house) {
                    all.swap_remove(n);
                }
            }
            drop(place);
            match came {
                Ok(Ok((line, peer))) => came_in(&core, &me, line, peer, ip).await,
                _ => core.sent_away("not proven", ip),
            }
        });
    }
}

/// Somebody at the door, with both keys proven: let in, asked about, or sent away with a word.
async fn came_in(core: &Arc<Core>, me: &Me, line: Line, peer: Peer, ip: IpAddr) {
    let sha256 = hex::encode(peer.id);
    let known = core.partner(&short(&sha256)).filter(|r| r.sha256 == sha256);
    let why = match (peer.kind, known) {
        _ if peer.id == me.id() => Said::Name,
        // By the rules that anybody can read. What this server and its owner are called is asked further down alone: of a partner, or once
        // the try is counted, or a stranger could guess names here as fast as he connects.
        _ if server_name::may_be_called(&peer.name, &sha256).is_err() => Said::Name,
        (Kind::Known, None) => Said::Unknown,
        (Kind::Known, Some(_)) if core.partner_may_be_called(&peer.name, &sha256).is_err() => {
            Said::Name
        }
        (Kind::Known, Some(r)) => {
            let line = match timeout(PROMPT, me.let_in(line)).await {
                Ok(Ok(line)) => line,
                _ => return,
            };
            core.partner_came_from(&r, ip);
            let r = core.partner_named(r, &peer.name);
            if let Ok(link) = Link::begin(line, served(core, &r.id, None)).await {
                joined(core, &r, link);
            }
            return;
        }
        (Kind::Asks, _) => {
            let now = now_unix_ms();
            let may = {
                let mut inner = core.partners.lock();
                inner.open.is_none() && inner.strangers.may_ask(ip, now)
            };
            if may && core.partner_may_be_called(&peer.name, &sha256).is_err() {
                Said::Name
            } else if may {
                let heard = timeout(PROMPT, me.hear(line, peer)).await;
                match heard {
                    Ok(Ok(p)) => {
                        open(core, p, Ok(ip));
                    }
                    // It has had this server's sealed number, and went: that is a try, and it has no other for an hour.
                    _ => {
                        core.partners.lock().strangers.no(ip, now);
                        core.sent_away("went away before the code", ip);
                    }
                }
                return;
            } else {
                Said::Later
            }
        }
    };
    core.sent_away(
        match why {
            Said::Name => "its name",
            Said::Unknown => "not a partner",
            _ => "another asks, or too often",
        },
        ip,
    );
    line.refuse(why).await;
}

// ---- trying ----

/// Try `r` at its address for as long as it is a partner, whenever no connection stands.
fn tend(core: &Arc<Core>, r: &Record) {
    core.place_partner(r);
    if !core.partners.lock().tended.insert(r.id.clone()) {
        return;
    }
    let (core, id) = (core.clone(), r.id.clone());
    tokio::spawn(async move {
        let stop = core.partners.stop.clone();
        tokio::select! {
            () = tending(&core, &id) => {}
            () = stop.cancelled() => {}
        }
        core.partners.lock().tended.remove(&id);
    });
}

/// Until `link` has ended or there is other news: whether it still stands, or stood long enough to have been a real one.
async fn stood(core: &Core, id: &str, link: &Link, news: &mut watch::Receiver<u64>) -> bool {
    tokio::select! {
        () = link.ended() => core.partners.lock().seen.entry(id.into()).or_default().reached_ms = Some(now_unix_ms()),
        () = sleep(RENEW), if link.opened => if link.busy() == 0 { link.close() },
        _ = news.changed() => {}
    }
    let since = (core.partners.lock().up.get(id)).map_or(0, |u| u.since_ms);
    link.is_up() || since + STOOD_MS < now_unix_ms()
}

async fn tending(core: &Arc<Core>, id: &str) {
    let mut news = core.partners.changes();
    let mut wait = FIRST;
    while let Some(r) = core.partner(id) {
        news.borrow_and_update();
        if let Some(link) = core.partners.link_of(id) {
            if stood(core, id, &link, &mut news).await {
                wait = FIRST;
                continue;
            }
            // It let in and closed: not at once again, or the two would do nothing else.
            tokio::select! {
                () = sleep(wait) => wait = (wait * 2).min(LONGEST),
                _ = news.changed() => {}
            }
            continue;
        }
        let Some(at) = r.address.clone() else {
            let _ = news.changed().await;
            continue;
        };
        match reach(core, &r, &at).await {
            Ok(()) if core.partners.link_of(id).is_some() => continue,
            // It was there, and its line is gone already: a try that failed. The news of that line is no reason to try at once.
            Ok(()) => {
                news.borrow_and_update();
                (core.partners).failed(id, "it let this server in and went away at once");
            }
            Err(why) => {
                tracing::debug!(partner = %r.name, why = %why, "a partner was not reached");
                core.partners.failed(id, &why);
            }
        }
        // Two that try each other at once do not stay in step.
        let odd = Duration::from_millis(rand::random_range(0..=wait.as_millis() as u64 / 2));
        tokio::select! {
            () = sleep(wait + odd) => wait = (wait * 2).min(LONGEST),
            _ = news.changed() => wait = FIRST,
        }
    }
}

async fn dialed(at: &str) -> Result<Box<dyn Stream>, String> {
    match timeout(CONNECT, TcpStream::connect(at)).await {
        Ok(Ok(io)) => Ok(kept_alive(io)),
        Ok(Err(e)) => Err(format!("nothing answers at {at} ({})", e.kind())),
        Err(_) => Err(format!("nothing answers at {at}")),
    }
}

/// One try: the partner is there, it is the one it was paired as, and the line stands.
async fn reach(core: &Arc<Core>, r: &Record, at: &str) -> Result<(), String> {
    let me = core
        .partners
        .me
        .get()
        .ok_or("this server has no identity")?;
    let whole = |h: &str| -> Option<[u8; 32]> { hex::decode(h).ok()?.try_into().ok() };
    let (Some(id), Some(key)) = (whole(&r.sha256), whole(&r.key)) else {
        return Err("what is kept of it does not read: pair the two again".into());
    };
    let io = dialed(at).await?;
    let (line, peer) = match me.open(io, id, key).await {
        Ok(there) => there,
        Err(e @ theseus_mcp::link::End::Refused(Said::Unknown)) if !r.proven => {
            // The pairing broke at its very last word: the other one has no record, so this one keeps none.
            let _ = core.partner_ended(r, "the pairing was never done at the other end");
            return Err(e.to_string());
        }
        Err(e) => return Err(e.to_string()),
    };
    core.partner_may_be_called(&peer.name, &r.sha256)?;
    let r = core.partner_named(r.clone(), &peer.name);
    let link = Link::begin(line, served(core, &r.id, None)).await;
    joined(core, &r, link.map_err(|e| e.to_string())?);
    Ok(())
}

/// A connection to `r` stands. If another does already, both ends keep the same one of the two.
fn joined(core: &Arc<Core>, r: &Record, link: Link) {
    let link = Arc::new(link);
    let now = now_unix_ms();
    let lower = core.own_sha256().is_some_and(|own| own < r.sha256);
    let mut inner = core.partners.lock();
    // Ended while the connection was being made: then there is none.
    if core.partner(&r.id).is_none() {
        link.close();
        return;
    }
    let old = inner.up.get(&r.id).filter(|u| u.link.is_up()).cloned();
    let stays = old
        .as_ref()
        .is_none_or(|o| newer_stays(link.opened, o.link.opened, lower));
    let same_end = old.as_ref().is_some_and(|o| o.link.opened == link.opened);
    if stays {
        let up = Up {
            link: link.clone(),
            since_ms: now,
        };
        inner.up.insert(r.id.clone(), up);
    }
    let seen = inner.seen.entry(r.id.clone()).or_default();
    (seen.reached_ms, seen.failed) = (Some(now), None);
    if same_end {
        seen.pushed.push_back(now);
        seen.pushed.retain(|t| t + 600_000 > now);
    }
    // One server would not do that: it opens a connection only when it has none.
    let two = same_end
        && seen.pushed.len() >= 5
        && seen.two_told.is_none_or(|t| t + super::HOUR_MS < now);
    if two {
        seen.two_told = Some(now);
    }
    drop(inner);
    match (stays, old) {
        (true, Some(old)) => old.link.retire(),
        (false, _) => link.retire(),
        _ => {}
    }
    if two {
        core.two_of(r);
    }
    core.partners.tell();
}

// ---- being paired ----

/// Ask the server at `at` to be paired, as far as the code both owners see.
pub(crate) async fn connect(core: &Arc<Core>, at: &str) -> Result<PartnerAsked, String> {
    if let Some(why) = core.partners_lack() {
        return Err(format!("This server cannot be paired: {why}."));
    }
    let me = core
        .partners
        .me
        .get()
        .ok_or("This server is still starting.")?;
    if core.partners.lock().open.is_some() {
        return Err("There is a request already: `theseus partner wait` shows it.".into());
    }
    let io = dialed(at).await?;
    let mut not = None;
    let fits = |p: &Peer| {
        not = core
            .partner_may_be_called(&p.name, &hex::encode(p.id))
            .err();
        not.is_none()
    };
    let p = me.ask_to_pair(io, fits).await;
    // The owner here is told which name it is that does not do: the other server's.
    let p = p.map_err(|e| not.map_or_else(|| e.to_string(), |why| format!("Not asked: {why}.")))?;
    open(core, p, Err(at.into())).ok_or_else(|| "There is a request already.".into())
}

/// A request is open from now on: it came from an address, or this server sent it to one.
fn open(core: &Arc<Core>, p: Pairing, way: Result<IpAddr, String>) -> Option<PartnerAsked> {
    let asked = PartnerAsked {
        ask: format!("{:08x}", rand::random::<u32>()),
        name: p.peer.name.clone(),
        fingerprint: groups(&short(&hex::encode(p.peer.id))),
        day_usd: super::DAY_USD,
        code: p.code.clone(),
        came: way.is_ok(),
        theirs_yes: false,
        ends_at_ms: now_unix_ms() + TO_ANSWER.as_millis() as u64,
    };
    let (word, words) = mpsc::channel(1);
    let (step, steps) = watch::channel(Step::Asked);
    {
        let mut inner = core.partners.lock();
        if inner.open.is_some() {
            return None;
        }
        let asked = asked.clone();
        inner.open = Some(Open {
            asked,
            word,
            step: steps,
        });
    }
    core.partners.tell();
    let core = core.clone();
    tokio::spawn(async move {
        let from = way.clone().ok();
        let done = tokio::select! {
            r = timeout(TO_ANSWER, std::panic::AssertUnwindSafe(minded(&core, p, way, words, &step)).catch_unwind()) => match r {
                Ok(Ok(done)) => done,
                // The place is free again, whatever went wrong in there.
                Ok(Err(_)) => Err("It broke off here. Nothing was kept.".into()),
                Err(_) => Err("Ten minutes went by without both answers. Nothing was kept.".into()),
            },
            () = core.partners.stop.cancelled() => Err("This server is stopping.".into()),
        };
        {
            let mut inner = core.partners.lock();
            inner.over = inner.open.take();
            // Only his own no keeps one away: a line that broke may be tried again.
            if let (Some(ip), true) = (from, done.as_ref().is_err_and(|why| why == NO)) {
                inner.strangers.no(ip, now_unix_ms());
            }
        }
        let _ = step.send(Step::Done(done.map(Box::new)));
        core.partners.tell();
    });
    Some(asked)
}

/// Both owners' words, and then the two are paired. Whatever goes wrong before leaves nothing at either end.
async fn minded(
    core: &Arc<Core>,
    mut p: Pairing,
    way: Result<IpAddr, String>,
    mut words: mpsc::Receiver<bool>,
    step: &watch::Sender<Step>,
) -> Result<Record, String> {
    let gone = |e: theseus_mcp::link::End| format!("Not connected: {e}. Nothing was kept.");
    if way.is_err() {
        tokio::select! {
            r = p.their_yes() => r.map_err(gone)?,
            _ = words.recv() => { p.no().await; return Err(NO.into()) }
        }
        let _ = step.send(Step::TheirsYes);
        core.partners.tell();
    }
    let yes = tokio::select! {
        e = p.gone() => return Err(gone(e)),
        w = words.recv() => w == Some(true),
    };
    if !yes {
        p.no().await;
        return Err(NO.into());
    }
    let own = core.own_sha256().unwrap_or_default();
    let peer = p.peer.clone();
    match way {
        Ok(ip) => {
            let r = Record {
                proven: true,
                from: Some(ip),
                ..Record::new(&peer, own, None)
            };
            let line = p.first_yes().await.map_err(gone)?;
            let (first, asked) = watch::channel(false);
            let link = Link::begin(line, served(core, &r.id, Some(first)))
                .await
                .map_err(gone)?;
            // Its first question: it has its record, so this one may keep its own.
            let mut asked = asked;
            let there = timeout(PROMPT, asked.wait_for(|a| *a))
                .await
                .is_ok_and(|r| r.is_ok());
            if !there {
                link.close();
                return Err(
                    "Not connected: the other server went away at the very end. Nothing was kept."
                        .into(),
                );
            }
            core.partners
                .lock()
                .seen
                .entry(r.id.clone())
                .or_default()
                .from = Some(ip);
            paired(core, &r, link)
        }
        Err(at) => {
            let mut r = Record::new(&peer, own, Some(at));
            let line = p.last_yes().await.map_err(gone)?;
            let keep = |r: &Record| {
                core.keep_partner::<PartnerPaired<'_>>(r, None)
                    .map_err(|e| format!("It could not be kept: {e:#}"))
            };
            keep(&r)?;
            let first = async {
                let link = Link::begin(line, served(core, &r.id, None)).await?;
                link.ask("server/discover", &serde_json::json!({})).await?;
                Ok(link)
            };
            let link = match timeout(CONNECT, first)
                .await
                .unwrap_or_else(|_| Err(late()))
            {
                Ok(link) => link,
                Err(e) => {
                    let _ = core.partner_ended(&r, "the pairing broke at its end");
                    return Err(gone(e));
                }
            };
            r.proven = true;
            paired(core, &r, link)
        }
    }
}

fn late() -> theseus_mcp::link::End {
    theseus_mcp::link::End::Broke("it did not answer in time".into())
}

fn paired(core: &Arc<Core>, r: &Record, link: Link) -> Result<Record, String> {
    let row = PartnerPaired {
        id: &r.id,
        name: &r.name,
    };
    if let Err(e) = core.keep_partner(r, Some(&row)) {
        link.close();
        return Err(format!("It could not be kept: {e:#}"));
    }
    // Its place first: the tools that fit a partner, before it can ask anything.
    core.place_partner(r);
    joined(core, r, link);
    tend(core, r);
    Ok(r.clone())
}

/// What answers a partner on its line. `first` is told of its first question, which a pairing waits for.
fn served(
    core: &Arc<Core>,
    id: &str,
    first: Option<watch::Sender<bool>>,
) -> theseus_mcp::link::Serve {
    let (core, id) = (Arc::downgrade(core), id.to_string());
    Arc::new(move |headers, message| {
        if let Some(f) = &first {
            f.send_replace(true);
        }
        let (core, id) = (core.upgrade(), id.clone());
        Box::pin(async move {
            match core {
                Some(core) => core.partner_served(&id, &headers, message).await,
                None => (503, serde_json::Value::Null),
            }
        })
    })
}

impl Core {
    /// `r` came from `ip`: for the door, and kept when it is another address than before.
    fn partner_came_from(&self, r: &Record, ip: IpAddr) {
        (self.partners.lock().seen.entry(r.id.clone()))
            .or_default()
            .from = Some(ip);
        if r.from != Some(ip) {
            let kept =
                self.partner_changed::<PartnerPaired<'_>>(&r.id, None, |r| r.from = Some(ip));
            if let Err(e) = kept {
                tracing::warn!(error = %format!("{e:#}"), "where a partner came from was not kept");
            }
        }
    }

    /// Whether a server with this key may come here under `name`, or why not. What its words stand under is never the owner's name, nor
    /// this server's.
    pub(crate) fn partner_may_be_called(&self, name: &str, sha256: &str) -> Result<(), String> {
        server_name::may_be_called(name, sha256)?;
        let own = self.cfg.server.name.as_deref();
        if own.is_some_and(|own| server_name::same(own, name)) {
            return Err(format!("it calls itself {name}, as this server is called"));
        }
        match self.owner_is_called(name) {
            true => Err(format!(
                "it calls itself {name}, as this server's owner is called"
            )),
            false => Ok(()),
        }
    }

    /// `r` as it calls itself now. Its owner here is told of another name, once; and a second one within a day is not taken.
    fn partner_named(&self, r: Record, name: &str) -> Record {
        let now = now_unix_ms();
        if r.name == name || r.named_at_ms.is_some_and(|at| at + super::A_DAY_MS > now) {
            return r;
        }
        let before = r.name.clone();
        let change = |r: &mut Record| {
            r.name = name.into();
            r.named_at_ms = Some(now);
        };
        match self.partner_changed::<PartnerPaired<'_>>(&r.id, None, change) {
            Ok(Some(r)) => {
                self.place_partner(&r);
                let text = crate::owner_note::note(
                    crate::owner_note::Kind::Fyi,
                    &format!("The partner {before} calls itself {name} now"),
                    &format!("Its key is the same: {}.", groups(&r.id)),
                    "Nothing, if you know why. `theseus partner end` ends the pairing.",
                );
                let told = self
                    .outbox
                    .to_operator(None, serde_json::json!({"kind": "notice", "text": text}));
                if let Err(e) = told {
                    tracing::warn!(error = %format!("{e:#}"), before, name, "a partner's new name, and nobody was told");
                }
                return r;
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "a partner's new name was not kept")
            }
        }
        r
    }

    /// One was sent away at the door: counted, and a row at most once a minute for each reason.
    fn sent_away(&self, why: &'static str, ip: IpAddr) {
        let now = now_unix_ms();
        let times = {
            let mut inner = self.partners.lock();
            let all: &mut BTreeMap<_, _> = &mut inner.refused;
            let (at, n) = all.entry(why).or_insert((0, 0));
            *n += 1;
            if *at + 60_000 > now {
                return;
            }
            *at = now;
            std::mem::take(n)
        };
        let from = ip.to_string();
        let row = PartnerRefused {
            why,
            from: &from,
            times,
        };
        let row = crate::fact::row(&row, None, None).and_then(|r| self.store.append(&[r]));
        if let Err(e) = row.context("a refusal at the door was not written down") {
            tracing::warn!("{e:#}");
        }
    }

    /// Two servers show one partner's key, each pushing out the other's connection.
    fn two_of(&self, r: &Record) {
        let text = crate::owner_note::note(
            crate::owner_note::Kind::Fyi,
            &format!("Two servers say they are {}", r.name),
            "Both show its key, so one of them is a copy.",
            "End the pairing (`theseus partner end`) unless you know why, and pair the right one again once it has a key of its own.",
        );
        match self
            .outbox
            .stage_to_operator(None, serde_json::json!({"kind": "notice", "text": text}))
            .and_then(|(post, rows)| {
                self.store.append(&rows)?;
                self.outbox.posted(&post);
                Ok(())
            }) {
            Ok(()) => {}
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), partner = %r.name, "two servers with one key, and nobody was told")
            }
        }
    }

    /// A partner's talk has its place from the frame that opens it.
    pub(crate) fn partner_place(
        &self,
        session: &str,
        id: &str,
    ) -> Result<theseus_store::NewRecord> {
        self.outbox.task_record(session, &target(id))
    }
}
