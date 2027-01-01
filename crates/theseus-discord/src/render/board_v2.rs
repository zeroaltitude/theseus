//! The live task board (theseus-2j2ka): one Components V2 message a place,
//! pinned, edited when a task changes state and never posted anew, so it
//! never pings. Pure: the work views of a place in, validated components out.
//!
//! ```text
//! 📋 Tasks · 🔴 1 needs you · ⚙️ 3 running · ✅ 2 done since you looked
//! ─────
//! 🔴 Needs you
//! Beta summary …a1b2c3                                  [ Answer ↗ ]
//! fs.write create projects/beta-summary.txt (40 B) · asked 4 minutes ago
//! ─────
//! ⚙️ Now
//! ⚙️ Rename the modules …d4e5f6 · fs.edit · turn 4 · $0.42 of $2 · since 9 minutes ago
//! ─────
//! ✅ Done, not yet seen
//! ✅ Count the fixtures …c7d8e9 · done 2 hours ago
//! ─────
//! [ ✓ Clear done ] [ 🔕 Quiet 1 h ]
//! [ Open a task… ▾ ]
//! ```
//!
//! Times are Discord's relative timestamps (`<t:…:R>`), which tick by
//! themselves, so a quiet board is never edited for the clock. A board that
//! does not fit Discord's 40 components or 4,000 characters folds its
//! sections' tails into `+N more · /tasks`: the needs-you list keeps the
//! longest waiting first, the working and done lists their newest.

use serde_json::Value;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::panel;
use theseus_protocol::work::progress_line::progress_rest;
use theseus_protocol::work::{QuestionKind, WorkState, WorkView};

use super::clip;
use super::horizon::{self, FutureParts};
use super::panel_card::{self, role_line};
use super::v2::{button, container, row, section, select, separator, text, validate, Look};
use crate::runtime::emoji::state;

/// A button's `custom_id` prefix: every control of the board starts with it.
pub const PREFIX: &str = "tb:";
/// Clear the done tasks.
pub const CLEAR: &str = "tb:clear";
/// Quiet the place's task pings for an hour, or end that.
pub const QUIET: &str = "tb:quiet";
/// The select that opens a task; the button of a needs-you item is `tb:o:<id>`.
pub const PICK: &str = "tb:pick";
/// `tb:o:` + a task's id.
pub const OPEN: &str = "tb:o:";
/// `[ ➕ New task ]`: the new-task modal (theseus-a5uds).
pub const NEW: &str = "tb:new";

/// The accent of the board's box.
const RED: u32 = 0xE5_48_4D;
const BLUE: u32 = 0x3E_63_DD;
const GREEN: u32 = 0x30_A4_6C;

/// How many of each part to try first.
const NEEDS: usize = 7;
const WORKING: usize = 12;
/// The most lines of panels it shows.
const PANELS: usize = 14;
const DONE: usize = 8;

/// A short id: the last six characters, as `/cancel` takes it.
pub fn short(id: &str) -> &str {
    let n = id.chars().count();
    let skip = n.saturating_sub(6);
    id.char_indices().nth(skip).map_or(id, |(i, _)| &id[i..])
}

/// Discord's relative timestamp of `ms`.
pub fn ago(ms: u64) -> String {
    format!("<t:{}:R>", ms / 1000)
}

/// What a board is drawn from.
pub struct Parts<'a> {
    pub needs: &'a [WorkView],
    pub working: &'a [WorkView],
    pub done: &'a [WorkView],
    /// The panels' tasks, and what waits or works under them (`Projection::panels`).
    pub panels: &'a [WorkView],
    /// The place's task pings are quiet until then, unix ms.
    pub quiet_until_ms: Option<u64>,
    /// The future (theseus-j90w2): Coming up, Routines and Projects, for a
    /// private place alone. None draws the board as it was.
    pub future: Option<&'a FutureParts>,
    /// The clock the future's lines are drawn at.
    pub now_ms: u64,
    /// Where each task's thread or forum post is, by task id (theseus-i3do6):
    /// a row that has one ends with a link to it.
    pub links: &'a std::collections::HashMap<String, String>,
    /// Where each task belongs, by its view's id, where that may be said in the place the board is drawn in
    /// (`Shared::task_places`; issue 157).
    pub places: &'a std::collections::HashMap<String, String>,
}

/// The header line: the counts, `0`s left out. The tasks that ended are
/// counted by how, so a failure is never "done": `✅ 2 done · ❌ 1 failed since
/// you looked`.
/// The tasks `working` holds, as (running, scheduled): a task set to start
/// later is scheduled, and is no running task.
pub fn running_and_scheduled(working: &[WorkView]) -> (usize, usize) {
    let later = working
        .iter()
        .filter(|v| super::task_view::waits_to_start(v) && !v.paused)
        .count();
    (working.len() - later, later)
}

pub fn headline(
    needs: usize,
    running: usize,
    scheduled: usize,
    ended: impl IntoIterator<Item = WorkState>,
) -> String {
    let mut parts = Vec::new();
    if needs > 0 {
        parts.push(format!("{} {needs} needs you", state(WorkState::NeedsYou)));
    }
    if running > 0 {
        parts.push(format!("{} {running} running", state(WorkState::Running)));
    }
    if scheduled > 0 {
        parts.push(format!("🕒 {scheduled} scheduled"));
    }
    let ended: Vec<WorkState> = ended.into_iter().collect();
    let mut gone = Vec::new();
    for (st, word) in [
        (WorkState::Done, "done"),
        (WorkState::Failed, "failed"),
        (WorkState::Cancelled, "cancelled"),
        (WorkState::Expired, "expired"),
    ] {
        let n = ended
            .iter()
            .filter(|s| match st {
                WorkState::Done => !matches!(
                    s,
                    WorkState::Failed | WorkState::Cancelled | WorkState::Expired
                ),
                _ => **s == st,
            })
            .count();
        if n > 0 {
            gone.push(format!("{} {n} {word}", state(st)));
        }
    }
    if !gone.is_empty() {
        parts.push(format!("{} since you looked", gone.join(" · ")));
    }
    if parts.is_empty() {
        "all clear".into()
    } else {
        parts.join(" · ")
    }
}

pub(super) fn title_of(v: &WorkView) -> String {
    let name = panel::full_name(v);
    let t = name.trim();
    if t.is_empty() {
        "(untitled task)".into()
    } else {
        clip(&t.replace('\n', " "), 60)
    }
}

/// Why a failed task failed, in its own words, on one line: the code of the failure is in its card.
fn failed_because(v: &WorkView) -> Option<String> {
    let reason = v
        .report
        .as_ref()
        .filter(|_| v.state == WorkState::Failed)?
        .reason
        .as_deref()?;
    let (why, _) = theseus_core::owner_note::plain_why(reason);
    (!why.is_empty()).then(|| why.replace('\n', " "))
}

/// A needs-you item's second line: the question, or what blocks it.
pub(super) fn ask_line(v: &WorkView) -> String {
    if v.state.ended() {
        let at = v.ended_at_ms.unwrap_or(v.state_since_ms);
        let what = failed_because(v)
            .map_or_else(|| v.attention.label.clone(), |why| format!("failed: {why}"));
        return format!("{} · {}", clip(&what, 160), ago(at));
    }
    let what = match v.question.as_ref() {
        Some(q) => clip(&q.prompt.replace('\n', " "), 160),
        None => clip(&v.attention.label, 160),
    };
    let since = v.question.as_ref().map_or(v.state_since_ms, |q| {
        if q.asked_at_ms > 0 {
            q.asked_at_ms
        } else {
            v.state_since_ms
        }
    });
    let answer = match v.question.as_ref() {
        Some(q) if q.kind == QuestionKind::Ask && !q.choices.is_empty() => {
            format!(" · answer 1–{}", q.choices.len())
        }
        _ => String::new(),
    };
    format!("{what} · asked {}{answer}", ago(since))
}

/// What a working task is doing: its doing's label, then the one progress
/// line's step, spend and time left (theseus-ypnxt.2). A paused task shows
/// `⏸️` and `paused` first. `turn N` stays only when there is no plan.
pub(super) fn working_line(v: &WorkView, now_ms: u64, at: &str, link: &str) -> String {
    if super::task_view::waits_to_start(v) && !v.paused {
        // Set to start later: scheduled, with its time, never running.
        let when = v
            .next_at_ms
            .map(|at| format!(" · starts <t:{0}:f> · <t:{0}:R>", at / 1000))
            .unwrap_or_default();
        return format!(
            "🕒 {}**{}**{at} · scheduled{when}{link}{}",
            kind_sign(v),
            title_of(v),
            id_of(v)
        );
    }
    let mark = if v.paused {
        "⏸️".to_string()
    } else {
        state(WorkState::Running)
    };
    let mut bits = vec![format!("{mark} {}**{}**{at}", kind_sign(v), title_of(v))];
    bits.extend(doing_bits(v, now_ms));
    bits.join(" · ") + link + &id_of(v)
}

/// The sign of what a row is, after the mark of how it stands (issue 158): the one table's, as on every other surface.
pub(super) fn kind_sign(v: &WorkView) -> String {
    Kind::of(v).map_or_else(String::new, |k| format!("{} ", k.emoji()))
}

/// A task's id, for a command that needs one: always the last thing on its line, and small.
pub(super) fn id_of(v: &WorkView) -> String {
    format!(" · `…{}`", short(&v.id))
}

/// What a working task does now, and since when.
pub(super) fn doing_bits(v: &WorkView, now_ms: u64) -> Vec<String> {
    let mut bits = Vec::new();
    if v.paused {
        bits.push("paused".into());
    }
    let label = v
        .doing
        .as_ref()
        .map(|d| d.label.clone())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| v.attention.label.clone());
    if !label.is_empty() {
        bits.push(clip(&label, 60));
    }
    let planned = v.progress.as_ref().is_some_and(|p| p.steps_total > 0);
    if let Some(d) = v
        .doing
        .as_ref()
        .filter(|d| d.turn > 0 && !label.starts_with("turn ") && !planned)
    {
        bits.push(format!("turn {}", d.turn));
    }
    bits.extend(progress_rest(v, now_ms));
    if v.state == WorkState::Queued {
        bits.push("queued".into());
    }
    if v.started_at_ms > 0 {
        bits.push(format!("since {}", ago(v.started_at_ms)));
    }
    bits
}

pub(super) fn done_line(v: &WorkView, at_: &str, link: &str) -> String {
    let at = v.ended_at_ms.unwrap_or(v.state_since_ms);
    let (mark, word) = match v.state {
        WorkState::Failed => (state(WorkState::Failed), "failed"),
        WorkState::Cancelled => (state(WorkState::Cancelled), "cancelled"),
        WorkState::Expired => (state(WorkState::Expired), "expired"),
        _ => (state(WorkState::Done), "done"),
    };
    let mut s = format!(
        "{mark} {}**{}**{at_} · {word} {}",
        kind_sign(v),
        title_of(v),
        ago(at)
    );
    if let Some(why) = failed_because(v) {
        s.push_str(&format!(" · {}", clip(&why, 80)));
    }
    // What came of it, so a finished task is told without opening it (issue 156).
    if let Some(c) = v.card.as_ref().filter(|_| v.state == WorkState::Done) {
        s.push_str(&format!(" · {}", clip(&c.outcome.replace('\n', " "), 120)));
        if let Some(left) = &c.left {
            s.push_str(&format!(
                " · for you: {}",
                clip(&left.replace('\n', " "), 80)
            ));
        }
    }
    s + link + &id_of(v)
}

/// The panels, each a heading and its roles in the order they run, at most `cap` lines in all; one that ended and asks
/// for nothing is its heading alone, and the select opens it (`panel_card`). A role that waits for the owner is never among the lines left out: the board's own
/// `Needs you` holds it too.
pub(crate) fn panel_lines(panels: &[WorkView], now_ms: u64, cap: usize) -> Vec<String> {
    let mut out = Vec::new();
    for g in panel::groups(panels) {
        out.push(format!(
            "**{}**",
            clip(&g.heading().replace('\n', " "), 200)
        ));
        if g.folds() {
            continue;
        }
        out.extend(panel_card::board_rounds(&g));
        for r in &g.roles {
            let earlier = match r.earlier.len() {
                0 => String::new(),
                1 => " · 1 earlier round".into(),
                n => format!(" · {n} earlier rounds"),
            };
            out.push(role_line(r.newest, now_ms) + &earlier);
            out.extend(r.in_sight.iter().map(|v| role_line(v, now_ms)));
        }
    }
    if out.len() > cap {
        let left = out.len() - cap;
        out.truncate(cap);
        out.push(more(left));
    }
    out
}

/// How many panel tasks run now, and of the panels' tasks which the select offers.
fn panel_running(panels: &[WorkView]) -> usize {
    let runs = |v: &&WorkView| v.panel.is_some() && v.state.working() && !panel::needs(v);
    panels.iter().filter(runs).count()
}

/// No task has a thread or a post: the links of a place that makes none.
#[cfg(test)]
pub fn no_links() -> &'static std::collections::HashMap<String, String> {
    static NONE: std::sync::LazyLock<std::collections::HashMap<String, String>> =
        std::sync::LazyLock::new(std::collections::HashMap::new);
    &NONE
}

/// ` · ↗` linking the task's thread or post, if it has one. The angle
/// brackets keep Discord from drawing an embed for it.
fn link_of(p: &Parts<'_>, v: &WorkView) -> String {
    p.links
        .get(&v.id)
        .map(|url| format!(" · [↗ thread](<{url}>)"))
        .unwrap_or_default()
}

/// ` in Harbour survey › Drawings`: where the task belongs, where `places` has it.
pub(super) fn place_words(
    places: &std::collections::HashMap<String, String>,
    v: &WorkView,
) -> String {
    let words = |p: &String| format!(" in {}", clip(&p.replace('\n', " "), 60));
    places.get(&v.id).map(words).unwrap_or_default()
}

fn more(n: usize) -> String {
    format!("-# +{n} more · /tasks")
}

/// The "Open a task…" choices: the rows the board shows, needs-you first, at
/// most 25 (Discord's bound).
fn picks(p: &Parts<'_>, [cn, cw, cd]: [usize; 3]) -> Vec<(String, String)> {
    p.needs
        .iter()
        .take(cn)
        .map(|v| (format!("🔴 {}", title_of(v)), v.id.clone()))
        .chain(
            p.working
                .iter()
                .rev()
                .take(cw)
                .map(|v| (format!("⚙️ {}", title_of(v)), v.id.clone())),
        )
        .chain(panel_card::choices(p.panels))
        .chain(
            p.done
                .iter()
                .take(cd)
                .map(|v| (format!("✅ {}", title_of(v)), v.id.clone())),
        )
        .take(25)
        .collect()
}

/// The board's working tasks, the newest first: the running ones under `Now`,
/// the ones set to start later under `Scheduled`, at most `cw` lines in all
/// and a fold line for the rest.
fn working_lines(p: &Parts<'_>, cw: usize) -> String {
    let (later, now): (Vec<&WorkView>, Vec<&WorkView>) = p
        .working
        .iter()
        .rev()
        .partition(|v| super::task_view::waits_to_start(v) && !v.paused);
    let mut lines = Vec::new();
    let mut room = cw;
    for (head, group) in [
        (format!("**{} Now**", state(WorkState::Running)), now),
        ("**🕒 Scheduled**".to_string(), later),
    ] {
        if group.is_empty() || room == 0 {
            continue;
        }
        lines.push(head);
        lines.extend(
            group
                .iter()
                .take(room)
                .map(|v| working_line(v, p.now_ms, &place_words(p.places, v), &link_of(p, v))),
        );
        room = room.saturating_sub(group.len());
    }
    if p.working.len() > cw {
        lines.push(more(p.working.len() - cw));
    }
    lines.join("\n")
}

/// What waits for the owner, with its way out: a question's Answer beside it, or a failure's Retry and Dismiss under it.
pub(super) fn need_parts(v: &WorkView, at: &str, link: &str) -> Vec<Value> {
    let words = text(format!(
        "{}**{}**{at}\n{}{link}{}",
        kind_sign(v),
        title_of(v),
        ask_line(v),
        id_of(v)
    ));
    if let Some(verbs) = super::task_view::failure_row(v, false) {
        return vec![words, verbs];
    }
    let answer = button(format!("{OPEN}{}", v.id), "Answer ↗", Look::Primary);
    vec![section(vec![words], answer)]
}

/// The board's components, within Discord's limits. `caps` are the most of
/// each part to show; `render` lowers them until the message fits.
fn build(p: &Parts<'_>, caps: [usize; 7]) -> Vec<Value> {
    let [cn, cw, cd, cc, cr, cp, cg] = caps;
    let mut inner = vec![text(format!(
        "📋 **Tasks** · {}{}",
        {
            let (running, scheduled) = running_and_scheduled(p.working);
            headline(
                p.needs.len(),
                running + panel_running(p.panels),
                scheduled,
                p.done.iter().map(|v| v.state),
            )
        },
        match p.quiet_until_ms {
            Some(t) => format!(" · 🔕 quiet until {}", format_args!("<t:{}:t>", t / 1000)),
            None => String::new(),
        }
    ))];
    if !p.needs.is_empty() {
        inner.push(separator());
        inner.push(text(format!(
            "**{} Needs you**",
            state(WorkState::NeedsYou)
        )));
        for v in p.needs.iter().take(cn) {
            inner.extend(need_parts(v, &place_words(p.places, v), &link_of(p, v)));
        }
        if p.needs.len() > cn {
            inner.push(text(more(p.needs.len() - cn)));
        }
    }
    let panels = panel_lines(p.panels, p.now_ms, cg);
    if !panels.is_empty() && cg > 0 {
        inner.push(separator());
        inner.push(text(panels.join("\n")));
    }
    if !p.working.is_empty() {
        inner.push(separator());
        // The newest first; the oldest fold.
        inner.push(text(working_lines(p, cw)));
    }
    if !p.done.is_empty() {
        inner.push(separator());
        let mut lines = vec![format!("**{} Done, not yet seen**", state(WorkState::Done))];
        lines.extend(
            p.done
                .iter()
                .take(cd)
                .map(|v| done_line(v, &place_words(p.places, v), &link_of(p, v))),
        );
        if p.done.len() > cd {
            lines.push(more(p.done.len() - cd));
        }
        inner.push(text(lines.join("\n")));
    }
    if let Some(f) = p.future {
        future_parts(&mut inner, f, p.now_ms, [cc, cr, cp]);
    }
    inner.push(separator());
    let quiet = if p.quiet_until_ms.is_some() {
        button(QUIET, "🔔 Unquiet", Look::Secondary)
    } else {
        button(QUIET, "🔕 Quiet 1 h", Look::Secondary)
    };
    inner.push(row(vec![
        button(CLEAR, "✓ Clear done", Look::Secondary),
        quiet,
        button(NEW, "➕ New task", Look::Secondary),
    ]));
    let options = picks(p, [cn, cw, cd]);
    if !options.is_empty() {
        inner.push(select(PICK, "Open a task…", &options));
    }
    let accent = if !p.needs.is_empty() {
        RED
    } else if !p.working.is_empty() || panel_running(p.panels) > 0 {
        BLUE
    } else {
        GREEN
    };
    vec![container(Some(accent), inner)]
}

/// The future's three sections (theseus-j90w2): Coming up as one text, each
/// routine as a line and its buttons, Projects as one text, each folded to
/// its cap.
fn future_parts(inner: &mut Vec<Value>, f: &FutureParts, now_ms: u64, caps: [usize; 3]) {
    let [cc, cr, cp] = caps;
    if !f.not_landed.is_empty() {
        let titles: Vec<String> = f.not_landed.iter().take(3).map(|t| clip(t, 80)).collect();
        let (n, more) = (f.not_landed.len(), f.not_landed.len().saturating_sub(3));
        let more = (more > 0).then(|| format!(" · +{more} more"));
        inner.push(separator());
        inner.push(text(format!(
            "⚓ **{n} finished, not landed** · {}{}\n-# Say \u{201c}land it\u{201d} and it goes.",
            titles.join(" · "),
            more.unwrap_or_default()
        )));
    }
    if !f.coming.is_empty() && cc > 0 {
        inner.push(separator());
        inner.push(horizon::coming_text(&f.coming, now_ms, cc, &f.names));
        inner.extend(horizon::reminder_select(&f.coming, cc));
    }
    if !f.routines.is_empty() && cr > 0 {
        inner.push(separator());
        inner.push(text(horizon::heading(Kind::Routine)));
        for r in f.routines.iter().take(cr) {
            inner.push(text(horizon::routine_line(
                r,
                f.records.get(&r.id).copied(),
            )));
            inner.push(horizon::routine_row(r));
        }
        if f.routines.len() > cr {
            inner.push(text(format!(
                "-# +{} more · /routine list",
                f.routines.len() - cr
            )));
        }
    }
    if !f.projects.is_empty() && cp > 0 {
        inner.push(separator());
        inner.push(horizon::projects_text(&f.projects, cp));
    }
}

/// The board for these parts: at most 40 components and 4,000 characters,
/// the tails of its parts folded into `+N more · /tasks` as much as it takes.
pub fn render(p: &Parts<'_>) -> Vec<Value> {
    let f = p.future;
    let mut caps = [
        NEEDS,
        WORKING,
        DONE,
        horizon::COMING,
        horizon::ROUTINES,
        horizon::PROJECTS,
        PANELS,
    ];
    loop {
        let c = build(p, caps);
        if validate(&c).is_ok() {
            return c;
        }
        // Lower the part with the most lines shown (a routine is four
        // components); a board that cannot fit with nothing shown is its
        // header alone.
        let shown = [
            p.needs.len().min(caps[0]),
            p.working.len().min(caps[1]),
            p.done.len().min(caps[2]),
            f.map_or(0, |f| f.coming.len().min(caps[3])),
            f.map_or(0, |f| f.routines.len().min(caps[4]) * 4),
            f.map_or(0, |f| f.projects.len().min(caps[5])),
            panel_lines(p.panels, p.now_ms, PANELS).len().min(caps[6]),
        ];
        match (0..7)
            .max_by_key(|&i| (shown[i], 7 - i))
            .filter(|&i| shown[i] > 0)
        {
            Some(i) => caps[i] -= 1,
            None => return c,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::v2::{count, text_len, texts};
    use theseus_protocol::work::{
        Cost, Doing, DoingKind, Progress, Question, QuestionKind, WorkKind, WorkRef,
    };
    use theseus_protocol::{Attention, Level};

    const NOW: u64 = 1_790_000_000_000;

    fn view(n: usize, state: WorkState) -> WorkView {
        let id = format!("exe_01J0000000000000000000{n:04}");
        WorkView {
            moved_to: None,
            forum_url: None,
            id,
            kind: WorkKind::Task,
            position: n as u64,
            at_ms: NOW,
            parent: None,
            root: "exe_chat".into(),
            session_id: Some(format!("ses_{n}")),
            title: format!("Task number {n}"),
            place: None,
            state,
            previous: None,
            attention: Attention {
                level: Level::Working,
                label: "turn 1".into(),
                since_ms: NOW,
            },
            started_at_ms: NOW - 540_000,
            state_since_ms: NOW - 540_000,
            ended_at_ms: state.ended().then_some(NOW - 7_200_000),
            doing: None,
            progress: None,
            question: None,
            cost: None,
            eta: None,
            below: None,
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

    fn working(n: usize) -> WorkView {
        let mut v = view(n, WorkState::Running);
        v.doing = Some(Doing {
            what: DoingKind::Tool,
            label: "fs.edit".into(),
            since_ms: NOW,
            turn: 4,
            loop_index: 1,
            last_line: None,
        });
        v.cost = Some(Cost {
            spent_usd: 0.42,
            limit_usd: 2.0,
            turn_usd: None,
        });
        v
    }

    /// A working task with a plan and a forecast; `paused` stops it.
    fn planned(n: usize, paused: bool) -> WorkView {
        let mut v = working(n);
        v.progress = Some(Progress {
            steps_done: 2,
            steps_total: 5,
            current: None,
            said: None,
            at_ms: NOW,
        });
        v.forecast = serde_json::from_value(serde_json::json!({
            "usd_p50": 1.0, "usd_p90": 2.0, "min_p50": 15.0, "min_p90": 30.0, "n": 4
        }))
        .ok();
        v.paused = paused;
        v
    }

    fn asking(n: usize) -> WorkView {
        let mut v = view(n, WorkState::NeedsYou);
        v.attention.level = Level::NeedsYou;
        v.question = Some(Question {
            id: format!("act_01J000000000000000000{n:05}"),
            kind: QuestionKind::Approval,
            asked_by: WorkRef {
                id: v.id.clone(),
                kind: WorkKind::Task,
                session_id: None,
                title: String::new(),
            },
            prompt: "fs.write create projects/beta-summary.txt (40 B)".into(),
            detail: None,
            input: None,
            options: vec![],
            on_expiry: None,
            expires_at_ms: None,
            floor: false,
            may_answer: false,
            tool: Some("fs.write".into()),
            asked_at_ms: NOW - 240_000,
            choices: vec![],
            needs_proof: false,
            needs_fresh_proof: false,
        });
        v
    }

    fn parts<'a>(
        needs: &'a [WorkView],
        working: &'a [WorkView],
        done: &'a [WorkView],
    ) -> Parts<'a> {
        Parts {
            needs,
            working,
            done,
            panels: &[],
            quiet_until_ms: None,
            future: None,
            now_ms: NOW,
            links: no_links(),
            places: no_links(),
        }
    }

    /// A task with a thread or a post has a link to it on its row, in every
    /// part, and one without has none (theseus-i3do6).
    #[test]
    fn a_row_links_the_tasks_thread_or_post() {
        let (n, w, d) = (
            vec![view(1, WorkState::NeedsYou)],
            vec![view(2, WorkState::Running)],
            vec![view(3, WorkState::Done)],
        );
        let mut links = std::collections::HashMap::new();
        for v in n.iter().chain(&w).chain(&d).take(2) {
            links.insert(
                v.id.clone(),
                format!("https://discord.com/channels/1/{}", v.position),
            );
        }
        let mut p = parts(&n, &w, &d);
        p.links = &links;
        let t = texts(&render(&p)).join("\n");
        assert!(
            t.contains("[↗ thread](<https://discord.com/channels/1/1>)"),
            "{t}"
        );
        assert!(
            t.contains("[↗ thread](<https://discord.com/channels/1/2>)"),
            "{t}"
        );
        assert_eq!(t.matches("↗ thread").count(), 2, "the third has none: {t}");
    }

    fn shown(p: &Parts<'_>) -> String {
        let c = render(p);
        format!(
            "{}\ncomponents={} chars={}",
            texts(&c).join("\n---\n"),
            count(&c),
            text_len(&c)
        )
    }

    #[test]
    fn a_board_with_no_tasks_says_all_clear_and_offers_no_select() {
        let c = render(&parts(&[], &[], &[]));
        assert_eq!(texts(&c), ["📋 **Tasks** · all clear"],);
        assert!(!serde_json::to_string(&c).unwrap().contains(PICK));
    }

    #[test]
    fn a_board_with_one_working_task_names_what_it_does_and_what_it_costs() {
        let w = [working(1)];
        let c = render(&parts(&[], &w, &[]));
        let t = texts(&c);
        assert_eq!(t[0], "📋 **Tasks** · ⚙️ 1 running");
        assert_eq!(
            t[1],
            "**⚙️ Now**\n⚙️ ▶️ **Task number 1** · fs.edit · turn 4 · $0.42 of $2 · since <t:1789999460:R> · `…000001`"
        );
    }

    #[test]
    fn a_needs_you_item_carries_its_question_and_an_answer_button() {
        let n = [asking(2)];
        let c = render(&parts(&n, &[], &[]));
        let t = texts(&c);
        assert_eq!(t[0], "📋 **Tasks** · 🔴 1 needs you");
        assert_eq!(t[1], "**🔴 Needs you**");
        assert_eq!(
            t[2],
            "▶️ **Task number 2**\nfs.write create projects/beta-summary.txt (40 B) · asked <t:1789999760:R> · `…000002`"
        );
        let json = serde_json::to_string(&c).unwrap();
        assert!(
            json.contains("\"custom_id\":\"tb:o:exe_01J00000000000000000000002\""),
            "{json}"
        );
        assert!(json.contains("Answer ↗"));
    }

    /// A question with choices (an `owner_ask`) says how to answer it: by number, never approve
    /// or decline; an approval's row is as it was (the test above).
    #[test]
    fn a_needs_you_item_that_asks_with_choices_says_to_answer_by_number() {
        let mut v = asking(2);
        let q = v.question.as_mut().unwrap();
        q.kind = QuestionKind::Ask;
        q.prompt = "Which quay first?".into();
        q.choices = vec!["North quay".into(), "East quay".into(), "Skip both".into()];
        let n = [v];
        let t = texts(&render(&parts(&n, &[], &[])));
        assert_eq!(
            t[2],
            "▶️ **Task number 2**\nWhich quay first? · asked <t:1789999760:R> · answer 1–3 · `…000002`"
        );
        assert!(
            !t[2].contains("approve") && !t[2].contains("decline"),
            "{}",
            t[2]
        );
    }

    #[test]
    fn eight_tasks_in_every_part_fit_and_say_nothing_is_missing() {
        let n: Vec<_> = (0..2).map(asking).collect();
        let w: Vec<_> = (10..15).map(working).collect();
        let d: Vec<_> = (20..22).map(|i| view(i, WorkState::Done)).collect();
        let s = shown(&parts(&n, &w, &d));
        assert!(!s.contains("more"), "{s}");
        assert!(
            s.starts_with(
                "📋 **Tasks** · 🔴 2 needs you · ⚙️ 5 running · ✅ 2 done since you looked"
            ),
            "{s}"
        );
    }

    #[test]
    fn thirty_tasks_fold_their_tails_and_stay_inside_discords_limits() {
        let n: Vec<_> = (0..10).map(asking).collect();
        let w: Vec<_> = (100..114).map(working).collect();
        let d: Vec<_> = (200..206).map(|i| view(i, WorkState::Done)).collect();
        let c = render(&parts(&n, &w, &d));
        assert!(
            count(&c) <= 40 && text_len(&c) <= 4000,
            "{} {}",
            count(&c),
            text_len(&c)
        );
        let t = texts(&c).join("\n");
        assert!(t.contains("more · /tasks"), "{t}");
        // The longest waiting stays first; the newest working task is shown, the oldest folded.
        assert!(t.contains("Task number 113"), "{t}");
        assert!(!t.contains("Task number 100"), "{t}");
        assert!(t.starts_with(
            "📋 **Tasks** · 🔴 10 needs you · ⚙️ 14 running · ✅ 6 done since you looked"
        ));
    }

    #[test]
    fn a_failed_task_says_why_and_a_quiet_board_says_until_when() {
        let mut f = view(3, WorkState::Failed);
        f.report = Some(theseus_protocol::work::WorkReport {
            outcome: "failed".into(),
            first_line: None,
            reason: Some("the provider refused the request (400)".into()),
        });
        let d = [f];
        let mut p = parts(&[], &[], &d);
        p.quiet_until_ms = Some(NOW + 3_600_000);
        let c = render(&p);
        let t = texts(&c);
        assert!(
            t[0].ends_with("🔕 quiet until <t:1790003600:t>"),
            "{}",
            t[0]
        );
        assert!(
            t[1].contains(
                "❌ ▶️ **Task number 3** · failed <t:1789992800:R> · the provider refused the request (400) · `…000003`"
            ),
            "{}",
            t[1]
        );
        assert!(serde_json::to_string(&c).unwrap().contains("🔔 Unquiet"));
    }

    #[test]
    fn the_same_tasks_make_the_same_board_so_a_quiet_minute_edits_nothing() {
        let w = [working(1), working(2)];
        assert_eq!(render(&parts(&[], &w, &[])), render(&parts(&[], &w, &[])));
    }

    /// The board for each case the design names, as a person reads it, with the
    /// counts Discord limits and the ids a press sends: 0, 1, 8 and 30 tasks, a
    /// needs-you board, and all done. `THESEUS_GOLDEN=write` rewrites the file.
    #[test]
    fn the_boards_for_0_1_8_and_30_tasks_needs_you_and_all_done_are_as_they_were() {
        type Case = (&'static str, Vec<WorkView>, Vec<WorkView>, Vec<WorkView>);
        let cases: Vec<Case> = vec![
            ("0 tasks", vec![], vec![], vec![]),
            ("1 task", vec![], vec![working(1)], vec![]),
            (
                "8 tasks",
                (0..2).map(asking).collect(),
                (10..15).map(working).collect(),
                vec![view(20, WorkState::Done)],
            ),
            (
                "30 tasks",
                (0..10).map(asking).collect(),
                (100..114).map(working).collect(),
                (200..206).map(|i| view(i, WorkState::Done)).collect(),
            ),
            ("needs you", vec![asking(1)], vec![], vec![]),
            (
                "planned and paused",
                vec![],
                vec![planned(1, false), planned(2, true)],
                vec![],
            ),
            (
                "all done",
                vec![],
                vec![],
                vec![view(1, WorkState::Done), view(2, WorkState::Cancelled), {
                    let mut f = view(3, WorkState::Failed);
                    f.report = Some(theseus_protocol::work::WorkReport {
                        outcome: "failed".into(),
                        first_line: None,
                        reason: Some("the provider refused the request (400)".into()),
                    });
                    f
                }],
            ),
        ];
        let mut out = String::new();
        for (name, n, w, d) in &cases {
            let c = render(&parts(n, w, d));
            out.push_str(&format!(
                "=== {name}: components={} chars={}\n{}\nids: {}\n\n",
                count(&c),
                text_len(&c),
                texts(&c).join("\n---\n"),
                crate::render::v2::custom_ids(&c).join(" ")
            ));
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/render/golden/board_v2.txt"
        );
        if std::env::var("THESEUS_GOLDEN").as_deref() == Ok("write") {
            std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
            std::fs::write(path, &out).unwrap();
        }
        let golden =
            std::fs::read_to_string(path).expect("the golden: THESEUS_GOLDEN=write writes it");
        assert_eq!(
            out, golden,
            "THESEUS_GOLDEN=write rewrites it, for a change you mean"
        );
    }

    /// A task that failed is not "done since you looked": the headline counts
    /// each way a task ended on its own (theseus-90qqy).
    #[test]
    fn a_failed_task_is_not_counted_done() {
        use WorkState::{Cancelled, Done, Expired, Failed};
        assert_eq!(
            headline(0, 0, 0, [Done, Failed]),
            "✅ 1 done · ❌ 1 failed since you looked"
        );
        assert_eq!(
            headline(1, 2, 0, [Done, Done, Cancelled, Expired, Failed]),
            "🔴 1 needs you · ⚙️ 2 running · ✅ 2 done · ❌ 1 failed · ⛔ 1 cancelled · ⌛ 1 expired since you looked"
        );
        assert_eq!(headline(0, 0, 0, [Failed]), "❌ 1 failed since you looked");
        assert_eq!(headline(0, 0, 0, [Done]), "✅ 1 done since you looked");
        assert_eq!(headline(0, 0, 0, []), "all clear");
    }

    #[test]
    fn a_task_set_for_later_is_a_scheduled_line_apart_from_the_running_ones_and_counted_so() {
        use crate::render::task_view::tests::deferred;
        let at = 1_790_003_600_000;
        let later = deferred(at);
        let line = working_line(&later, 0, "", "");
        assert!(
            line.starts_with("🕒 ▶️ **Rename the modules** · scheduled · starts <t:1790003600:f>"),
            "{line}"
        );
        assert!(line.ends_with(" · `…task01`"), "the id is last: {line}");
        assert!(!line.contains("since"), "{line}");
        let now = working(1);
        let all = [now, later];
        assert_eq!(running_and_scheduled(&all), (1, 1));
        assert_eq!(headline(0, 1, 1, []), "⚙️ 1 running · 🕒 1 scheduled");
        let board = render(&parts(&[], &all, &[]));
        let t = crate::render::v2::texts(&board).join("\n");
        let (a, b) = t.split_once("**🕒 Scheduled**").expect("a scheduled part");
        assert!(
            a.contains("**⚙️ Now**") && !a.contains("scheduled ·"),
            "{t}"
        );
        assert!(b.contains("scheduled · starts"), "{t}");
        assert!(t.contains("⚙️ 1 running · 🕒 1 scheduled"), "{t}");
    }

    #[test]
    fn a_short_id_is_the_last_six_characters() {
        assert_eq!(short("exe_01J0000000000000000000abcdef"), "abcdef");
        assert_eq!(short("tiny"), "tiny");
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            /// With the future too (theseus-j90w2): however many lines, routines and projects
            /// beside the tasks, the board is within the same bounds with unique ids, and the
            /// Run now button of a routine it shows is in it.
            #[test]
            fn a_board_with_the_future_fits_and_has_unique_ids(
                a in 0usize..12, b in 0usize..30, c in 0usize..12,
                lines in 0usize..40, routines in 0usize..14, projects in 0usize..9, long in 1usize..300,
            ) {
                use crate::render::horizon::FutureParts;
                use theseus_protocol::work::horizon::{AgendaLine, AgendaWhat};
                let n: Vec<_> = (0..a).map(asking).collect();
                let w: Vec<_> = (0..b).map(|i| working(1000 + i)).collect();
                let d: Vec<_> = (0..c).map(|i| view(2000 + i, WorkState::Done)).collect();
                let f = FutureParts {
                    coming: (0..lines).map(|i| AgendaLine {
                        at_ms: NOW + 60_000 * (i as u64 + 1),
                        id: format!("wak_{i}"),
                        kind: WorkKind::Wake,
                        what: AgendaWhat::Due,
                        title: "x".repeat(long),
                        session_id: None,
                        purpose: Some("remind".into()),
                        occurrence: None,
                    }).collect(),
                    routines: (0..routines).map(|i| {
                        let mut r = crate::render::horizon::tests::routine(&"r".repeat(long), false, "complete");
                        r.id = format!("ses_routine_{i}");
                        r
                    }).collect(),
                    projects: (0..projects).map(|i| {
                        let mut v = view(3000 + i, WorkState::Ready);
                        v.kind = WorkKind::Project;
                        v.title = "p".repeat(long);
                        v
                    }).collect(),
                    ..Default::default()
                };
                let out = render(&Parts { future: Some(&f), ..parts(&n, &w, &d) });
                prop_assert!(count(&out) <= 40, "components {}", count(&out));
                prop_assert!(text_len(&out) <= 4000, "chars {}", text_len(&out));
                prop_assert!(crate::render::v2::validate(&out).is_ok());
                let ids = crate::render::v2::custom_ids(&out);
                let set: std::collections::HashSet<_> = ids.iter().collect();
                prop_assert_eq!(ids.len(), set.len());
            }

            /// However many tasks of each part, and however long their words, the board is
            /// within 40 components and 4,000 characters, and its ids are unique.
                #[test]
            fn any_board_fits_and_has_unique_ids(a in 0usize..40, b in 0usize..60, c in 0usize..40, long in 1usize..400) {
                let n: Vec<_> = (0..a).map(|i| { let mut v = asking(i); v.title = "t".repeat(long); v.question.as_mut().unwrap().prompt = "p".repeat(long); v }).collect();
                let w: Vec<_> = (0..b).map(|i| { let mut v = working(1000 + i); v.title = "w".repeat(long); v }).collect();
                let d: Vec<_> = (0..c).map(|i| view(2000 + i, WorkState::Done)).collect();
                let out = render(&parts(&n, &w, &d));
                prop_assert!(count(&out) <= 40, "components {}", count(&out));
                prop_assert!(text_len(&out) <= 4000, "chars {}", text_len(&out));
                prop_assert!(crate::render::v2::validate(&out).is_ok());
                let ids = crate::render::v2::custom_ids(&out);
                let set: std::collections::HashSet<_> = ids.iter().collect();
                prop_assert_eq!(ids.len(), set.len());
            }
        }
    }
}
