//! What is looked at before the owner is asked about a branch that was handed in: the commit itself, by the readings the join
//! makes of its own changes. The builder's words are taken as words, and say so on the card.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use base64::Engine as _;
use theseus_protocol::handed::{GuardedWords, SelfHandInParams, SelfHandInResult};

use super::asked::Asker;
use super::{Book, Handed, Offered, Step};
use crate::approval::{Answerer, Refusal, Surface};
use crate::rpc::Core;
use crate::rsi::backlog::BadItem;
use crate::rsi::changes;
use crate::rsi::join::contribute::card::{Ask, Card};
use crate::rsi::join::contribute::ours::Installs;
use crate::rsi::join::contribute::road::Road;
use crate::rsi::join::contribute::{private, push, sending, Kept};
use crate::rsi::join::{blocking, dependencies, git, keel, remote_of, short};
use crate::rsi::revert::UNDOES;
use crate::rsi::signers;
use crate::rsi::tree::Place;
use crate::rsi::what_why::{self, Lines};

/// The largest bundle, in base64.
const BUNDLE: usize = 12 * 1024 * 1024;
/// The largest file in any of its commits: main keeps every one for good.
const LARGEST: &str = "2m";
/// How long each of the builder's words may be.
const LINE: usize = 120;
const WORDS: usize = 2_000;
const REPORT: usize = 400_000;

/// Why a branch is not taken in, for whoever handed it in.
fn no<T>(why: impl Into<String>) -> Result<T> {
    Err(BadItem(format!("Not handed in: {}. Nothing was asked.", why.into())).into())
}

/// What was read of the commit.
struct Read {
    /// Everything of it that would be public, and the main that was read beside it.
    public: private::Parts,
    main: String,
    protected: String,
    changed: Vec<String>,
    signed: bool,
}

/// One at a time: two fetches into the clone at one moment stop each other.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Core {
    /// `self.hand_in`: look at the branch, and ask the owner about it; or say why not.
    pub async fn self_hand_in(
        self: &Arc<Self>,
        p: SelfHandInParams,
        who: &Answerer,
    ) -> Result<SelfHandInResult> {
        // Anyone's at the terminal, an agent's process too: it asks for a card, and only his press does anything. What he asked
        // Theseus for needs none, and the turn that does it lands it (`asked`).
        let of_a_job = p.from_job.as_deref().is_some_and(|j| !j.trim().is_empty())
            || who.agent.as_deref() == Some(crate::peer_proc::JOB);
        if who.surface != Surface::Cli || of_a_job {
            return Err(Refusal {
                who: who.who(),
                via: who.via(),
                why: "a branch is handed in by whoever built it, from a terminal of theirs; work that the owner asked Theseus for \
                      goes by self.land, and a change of the self loop's by self.propose_change"
                    .into(),
            }
            .into());
        }
        let p = worded(p)?;
        let lines = Lines::read(p.what_changes.as_deref(), p.why_it_matters.as_deref());
        let lines = lines.or_else(no)?.map(|l| l.scrubbed(&self.tools.scrubber));
        let (offered, code, waits) = self.handed_in(p, lines, who.who(), None).await?;
        Ok(self.handed_said(offered, code, waits))
    }

    /// Look at the commit `p` names and take it in: a builder's, which his card asks about, or work he asked for, with who
    /// called for it and the worktree it is in. What was taken in, whether a press on it takes a code, and whether it waits for Jev.
    pub(super) async fn handed_in(
        self: &Arc<Self>,
        p: SelfHandInParams,
        lines: Option<Lines>,
        by: String,
        his: Option<(Asker, PathBuf)>,
    ) -> Result<(Offered, bool, bool)> {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return no("this Theseus has no clone of its project ([self] repo)");
        };
        if !self.cfg.contribute.joins_the_root() {
            return no("this Theseus does not merge into the project's main");
        }
        let _turn = TURN.lock().await;
        let place = sending::as_sent(&self.tools.self_pr.place(&repo));
        let (asker, dir) = his.unzip();
        let (core, pl) = (self.clone(), place.clone());
        let looked = blocking(move || {
            core.handed_looked(&pl, &p, dir.as_deref())
                .map(|read| (p, read))
        });
        let (p, read) = looked.await?;
        let judged = self.handed_public(&place, &read.main, &p.commit, read.public);
        let judged = judged.await?;
        // While Jev cannot be asked it is taken in and waits: his card comes once Jev has cleared it (`handed_cleared`).
        let waits = matches!(judged, Err(Kept::Waits(_)));
        if let (Err(kept), false) = (judged, waits) {
            let gone = ["update-ref", "-d", &kept_ref(&p.commit)].map(str::to_string);
            let at = place.clone();
            blocking(move || {
                at.git(&at.repo, &gone.each_ref().map(String::as_str))
                    .map(drop)
            })
            .await?;
            let why = format!("the project is public, and {}", kept.why());
            if asker.is_some() {
                return no(why);
            }
            self.contribute_tell(
                crate::owner_note::Kind::Fyi,
                "A builder's branch was not taken in",
                kept.why(),
                "Nothing was sent. Whoever handed it in was told the same.",
            );
            return no(why);
        }
        let installs = Installs::of(
            self.cfg.self_improve.install,
            self.root_install_applies().await,
        );
        let offered = Offered {
            id: 0,
            report: String::new(),
            name: p.name,
            commit: p.commit,
            by,
            title: p.title,
            what: p.what,
            lines,
            guarded: p.guarded,
            tests: p.tests,
            review: p.review,
            changed: read.changed,
            installs,
            signed: read.signed,
            by_his_request: asker,
        };
        let code = !read.protected.is_empty() && !offered.signed;
        let offered = self.handed_admitted(&place, offered, (read.protected, waits), &p.report)?;
        Ok((offered, code, waits))
    }

    /// What whoever handed `offered` in reads.
    fn handed_said(&self, offered: Offered, code: bool, waits: bool) -> SelfHandInResult {
        let halted = crate::rsi::join::refused(self)
            .map(|why| format!(" It is merged once this clears: {why}."))
            .unwrap_or_default();
        let card = match waits {
            true => "Jev has not judged yet whether it may be public and is asked again by itself: the owner gets one card, once he has cleared it, about",
            false => "the owner has one card about",
        };
        SelfHandInResult {
            words: format!(
                "Handed in: {card} {} at {}. {}{halted}\n`theseus self handed` says how it stands.",
                offered.name,
                short(&offered.commit),
                match code {
                    true => "His Approve takes the code from his authenticator app.",
                    false => "His Approve is a plain press.",
                }
            ),
            name: offered.name,
            commit: offered.commit,
            code,
        }
    }

    /// The commits fetched and read: what his card says of them, or why there is none.
    /// `dir` is the worktree that holds the commit, when it is work that he asked for.
    fn handed_looked(&self, p: &Place, h: &SelfHandInParams, dir: Option<&Path>) -> Result<Read> {
        let remote = remote_of(&self.cfg);
        let Some(url) = Road::of(&self.cfg, p, &remote)?.and_then(|l| l.own) else {
            return no("this Theseus does not merge into the project's main");
        };
        git::fetch(p, &remote)?;
        let main = git::main_of(p, &remote)?;
        if signers::signs(p, &main)? != Some(true) {
            return no(signers::NOT_LISTED);
        }
        fetched(p, h, &url, dir)?;
        let kept = |why: String| -> Result<Read> {
            let _ = p.git(&p.repo, &["update-ref", "-d", &kept_ref(&h.commit)]);
            no(why)
        };
        if git::holds(p, &main, &h.commit)? {
            return kept("main holds this commit already".into());
        }
        if let Some(why) = odd(p, &main, &h.commit)? {
            return kept(why);
        }
        // Of what he asked for only a conflict is his builder's: main is merged in again by itself (`asked::with_main`).
        let fits = match dir {
            Some(_) => git::dry_run(p, &main, &h.commit)?,
            None => keel::fits(p, &main, &h.commit)?,
        };
        if let Err(why) = fits {
            return kept(format!(
                "it does not go into main of now ({}): {why}. Merge main into it and hand it in again",
                short(&main)
            ));
        }
        let message = super::land::message(&h.name, &h.title, dir.is_some());
        let public = match parts(p, &main, &h.commit, &message)? {
            Ok(public) => public,
            Err(why) => return kept(why),
        };
        let from = git::merge_base(p, &main, &h.commit)?;
        let paths: Vec<String> = (git::paths(p, &main, &h.commit)?.into_iter())
            .map(|(_, path)| path)
            .collect();
        let mut hits = keel::classify(&paths, &git::diff(p, &main, &h.commit, 0)?);
        hits.extend(dependencies::hits(p, &from, &h.commit)?);
        hits.extend(keel::keel_guard(p, &p.repo, &main, &from, &h.commit)?);
        if let Some(why) = keel::unread(&hits) {
            return kept(why.to_string());
        }
        let alone = keel::unsigned_alone(&hits).join(", ");
        if !alone.is_empty() {
            return kept(format!(
                "it changes what only the owner's 1Password signature passes, and is not signed for it: {alone}. Hand in the \
                 signed branch"
            ));
        }
        // Every guarded file in the builder's words, and no file in them that is not changed.
        let found = keel::guarded_files(&hits);
        let worded = |f: &str| h.guarded.iter().any(|g| g.path == f);
        let silent: Vec<&str> = (found.iter().map(String::as_str))
            .filter(|f| !worded(f))
            .collect();
        if !silent.is_empty() && dir.is_none() {
            return kept(format!(
                "`guarded` says nothing of a guarded file it changes: {}",
                silent.join(", ")
            ));
        }
        if let Some(g) = h.guarded.iter().find(|g| !paths.contains(&g.path)) {
            return kept(format!(
                "`guarded` names {}, which it does not change",
                g.path
            ));
        }
        Ok(Read {
            public,
            signed: keel::all_signed(&hits),
            protected: keel::card_lines(&hits),
            changed: (keel::tests_named(p, &main, &from, &h.commit)?.into_iter())
                .map(|t| t.said)
                .collect(),
            main,
        })
    }

    /// Whether `parts`, all of the handed-in `commit` that would be public on `main`, may be.
    async fn handed_public(
        self: &Arc<Self>,
        p: &Place,
        main: &str,
        commit: &str,
        parts: private::Parts,
    ) -> Result<Result<(), Kept>> {
        self.contribute_private(private::Leaving {
            parts,
            goes_as: private::CHANGE,
            at: Some((p.clone(), main.to_string())),
            of: commit.to_string(),
            called: Some("a builder's branch".into()),
            ..private::Leaving::default()
        })
        .await
    }

    /// The same, asked again before his card and right before its merge is made: main may have moved, and a card may be older than the
    /// question.
    pub(super) async fn handed_still_public(
        self: &Arc<Self>,
        p: &Place,
        main: &str,
        o: &Offered,
    ) -> Result<Result<(), Kept>> {
        let p = sending::as_sent(p);
        let (at, m, c) = (p.clone(), main.to_string(), o.commit.clone());
        let message = o.message();
        match blocking(move || parts(&at, &m, &c, &message)).await? {
            Ok(all) => self.handed_public(&p, main, &o.commit, all).await,
            Err(why) => Ok(Err(Kept::Holds(why))),
        }
    }

    /// `o` taken in: what waits by its name is taken back, its report is kept, it stands in the book, and he is asked, unless it
    /// `waits` for Jev. One hand-in at a time.
    fn handed_admitted(
        &self,
        p: &Place,
        mut o: Offered,
        (protected, waits): (String, bool),
        report: &str,
    ) -> Result<Offered> {
        let _one = one();
        self.handed_replaces(&o)?;
        let last = (Book::read(&self.store)?.handed.iter())
            .map(|h| h.offered.id)
            .max();
        let now = theseus_protocol::now_unix_ms();
        o.id = now.max(last.unwrap_or(0) + 1);
        let his = o.by_his_request.is_some();
        if !his {
            o.report = kept_report(p, &o, report)?;
        }
        let h = Handed {
            offered: o.clone(),
            protected,
            at_ms: now,
            step: if his { Step::Agreed } else { Step::Open },
            merge: None,
            installs: false,
            live: false,
        };
        Book::update(&self.store, vec![], |b| b.handed.push(h.clone()))?;
        if !waits && !his {
            self.handed_ask_held(&h)?;
        }
        Ok(o)
    }

    /// The card that waits for an earlier commit by this name is taken back. One he said yes to goes on, and this one waits.
    fn handed_replaces(&self, o: &Offered) -> Result<()> {
        for h in Book::read(&self.store)?.handed {
            if h.offered.name != o.name || h.step.over() {
                continue;
            }
            let busy = format!(
                "he said yes to {} by this name already, and it is being merged: wait for its end (`theseus self handed`)",
                short(&h.offered.commit)
            );
            match &h.step {
                Step::Asked(q) => {
                    let why = "another commit was handed in by its name; a new card asks";
                    // His no is read by the next pass; whatever he said, that card is over.
                    if !self.contribute_supersede(q, why)?
                        && matches!(
                            self.contribute_stands(q)?,
                            crate::rsi::join::contribute::card::Stands::Yes(_)
                        )
                    {
                        return no(busy);
                    }
                }
                Step::Agreed => return no(busy),
                _ => {}
            }
            self.handed_kept(&h.offered, vec![], |h| h.step = Step::Replaced)?;
        }
        Ok(())
    }

    /// Ask his card about `h`, or find the one that asks it already.
    pub(super) fn handed_ask(&self, h: &Handed) -> Result<()> {
        // The pass and whoever hands in may both come to it: one card.
        let _one = one();
        self.handed_ask_held(h)
    }

    /// The changes in the branch `h`, for its card: none listed where it is one.
    fn handed_goes_in(&self, h: &Handed) -> String {
        let read = || {
            let repo = self.cfg.self_improve.repo.as_deref();
            let place = self.tools.self_pr.place(repo.context("there is no clone")?);
            let main = git::main_of(&place, &remote_of(&self.cfg))?;
            self.changes_in(&place, &main, &h.offered.commit)
        };
        // Its git and its reads are for a thread that may wait.
        match theseus_store::blocking(read) {
            Ok(all) if all.len() < 2 => String::new(),
            Ok(all) => format!("\n\n{}", changes::listed("What goes in with it", &all)),
            Err(e) => format!("\n\n{}", changes::unread(&e)),
        }
    }

    fn handed_ask_held(&self, h: &Handed) -> Result<()> {
        let now = Book::read(&self.store)?
            .of(h.offered.id)
            .map(|h| h.step.clone());
        if now.as_ref() != Some(&h.step) {
            return Ok(());
        }
        let card = card(h, &self.handed_goes_in(h));
        let q = match self.contribute_asked(&card)? {
            Some(q) => q,
            None => self.contribute_ask(&card)?,
        };
        self.handed_kept(&h.offered, vec![], |h| h.step = Step::Asked(q))
    }
}

/// Held while a branch is taken in, while its card is asked, and while his answer is read: one at a time.
pub(super) fn one() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A title as main will have it, or why it is none.
pub(super) fn title(t: &str) -> Result<String> {
    let words = plain(t);
    let t = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.is_empty() || t.chars().count() > LINE {
        true => no(format!(
            "`title` is to say something, in {LINE} characters at most"
        )),
        false => Ok(t),
    }
}

/// The builder's words as they may stand on a card, or why not.
fn worded(mut p: SelfHandInParams) -> Result<SelfHandInParams> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-/".contains(c);
    p.name = p.name.trim().to_string();
    if p.name.is_empty() || p.name.len() > 60 || !p.name.chars().all(ok) {
        return no("`name` is small letters, digits, `-` and `/`, 60 at most");
    }
    p.commit = p.commit.trim().to_ascii_lowercase();
    if p.commit.len() != 40 || !p.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return no("`commit` is the whole id of the commit, 40 digits");
    }
    if p.bundle.is_some() == p.branch.is_some() {
        return no("give the commits either as `bundle` or as the pushed `branch`");
    }
    let name_ok = |b: &str| {
        !b.starts_with('-')
            && b.chars()
                .all(|c| ok(c.to_ascii_lowercase()) || "._".contains(c))
    };
    if p.branch
        .as_deref()
        .is_some_and(|b| b.is_empty() || !name_ok(b))
    {
        return no("`branch` is no branch's name");
    }
    p.title = title(&p.title)?;
    let mut each = vec![("what", &mut p.what, WORDS)];
    each.push(("tests", &mut p.tests, WORDS));
    each.push(("review", &mut p.review, WORDS));
    for (field, text, most) in each {
        *text = plain(text).trim().to_string();
        if text.is_empty() || text.chars().count() > most {
            return no(format!(
                "`{field}` is to say something, in {most} characters at most"
            ));
        }
    }
    for g in &mut p.guarded {
        *g = GuardedWords {
            path: g.path.trim().to_string(),
            words: plain(&g.words)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        };
        if g.words.is_empty() || g.words.chars().count() > 500 {
            return no(format!(
                "say of {} what changes, in 500 characters at most",
                g.path
            ));
        }
    }
    if p.report.trim().is_empty() || p.report.len() > REPORT {
        return no("`report` is the builder's whole report");
    }
    Ok(p)
}

/// `s` with nothing in it that does not show.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || !super::super::takes::look::shows_not(*c))
        .collect()
}

/// The ref a handed-in commit is kept under.
pub(super) fn kept_ref(commit: &str) -> String {
    format!("refs/theseus/handed/{commit}")
}

/// Fetch the commit of `h`, from its bundle or from the project at `url`: that one, or nothing.
fn fetched(p: &Place, h: &SelfHandInParams, url: &str, dir: Option<&Path>) -> Result<()> {
    let to = kept_ref(&h.commit);
    let held = p.gates().join(format!("handed-{}.bundle", h.commit));
    let (from, of) = match (&h.bundle, &h.branch) {
        _ if dir.is_some() => {
            let dir = dir.unwrap_or(&p.repo).to_string_lossy().into_owned();
            (dir, "HEAD".to_string())
        }
        (Some(b), _) => {
            if b.len() > BUNDLE {
                return no("the bundle is too large: push the branch and name it instead");
            }
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b.trim()) else {
                return no("`bundle` is no base64");
            };
            std::fs::create_dir_all(p.gates())?;
            std::fs::write(&held, bytes)?;
            let at = held.to_string_lossy().into_owned();
            let heads = p.git(&p.repo, &["bundle", "list-heads", &at])?;
            let said = String::from_utf8_lossy(&heads.stdout).into_owned();
            let of = (said.lines().filter_map(|l| l.split_once(' ')))
                .find(|(c, _)| *c == h.commit)
                .map(|(_, r)| r.trim().to_string());
            let Some(of) = of.filter(|_| heads.status.success()) else {
                let _ = std::fs::remove_file(&held);
                return no("the bundle names no branch at that commit");
            };
            (at, of)
        }
        (None, Some(b)) => {
            crate::rsi::join::contribute::road::as_written(p, url)?;
            (url.to_string(), format!("refs/heads/{b}"))
        }
        (None, None) => return no("there are no commits in it"),
    };
    let spec = format!("+{of}:{to}");
    // Its objects are checked as they come, and nothing of the clone's settings adds another ref.
    let args = [
        "-c",
        "fetch.fsckObjects=true",
        "fetch",
        "-q",
        "--no-tags",
        "--no-recurse-submodules",
        "--refmap=",
        &from,
        &spec,
    ];
    let own = crate::rsi::watch::DaemonGit::before(&p.repo, &args);
    let o = push::within(p.git_command(&p.repo, &args)?);
    if let Some(own) = own {
        own.done(o.as_ref().is_ok_and(|o| o.status.success()));
    }
    let _ = std::fs::remove_file(&held);
    if !o?.status.success() {
        return no(
            "the commits could not be fetched: a bundle holds everything main of today does not (`git bundle create F \
             origin/main..BRANCH`), and a branch is pushed",
        );
    }
    let got = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{to}^{{commit}}")],
    )?;
    if got != h.commit {
        let _ = p.git(&p.repo, &["update-ref", "-d", &to]);
        return no(format!(
            "the branch is at {}, not at that commit",
            short(&got)
        ));
    }
    Ok(())
}

/// What no branch may bring, in any of its commits: a file that is too large, a link or another repository.
fn odd(p: &Place, main: &str, commit: &str) -> Result<Option<String>> {
    let range = format!("{main}..{commit}");
    let filter = format!("--filter=blob:limit={LARGEST}");
    let args = [
        "rev-list",
        "--objects",
        &filter,
        "--filter-print-omitted",
        &range,
    ];
    if (p.git_ok(&p.repo, &args)?.lines()).any(|l| l.starts_with('~')) {
        return Ok(Some(
            "one of its commits holds a file of more than two megabytes".into(),
        ));
    }
    let args = [
        "log",
        "--format=",
        "--raw",
        "-m",
        "--no-renames",
        "--abbrev=40",
        &range,
    ];
    let odd = p.git_ok(&p.repo, &args)?;
    let brings = |l: &str| {
        let mode = l.split_whitespace().nth(1).unwrap_or_default();
        l.starts_with(':') && !matches!(mode, "100644" | "100755" | "000000")
    };
    Ok((odd.lines().any(brings))
        .then(|| "one of its commits brings a link or another repository".to_string()))
}

/// [`parts_of`]; what is no text is a reason like any other.
fn parts(
    p: &Place,
    main: &str,
    commit: &str,
    merge: &str,
) -> Result<Result<Vec<(String, String)>, String>> {
    match parts_of(p, main, commit, merge) {
        Err(e) if e.is::<sending::Unfit>() => Ok(Err(NO_TEXT.into())),
        read => read,
    }
}

const NO_TEXT: &str =
    "one of its commits brings a file that is no text, and what cannot be read is not made public";

/// Everything of the branch that would be public, in named parts: the merge's own message, each commit's message and who made it, the
/// paths, and what each file gains. Or why it cannot be read whole, or what its words would do on main.
fn parts_of(
    p: &Place,
    main: &str,
    commit: &str,
    merge: &str,
) -> Result<Result<Vec<(String, String)>, String>> {
    let range = format!("{main}..{commit}");
    // Byte for byte: what is no text cannot be judged.
    let exact = |args: &[&str]| sending::exact(p, args);
    let said = exact(&["log", "-z", "--format=%H%n%B", &range])?;
    let mut all = vec![("its title".to_string(), merge.to_string())];
    all.extend(
        (said.split('\0'))
            .filter_map(|m| m.split_once('\n'))
            .map(|(c, m)| (format!("the message of {}", short(c)), m.to_string())),
    );
    // An undo is found by these words (`revert`): in a message that undoes nothing they would stop the real one.
    if let Some((at, _)) = all.iter().find(|(_, m)| m.contains(UNDOES)) {
        return Ok(Err(format!(
            "{at} holds the words `{UNDOES}`, by which a real undo is found"
        )));
    }
    // Who made each commit, where main has nobody of that name and address yet.
    let who = |of: &str| -> Result<std::collections::BTreeSet<String>> {
        let of = ["log", "--format=%an <%ae>%n%cn <%ce>", of];
        // Main's own are public, whatever they are written in.
        let said = match of[2] == main {
            true => p.git_ok(&p.repo, &of)?,
            false => exact(&of)?,
        };
        Ok(said.lines().map(str::to_string).collect())
    };
    let known = who(main)?;
    let mut names = who(&range)?;
    // And who makes the merge.
    let (name, address) = p.identity();
    names.insert(format!("{name} <{address}>"));
    all.extend(
        (names.into_iter())
            .filter(|w| !known.contains(w))
            .map(|w| ("who made its commits".to_string(), w)),
    );
    // What the branch comes to, and each commit's own lines, since main keeps every one: also what a later one takes out again,
    // and what a merge brought that neither side had.
    let log = |kind: &[&str]| {
        let mut args = vec!["-c", "core.quotePath=false", "log", "--format=", "-U0"];
        args.extend_from_slice(kind);
        args.extend_from_slice(&[
            "--no-color",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            &range,
        ]);
        exact(&args)
    };
    let whole = format!("{main}...{commit}");
    let whole = [
        "-c",
        "core.quotePath=false",
        "diff",
        "-U0",
        "--no-color",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        &whole,
    ];
    for diff in [
        exact(&whole)?,
        log(&["-p", "--no-merges"])?,
        log(&["-c", "--merges"])?,
    ] {
        match gained(&diff) {
            Some(more) => all.extend(more),
            None => {
                return Ok(Err(NO_TEXT.into()));
            }
        }
    }
    Ok(Ok(all))
}

/// What each file gains in `diff`, git's own words of one or of several commits, a merge's (`-c`) too; none where a file came that is
/// no text.
fn gained(diff: &str) -> Option<Vec<(String, String)>> {
    let mut all: Vec<(String, String)> = vec![];
    // Within a file's heading, and how many parents a line's marks are for.
    let (mut heading, mut parents) = (true, 1);
    // By the line feed alone, as in `sending::added`.
    for l in diff.split('\n') {
        if l.starts_with("diff --") {
            heading = true;
            all.push((private::PATH.into(), format!("{l}\n")));
        } else if l.starts_with("@@") {
            heading = false;
            parents = l.bytes().take_while(|b| *b == b'@').count() - 1;
        } else if heading {
            if l.starts_with("Binary files ") && !l.ends_with(" and /dev/null differ") {
                return None;
            }
            if let Some(f) = l.strip_prefix("+++ ") {
                let f = f.trim_matches('"');
                let f = f.strip_prefix("b/").unwrap_or(f);
                all.push((format!("{}{f}", private::ADDED), String::new()));
            }
        } else if l.len() >= parents && l.bytes().take(parents).all(|b| b == b'+') {
            if let Some((_, text)) = all.last_mut() {
                // Marks, each one byte.
                text.push_str(&l[parents..]);
                text.push('\n');
            }
        }
    }
    Some(all)
}

/// The builder's report, kept beside the loop's own under a name no other hand-in has, with every test the commit takes out or
/// changes: where.
fn kept_report(p: &Place, o: &Offered, report: &str) -> Result<String> {
    std::fs::create_dir_all(p.reports())?;
    let name = o.name.replace('/', "-");
    let at = (p.reports()).join(format!("handed-{name}-{}-{}.md", short(&o.commit), o.id));
    let tests: String = o.changed.iter().map(|t| format!("- {t}\n")).collect();
    let tests = match tests.is_empty() {
        true => "None.\n".to_string(),
        false => tests,
    };
    let text = format!(
        "{}\n\n---\n\nWritten by Theseus, from commit {} itself: the tests it takes out or changes.\n\n{tests}",
        report.trim_end(),
        o.commit
    );
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&at)
        .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
        .context("the report could not be kept")?;
    Ok(at.to_string_lossy().into_owned())
}

/// The builder's words set apart from the code's own.
fn quoted(s: &str) -> String {
    let lines: Vec<String> = s.lines().map(|l| format!("> {l}")).collect();
    lines.join("\n")
}

/// The most changed tests a card names.
const TESTS: usize = 12;

/// The card about `h`, with the list of what `goes_in`.
pub(super) fn card(h: &Handed, goes_in: &str) -> Card {
    let o = &h.offered;
    let touches = match (h.protected.trim().is_empty(), o.signed) {
        (true, _) => "It changes nothing guarded.".to_string(),
        (false, true) => format!(
            "It changes guarded code, and your signature is on this commit for all of it. A press is enough.\n{}",
            h.protected.trim_end()
        ),
        (false, false) => format!(
            "It changes guarded code. Approve asks for the code from your authenticator app; with it your yes stands for \
             your signature on each of these, for this commit only:\n{}",
            h.protected.trim_end()
        ),
    };
    let words: String = (o.guarded.iter())
        .map(|g| format!("\n> {}: {}", g.path, g.words))
        .collect();
    let words = match words.is_empty() {
        true => String::new(),
        false => format!("\n\nThe same files in the builder's words:{words}"),
    };
    let mut tests: Vec<String> = o.changed.iter().take(TESTS).cloned().collect();
    if o.changed.len() > TESTS {
        tests.push(format!(
            "and {} more, in the report",
            o.changed.len() - TESTS
        ));
    }
    let tests = match tests.is_empty() {
        true => "It takes out and changes no test.".to_string(),
        false => format!(
            "Tests it takes out or changes ({}):\n- {}",
            o.changed.len(),
            tests.join("\n- ")
        ),
    };
    let then = match o.installs {
        Installs::Yes => "Then he builds it, installs it and restarts on it.",
        Installs::Asks => "Then a second card asks about installing it.",
        Installs::No => "It is not installed by this yes.",
    };
    let question = format!(
        "Merge a builder's finished branch into main?\n\n{}\nHanded in by {}: branch {}, commit {}.{goes_in}\n\nWhat it does, in \
         the builder's words:\n{}\n\n{touches}{words}\n\nTests, as the builder says:\n{}\n\nReview, as the builder \
         says:\n{}\n\n{tests}\n\nAfter your yes Theseus merges exactly this commit with main, runs the project's whole gate on \
         the merge, and moves main only if that is green. {then} If main has changed one of the same guarded files or tests by \
         then, he merges main into it where the two fit, and a new card asks you again if it is guarded.\nThe builder's whole report is kept: ask Theseus for \
         `{}`.\n\nYes: this. No: nothing is merged.",
        o.title,
        o.by,
        o.name,
        short(&o.commit),
        quoted(&o.what),
        quoted(&o.tests),
        quoted(&o.review),
        std::path::Path::new(&o.report)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    Card {
        ask: Ask::Handed(Box::new(o.clone())),
        branch: o.name.clone(),
        head: o.commit.clone(),
        item: String::new(),
        title: o.title.clone(),
        opening: what_why::opening(o.lines.as_ref(), None),
        question,
        protected: h.protected.clone(),
        yes: match o.installs {
            Installs::Yes => "merges it into main, once the gate is green, and installs it.".into(),
            _ => "merges it into main, once the gate is green.".into(),
        },
        no: "merges nothing.".into(),
    }
}
