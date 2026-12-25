//! `/tasks` and `/task`'s words (theseus-a5uds). Pure.
//!
//! - **`/tasks [show:]`**: the board's parts for one place as an ephemeral V2
//!   message, with `↻` (`tb:refresh:<show>`) that draws it again where it is,
//!   and the board's select to open a task. `open` (the default) is the board
//!   from memory; `done` and `all` take the finished tasks from the store
//!   (`history`), whatever the board has cleared or a restart forgot.
//! - **Drawers** (issue 166): a press opens one beside those that are open, or
//!   shuts it; which are open is in each button's own id (`done+failed`), so an
//!   old message still works. The owner, in his own place, keeps the open ones
//!   open (`tb:keep:<set>`, `list.keep`): from then on they stand under what is
//!   now, here and on every other surface.
//! - **`/task name:`'s autocomplete**: a place's tasks as at most 25 choices,
//!   the ones that need you first, then the working, then the ended, each by
//!   its title and short id; what was typed narrows them (title, id or its
//!   last six). `new` is the first choice when nothing narrows it away.

use serde_json::Value;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::work::{WorkKind, WorkState, WorkView};

use super::board_v2::{
    ago, done_line, headline, need_parts, panel_lines, place_words, running_and_scheduled, short,
    title_of, working_line, PICK,
};
use super::clip;
use super::history::{self, Row};
use super::v2::{button, container, row, select, separator, text, validate, Look};
use crate::runtime::emoji::state;

/// `tb:refresh:<show>`.
pub const REFRESH: &str = "tb:refresh:";
/// The choice that opens the new-task modal.
pub const NEW: &str = "new";
/// Discord's most autocomplete choices.
pub const MAX_CHOICES: usize = 25;

/// Which parts `/tasks` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Show {
    /// The board from memory: what needs you, what works, what ended since the
    /// place looked.
    #[default]
    Open,
    NeedsYou,
    Working,
    /// What needs you and works, and the finished tasks from the store.
    All,
    /// One drawer or several (issue 166), from the store: done, failed, dismissed, won't do, or what no person takes part in.
    Drawers(Drawers),
}

/// Some drawers, each once, in the order the drawers are drawn; a shelf that is no drawer is none of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Drawers(u16);

impl Drawers {
    fn bit(s: Shelf) -> u16 {
        1 << (s as u16)
    }

    pub fn of(all: impl IntoIterator<Item = Shelf>) -> Self {
        let drawers = all.into_iter().filter(|s| !s.is_now());
        Drawers(drawers.fold(0, |n, s| n | Self::bit(s)))
    }

    pub fn has(self, s: Shelf) -> bool {
        self.0 & Self::bit(s) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Shelf> {
        Shelf::ALL.into_iter().filter(move |s| self.has(*s))
    }

    /// With `s` opened, or shut where it was open.
    fn flipped(self, s: Shelf) -> Self {
        Drawers(self.0 ^ Self::bit(s))
    }

    /// `done+failed`; `none` where there is none.
    pub fn id(self) -> String {
        match self.is_empty() {
            true => "none".into(),
            false => self.iter().map(Shelf::as_str).collect::<Vec<_>>().join("+"),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        if s == "none" {
            return Some(Self::default());
        }
        let named: Option<Vec<Shelf>> = s
            .split('+')
            .map(|d| Shelf::parse(d).filter(|s| !s.is_now()))
            .collect();
        named.map(Self::of)
    }
}

/// `tb:keep:<set>`: keep these open from now on, and no other.
pub const KEEP: &str = "tb:keep:";

impl Show {
    /// Whether it draws the board's part `s`: what needs the owner stands first whatever is shown (issue 166), and what no
    /// person takes part in has its own running tasks, which stand where the others' do.
    fn wants(self, s: Show) -> bool {
        match self {
            Show::Open | Show::All => true,
            Show::Drawers(d) => s == Show::NeedsYou || (s == Show::Working && d.has(Shelf::Agents)),
            _ => s == self,
        }
    }

    fn heading(self) -> String {
        match self {
            Show::Drawers(d) => {
                let open: Vec<Shelf> = d.iter().collect();
                match open[..] {
                    [one] => format!("Tasks here · {}, {}", one.name(), one.says()),
                    _ => {
                        let names: Vec<&str> = open.iter().map(|s| s.name()).collect();
                        format!("Tasks here · {}", names.join(", "))
                    }
                }
            }
            _ => "Tasks here".to_string(),
        }
    }

    /// Whether it lists tasks from the store.
    pub fn stored(self) -> bool {
        matches!(self, Show::All | Show::Drawers(_))
    }

    /// Whether it lists an ended task the daemon placed there.
    pub fn takes(self, shelf: Option<Shelf>) -> bool {
        match self {
            Show::All => true,
            // One that an older record gives no place ended well.
            Show::Drawers(d) => d.has(shelf.unwrap_or(Shelf::Done)),
            _ => false,
        }
    }
}

impl Show {
    pub fn parse(s: &str) -> Option<Show> {
        Some(match s {
            "open" => Show::Open,
            "all" => Show::All,
            "needs_you" => Show::NeedsYou,
            "working" => Show::Working,
            d => Show::Drawers(Drawers::parse(d).filter(|d| !d.is_empty())?),
        })
    }

    pub fn id(self) -> String {
        match self {
            Show::Open => "open".into(),
            Show::All => "all".into(),
            Show::NeedsYou => "needs_you".into(),
            Show::Working => "working".into(),
            Show::Drawers(d) => d.id(),
        }
    }

    fn open(self) -> Drawers {
        match self {
            Show::Drawers(d) => d,
            _ => Drawers::default(),
        }
    }
}

/// The three parts of a place, as the model projects them.
pub struct Parts<'a> {
    pub needs: &'a [WorkView],
    pub working: &'a [WorkView],
    pub done: &'a [WorkView],
    /// The panels' tasks (`Projection::panels`): a panel is whole under every filter (issue 156).
    pub panels: &'a [WorkView],
    /// The finished tasks the store has, newest first, for `done` and `all`.
    pub history: &'a [Row],
    /// What is in drawers, each with how many (issue 166): a button each.
    pub drawers: &'a [(Shelf, usize)],
    /// The drawers he keeps open, where it is he who asks in a place of his own; none anywhere else, and nothing is said of
    /// keeping one.
    pub kept: Option<Drawers>,
    /// Where each task belongs, by its view's id, where that may be said (`Shared::task_places`).
    pub places: &'a std::collections::HashMap<String, String>,
}

/// The row of drawers, each with how many are in it: a press opens it beside those that are open, or shuts it, and draws the
/// message again in its place.
fn drawer_row(show: Show, drawers: &[(Shelf, usize)]) -> Option<Value> {
    let open = show.open();
    let all: Vec<Value> = (drawers.iter())
        .map(|(d, n)| (*d, n, open.flipped(*d)))
        // To shut the only open one is to go back to now, which has a button; two buttons of a message never have one id.
        .filter(|(_, _, then)| !then.is_empty())
        .map(|(d, n, then)| {
            let (mark, look) = match open.has(d) {
                true => ("▾ ", Look::Primary),
                false => ("", Look::Secondary),
            };
            let id = format!("{REFRESH}{}", then.id());
            button(id, &format!("{mark}{} {n}", d.name()), look)
        })
        .take(ROW)
        .collect();
    (!all.is_empty()).then(|| row(all))
}

/// The one button for keeping: the open drawers from now on, or, over what is now, none any more.
fn keep_button(show: Show, kept: Drawers) -> Option<Value> {
    let (id, label) = match show {
        Show::Drawers(d) if d != kept => (d.id(), "Keep open"),
        Show::Open if !kept.is_empty() => (Drawers::default().id(), "Don't keep open"),
        _ => return None,
    };
    Some(button(format!("{KEEP}{id}"), label, Look::Secondary))
}

/// The finished tasks: each open drawer by its name with its own, the room shared between them; or all of them in one list.
fn finished_lines(show: Drawers, rows: &[Row], cap: usize) -> String {
    let open: Vec<Shelf> = show.iter().collect();
    if open.len() < 2 {
        return history::lines(rows, cap).join("\n");
    }
    let each = (cap / open.len()).max(1);
    let of = |d: Shelf| -> String {
        let here: Vec<Row> = (rows.iter())
            .filter(|r| r.shelf.unwrap_or(Shelf::Done) == d)
            .cloned()
            .collect();
        history::lines_of(d.name(), &here, each).join("\n")
    };
    open.into_iter().map(of).collect::<Vec<_>>().join("\n")
}

/// The most buttons a row has.
const ROW: usize = 5;

/// What works now, the newest first, and what is set for later, `room` lines of it.
fn working_lines(
    working: &[WorkView],
    now_ms: u64,
    mut room: usize,
    at: &dyn Fn(&WorkView) -> String,
) -> Vec<String> {
    let (later, now): (Vec<&WorkView>, Vec<&WorkView>) = working
        .iter()
        .rev()
        .partition(|v| super::task_view::waits_to_start(v) && !v.paused);
    let mut lines = Vec::new();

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
                .map(|v| working_line(v, now_ms, &at(v), "")),
        );
        room = room.saturating_sub(group.len());
    }
    lines
}

/// What has just finished stands with what is now, but for what a drawer that is kept open lists anyway.
fn fresh<'a>(show: Show, kept: Drawers, done: &'a [WorkView]) -> Vec<&'a WorkView> {
    let stored = show.stored() || !kept.is_empty();
    let listed =
        |v: &WorkView| stored && (kept.is_empty() || kept.has(v.shelf.unwrap_or(Shelf::Done)));
    match show {
        Show::Open | Show::All => done.iter().filter(|v| !listed(v)).collect(),
        _ => vec![],
    }
}

fn build(show: Show, p: &Parts<'_>, caps: [usize; 3], now_ms: u64) -> Vec<Value> {
    // Over what is now, the drawers he keeps open; else those this message opened.
    let kept = p.kept.filter(|_| show == Show::Open).unwrap_or_default();
    let stored = show.stored() || !kept.is_empty();
    let want = |s: Show| show.wants(s);
    let at = |v: &WorkView| place_words(p.places, v);
    let (needs, working) = (
        if want(Show::NeedsYou) { p.needs } else { &[] },
        if want(Show::Working) { p.working } else { &[] },
    );
    let done = fresh(show, kept, p.done);
    let finished = if stored { p.history.len() } else { 0 };
    let (running, scheduled) = running_and_scheduled(working);
    let mut head = headline(
        needs.len(),
        running,
        scheduled,
        done.iter().map(|v| v.state),
    );
    if finished > 0 {
        head = match head.as_str() {
            "all clear" => format!("{finished} finished"),
            _ => format!("{head} · {finished} finished"),
        };
    }
    let mut inner = vec![text(format!("📋 **{}** · {head}", show.heading()))];
    let [cn, cw, cd] = caps;
    if !needs.is_empty() {
        inner.push(separator());
        inner.push(text(format!(
            "**{} Needs you**",
            state(WorkState::NeedsYou)
        )));
        for v in needs.iter().take(cn) {
            inner.extend(need_parts(v, &at(v), ""));
        }
    }
    let panels = panel_lines(p.panels, now_ms, cw);
    if !panels.is_empty() {
        inner.push(separator());
        inner.push(text(panels.join("\n")));
    }
    if !working.is_empty() {
        inner.push(separator());
        inner.push(text(working_lines(working, now_ms, cw, &at).join("\n")));
    }
    if !done.is_empty() {
        inner.push(separator());
        let mut lines = vec![format!("**{} Done**", state(WorkState::Done))];
        lines.extend(done.iter().take(cd).map(|v| done_line(v, &at(v), "")));
        inner.push(text(lines.join("\n")));
    }
    if stored {
        inner.push(separator());
        let open = if kept.is_empty() { show.open() } else { kept };
        inner.push(text(finished_lines(open, p.history, cd)));
    }
    inner.push(separator());
    let mut again = vec![button(
        format!("{REFRESH}{}", show.id()),
        "↻ Refresh",
        Look::Secondary,
    )];
    if show != Show::Open {
        let back = format!("{REFRESH}{}", Show::Open.id());
        again.push(button(back, "Back to now", Look::Secondary));
    }
    again.extend(p.kept.and_then(|k| keep_button(show, k)));
    inner.push(row(again));
    inner.extend(drawer_row(show, p.drawers));
    let options: Vec<(String, String)> = needs
        .iter()
        .take(cn)
        .map(|v| ("🔴", v))
        .chain(working.iter().rev().take(cw).map(|v| ("⚙️", v)))
        .chain(done.iter().take(cd).map(|v| ("✅", *v)))
        .map(|(m, v)| (format!("{m} {}", title_of(v)), v.id.clone()))
        .chain(super::panel_card::choices(p.panels))
        .take(MAX_CHOICES)
        .collect();
    if !options.is_empty() {
        inner.push(select(PICK, "Open a task…", &options));
    }
    inner.push(text(format!("-# as of {}", ago(now_ms))));
    vec![container(Some(0x3E_63_DD), inner)]
}

/// `/tasks`' message for `show`, within Discord's limits (the parts' tails
/// fold as they do on the board).
pub fn render(show: Show, p: &Parts<'_>, now_ms: u64) -> Vec<Value> {
    let stored = show.stored() || (show == Show::Open && p.kept.is_some_and(|k| !k.is_empty()));
    let mut caps = [7, 12, if stored { history::SHOWN } else { 8 }];
    loop {
        let c = build(show, p, caps, now_ms);
        if validate(&c).is_ok() {
            return c;
        }
        let shown = [
            p.needs.len().min(caps[0]),
            (p.working.len() + p.panels.len()).min(caps[1]),
            if stored { p.history.len() } else { 0 }
                .max(p.done.len())
                .min(caps[2]),
        ];
        match (0..3).max_by_key(|&i| shown[i]).filter(|&i| shown[i] > 0) {
            Some(i) => caps[i] -= 1,
            None => return c,
        }
    }
}

/// How a state ranks in the choices: needs you, working, ended.
fn rank(s: WorkState) -> u8 {
    match s {
        WorkState::NeedsYou => 0,
        s if s.working() => 1,
        _ => 2,
    }
}

/// `/task name:`'s choices as `(name, value)`: the tasks among `views`
/// matching `typed`, ranked, at most [`MAX_CHOICES`] with `new` first.
pub fn task_choices(views: &[WorkView], typed: &str) -> Vec<(String, String)> {
    let typed = typed.trim().trim_start_matches('…').to_lowercase();
    let mut tasks: Vec<&WorkView> = views
        .iter()
        .filter(|v| v.kind == WorkKind::Task)
        .filter(|v| {
            typed.is_empty()
                || v.title.to_lowercase().contains(&typed)
                || v.id.to_lowercase().contains(&typed)
                || short(&v.id).to_lowercase().contains(&typed)
        })
        .collect();
    tasks.sort_by_key(|v| {
        (
            rank(v.state),
            std::cmp::Reverse(v.ended_at_ms.unwrap_or(v.state_since_ms)),
            v.id.clone(),
        )
    });
    let mut out = Vec::new();
    if typed.is_empty() || NEW.starts_with(&typed) {
        out.push(("➕ New task".to_string(), NEW.to_string()));
    }
    out.extend(tasks.into_iter().map(|v| {
        let mark = match v.state {
            WorkState::NeedsYou => "🔴",
            WorkState::Waiting if super::task_view::waits_to_start(v) => "🕒",
            s if s.working() => "⚙️",
            WorkState::Done => "✅",
            WorkState::Failed => "❌",
            _ => "⛔",
        };
        (
            clip(&format!("{mark} {} …{}", title_of(v), short(&v.id)), 100),
            v.id.clone(),
        )
    }));
    out.truncate(MAX_CHOICES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::v2::{custom_ids, texts};
    use theseus_protocol::{Attention, Level};

    fn view(n: usize, state: WorkState, title: &str) -> WorkView {
        let at = 1_790_000_000_000 + n as u64;
        WorkView {
            moved_to: None,
            forum_url: None,
            id: format!("exe_01J0000000000000000000{n:04}"),
            kind: WorkKind::Task,
            position: n as u64,
            at_ms: 0,
            parent: None,
            root: "exe_chat".into(),
            session_id: Some(format!("ses_{n}")),
            title: title.into(),
            place: None,
            state,
            previous: None,
            attention: Attention {
                level: Level::Working,
                label: String::new(),
                since_ms: 0,
            },
            started_at_ms: at,
            state_since_ms: at,
            ended_at_ms: state.ended().then_some(at),
            doing: None,
            progress: None,
            cost: None,
            eta: None,
            question: None,
            report: None,
            woke: None,
            below: None,
            why: None,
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
            data: None,
            panel: None,
            started: None,
            shelf: None,
            card: None,
            cleared_at_ms: None,
        }
    }

    #[test]
    fn the_choices_rank_needs_you_first_then_working_then_ended_and_stop_at_25() {
        let mut v = vec![
            view(1, WorkState::Done, "Old chart"),
            view(2, WorkState::Running, "Paint the buoy"),
            view(3, WorkState::NeedsYou, "Count the tides"),
        ];
        let c = task_choices(&v, "");
        assert_eq!(c[0].1, NEW);
        let order: Vec<&str> = c[1..].iter().map(|x| x.1.as_str()).collect();
        assert_eq!(
            order,
            [
                "exe_01J00000000000000000000003",
                "exe_01J00000000000000000000002",
                "exe_01J00000000000000000000001"
            ]
        );
        for n in 10..60 {
            v.push(view(n, WorkState::Running, "Another task"));
        }
        assert_eq!(task_choices(&v, "").len(), MAX_CHOICES);
        assert!(task_choices(&v, "")
            .iter()
            .all(|c| c.0.chars().count() <= 100));
    }

    #[test]
    fn what_was_typed_narrows_by_title_and_by_short_id_and_new_leaves_with_it() {
        let v = vec![
            view(1, WorkState::Running, "Paint the buoy"),
            view(2, WorkState::Running, "Chart the reef"),
        ];
        let by_title = task_choices(&v, "REEF");
        assert_eq!(by_title.len(), 1);
        assert!(by_title[0].0.contains("Chart the reef"));
        let by_id = task_choices(&v, "0001");
        assert_eq!(by_id.len(), 1);
        assert!(by_id[0].0.contains("Paint the buoy"));
        assert_eq!(task_choices(&v, "ne")[0].1, NEW);
        assert!(task_choices(&v, "reef").iter().all(|c| c.1 != NEW));
    }

    #[test]
    fn show_keeps_only_its_part_and_the_message_stays_valid() {
        let needs = [view(1, WorkState::NeedsYou, "Count the tides")];
        let working = [view(2, WorkState::Running, "Paint the buoy")];
        let p = Parts {
            needs: &needs,
            working: &working,
            done: &[],
            panels: &[],
            history: &[],
            drawers: &[],
            kept: None,
            places: super::super::board_v2::no_links(),
        };
        let now = 1_790_000_100_000;
        let only = render(Show::Working, &p, now);
        assert_eq!(validate(&only), Ok(()));
        let t = texts(&only).join("\n");
        assert!(
            t.contains("Paint the buoy") && !t.contains("Count the tides"),
            "{t}"
        );
        assert!(custom_ids(&only).contains(&"tb:refresh:working".to_string()));
        let all = render(Show::Open, &p, now);
        let t = texts(&all).join("\n");
        assert!(
            t.contains("Paint the buoy") && t.contains("Count the tides"),
            "{t}"
        );
        // The store's finished tasks join `done` and `all`, and `open` never shows them.
        let past = [Row {
            short: "c7d8e9".into(),
            title: "Chart the reef".into(),
            ended: history::Ended::Done,
            at_ms: now - 3 * 86_400_000,
            cost_usd: 0.42,
            said: Some("The reef is charted.".into()),
            link: None,
            shelf: Some(Shelf::Done),
        }];
        let p = Parts {
            history: &past,
            ..p
        };
        let done = Show::parse("done").unwrap();
        for (show, wants) in [(done, true), (Show::All, true), (Show::Open, false)] {
            let c = render(show, &p, now);
            assert_eq!(validate(&c), Ok(()));
            let t = texts(&c).join("\n");
            assert_eq!(t.contains("Chart the reef"), wants, "{show:?}: {t}");
        }
        let done = texts(&render(done, &p, now)).join("\n");
        assert!(
            !done.contains("Paint the buoy") && done.contains("1 finished"),
            "{done}"
        );
        assert_eq!(Show::parse("open"), Some(Show::Open));
        assert_eq!(Show::parse("needs_you"), Some(Show::NeedsYou));
        assert_eq!(Show::parse("nope"), None);
    }

    /// The drawers stand under the list, each with how many are in it and one press away, and one press goes back. No two
    /// buttons have one id, which Discord refuses.
    #[test]
    fn each_drawer_is_a_press_away_with_its_number() {
        let full: Vec<(Shelf, usize)> = (Shelf::ALL.into_iter())
            .filter(|s| !s.is_now() && *s != Shelf::Quiet)
            .zip(1..)
            .collect();
        let p = Parts {
            needs: &[],
            working: &[],
            done: &[],
            panels: &[],
            history: &[],
            drawers: &full,
            kept: Some(Drawers::default()),
            places: super::super::board_v2::no_links(),
        };
        for show in ["open", "done", "agents", "all", "done+agents"] {
            let c = render(Show::parse(show).unwrap(), &p, 1_790_000_100_000);
            assert_eq!(validate(&c), Ok(()));
            let ids = custom_ids(&c);
            let apart: std::collections::BTreeSet<&String> = ids.iter().collect();
            assert_eq!(apart.len(), ids.len(), "{ids:?}");
            let open = Show::parse(show).unwrap().open();
            for d in ["done", "failed", "dismissed", "dropped", "agents"] {
                let then = open.flipped(Shelf::parse(d).unwrap());
                let id = if then.is_empty() {
                    "open".into()
                } else {
                    then.id()
                };
                assert!(
                    ids.contains(&format!("{REFRESH}{id}")),
                    "{show}, {d}: {ids:?}"
                );
            }
            let raw = serde_json::to_string(&c).unwrap();
            assert_eq!(
                raw.contains("\"Agents 5\""),
                !show.contains("agents"),
                "{raw}"
            );
            assert_eq!(raw.contains("▾ Agents 5"), show == "done+agents", "{raw}");
        }
        let none = Parts { drawers: &[], ..p };
        let c = render(Show::Open, &none, 1_790_000_100_000);
        assert_eq!(custom_ids(&c), [format!("{REFRESH}open")]);
    }

    fn past(n: usize, shelf: Shelf) -> Row {
        Row {
            short: format!("{n:06}"),
            title: format!("{} {n}", shelf.name()),
            ended: history::Ended::Done,
            at_ms: 1_790_000_000_000 - n as u64,
            cost_usd: 0.1,
            said: None,
            link: None,
            shelf: Some(shelf),
        }
    }

    /// Two open drawers are two lists, each with its number and some of its own, however long the first is.
    #[test]
    fn several_drawers_stand_open_beside_each_other() {
        let rows: Vec<Row> = (0..40)
            .map(|n| past(n, Shelf::Done))
            .chain([past(1, Shelf::Failed), past(2, Shelf::Failed)])
            .collect();
        let show = Show::parse("failed+done").unwrap();
        assert_eq!(show.id(), "done+failed", "in the drawers' order");
        let p = Parts {
            needs: &[],
            working: &[],
            done: &[],
            panels: &[],
            history: &rows,
            drawers: &[(Shelf::Done, 40), (Shelf::Failed, 2)],
            kept: None,
            places: super::super::board_v2::no_links(),
        };
        let c = render(show, &p, 1_790_000_100_000);
        assert_eq!(validate(&c), Ok(()));
        let t = texts(&c).join("\n");
        for want in [
            "**Done** 40",
            "Done 0",
            "**Failed** 2",
            "Failed 1",
            "Failed 2",
        ] {
            assert!(t.contains(want), "{want}: {t}");
        }
        assert!(
            !serde_json::to_string(&c).unwrap().contains(KEEP),
            "nobody else is told of keeping"
        );
    }

    /// What he keeps open stands under what is now, and one press ends it; a set that is not kept yet offers to be.
    #[test]
    fn what_he_keeps_open_stands_under_what_is_now() {
        let working = [view(2, WorkState::Running, "Paint the buoy")];
        let rows = [past(1, Shelf::Done), past(2, Shelf::Failed)];
        let of = |kept: &str| Parts {
            needs: &[],
            working: &working,
            done: &[],
            panels: &[],
            history: &rows,
            drawers: &[(Shelf::Done, 1), (Shelf::Failed, 1)],
            kept: Drawers::parse(kept),
            places: super::super::board_v2::no_links(),
        };
        let now = 1_790_000_100_000;
        let c = render(Show::Open, &of("done+failed"), now);
        assert_eq!(validate(&c), Ok(()));
        let t = texts(&c).join("\n");
        assert!(
            t.contains("Paint the buoy") && t.contains("**Failed** 1"),
            "{t}"
        );
        assert!(custom_ids(&c).contains(&format!("{KEEP}none")));
        // What has just finished stays in sight, unless a drawer that is kept open lists it.
        let mut fresh = view(4, WorkState::Done, "Buy salt");
        fresh.shelf = Some(Shelf::Done);
        let fresh = [fresh];
        let shows = |kept: &str| {
            let p = Parts {
                done: &fresh,
                ..of(kept)
            };
            let t = texts(&render(Show::Open, &p, now)).join("\n");
            t.contains("Buy salt")
        };
        assert_eq!(
            (shows("none"), shows("failed"), shows("done")),
            (true, true, false)
        );
        let c = render(Show::parse("failed").unwrap(), &of("none"), now);
        assert!(custom_ids(&c).contains(&format!("{KEEP}failed")));
        let c = render(Show::parse("failed").unwrap(), &of("failed"), now);
        assert!(
            !serde_json::to_string(&c).unwrap().contains(KEEP),
            "it is kept already"
        );
    }

    /// A button of a message from before several could be open names one drawer; a name that is none is refused.
    #[test]
    fn a_set_is_read_from_its_own_words_and_an_old_one_still() {
        for d in Shelf::ALL.into_iter().filter(|s| !s.is_now()) {
            assert_eq!(
                Show::parse(d.as_str()),
                Some(Show::Drawers(Drawers::of([d])))
            );
        }
        let all = Drawers::of(Shelf::ALL);
        assert_eq!(Drawers::parse(&all.id()), Some(all));
        assert!(
            format!("{REFRESH}{}", all.id()).len() <= 100,
            "Discord's longest id"
        );
        for no in ["done+in_flight", "done+", "", "none"] {
            assert_eq!(Show::parse(no), None, "{no}");
        }
    }

    /// Where a task belongs stands after its name, where it may be said.
    #[test]
    fn a_line_says_where_its_task_belongs() {
        let working = [view(2, WorkState::Running, "Paint the buoy")];
        let places = [(
            working[0].id.clone(),
            "Harbour survey › Drawings".to_string(),
        )]
        .into();
        let p = Parts {
            needs: &[],
            working: &working,
            done: &[],
            panels: &[],
            history: &[],
            drawers: &[],
            kept: None,
            places: &places,
        };
        let t = texts(&render(Show::Open, &p, 1_790_000_100_000)).join("\n");
        assert!(
            t.contains("**Paint the buoy** in Harbour survey › Drawings · "),
            "{t}"
        );
    }

    /// What needs the owner stands first in every drawer, and the agents' own running tasks are in theirs alone.
    #[test]
    fn a_drawer_never_leaves_out_what_needs_him() {
        for d in Shelf::ALL.into_iter().filter(|s| !s.is_now()) {
            let show = Show::parse(d.as_str()).unwrap();
            assert!(show.wants(Show::NeedsYou) && show.stored(), "{d:?}");
            assert_eq!(show.wants(Show::Working), d == Shelf::Agents, "{d:?}");
            assert!(show.takes(Some(d)) && !show.takes(Some(Shelf::NeedsYou)));
        }
        assert_eq!(Show::parse("in_flight"), None);
    }
}
