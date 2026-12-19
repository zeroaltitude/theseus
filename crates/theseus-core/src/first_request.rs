//! The first request's budget in tokens, as sent (theseus-to0xw).
//!
//! A fresh session's first request is counted for a kind of place the way the
//! provider bills it: the deferred tools at their constant and the search tool
//! at its size (`ProviderRequest::census`), at the model's figures. It is the
//! number `theseus census --place <kind>` prints as the request's total, and
//! it is deterministic: nothing is sent and no network is read. It runs in the
//! bench and in `census`, never on a turn's path.
//!
//! The owner's rule for what loads: tools are deferred by default, and one is
//! always loaded only with ledger evidence of use in about 1 of 5 sessions of
//! that place. [`ALWAYS_LOADED`] names every tool a place loads in its first
//! request, each with its reason, and a test fails a tool that is loaded and
//! not named there: adding a tool to a place's loaded set is a decision with
//! its evidence written beside it.

use anyhow::Result;
use serde_json::Value;

use crate::catalog::TokenRates;
use crate::tools_defer::{PlaceKind, FIND, SEARCH_TOOL};

/// The most tokens a cli or task place's first request may be, as sent: today's figure and a tenth over, to
/// the nearest hundred, as the channel's and the headless run's are. 8_000 until every request was the view's
/// (issue 44: its memory page and its own blocks, about 931 tokens in every place), measured then by `bench
/// turn` at 8_677 in the cli and 7_878 in a task: 9_500. 9_500 until the default safe tools of issue 72 (the owner's
/// amendment to #230: `fs_stat`, `git_status`, `git_show`, `proc_list`, `host_info` and `time_wait` in the files and commands
/// families every place loads, 1,369 tokens), measured then by `bench turn` at 9_834 in the cli and 9_764 in a task: the rule
/// again, to the nearest hundred, 10_800. 10_800 until three groups were loaded in full from a fresh context and the
/// rest named in a menu (issue 137: commands, files and look, with `tools_find` and `tools_describe`), measured then by
/// `theseus census` at 12_774 in the cli and a task (the default config): the rule again, to the nearest hundred, 14_100,
/// by the owner's signed raise.
pub const CLI_TASK_TOKENS: u64 = 14_100;
/// The most in the owner's DM place.
pub const DM_TOKENS: u64 = 15_000;
/// A shared channel's and a headless run's: today's figure (2026-10-15, the
/// default config) and a tenth over, to the hundred; never above the DM's.
/// The channel's rose from 7_900 to 8_000 on 2026-10-25 (theseus-dgbcx), so the
/// owner's longer Spoken-aloud line fits, and from 8_000 to 8_900 the same day,
/// the rule applied again to the figure measured with `task.create`'s `because`,
/// `check_of` and `profile` descriptions restored in full (8_010 in the owner's
/// shape, 7_563 in the defaults), which the 7_900 squeeze had cut. 8_900 until
/// every request was the view's (issue 44), measured then by `bench turn` at
/// 8_848, 52 of room: the rule again, to the nearest hundred, 9_700.
pub const CHANNEL_TOKENS: u64 = 9_700;
/// A headless run's. Measured on 2026-11-10 at 12889bcf by the `tests_first_request` rig (the default config,
/// then the owner's shape): 8_156 and 8_268 tokens, so 444 and 332 of room (5.2% and 3.9%). The review that
/// opened this row read 8_005; the 151 since are not attributed (the clone's history is shallow). Left at 8_600:
/// the rule above would make it 9_100, and no tool's reason has lapsed. Raise it only with a new measured figure.
/// That figure: 9_212 by `bench turn` once every request was the view's (issue 44), over 8_600; the rule, to the
/// nearest hundred, makes it 10_100. 10_100 until the default safe tools of issue 72 (1,369 tokens), measured then by `bench
/// turn` at 11_095: the rule again, to the nearest hundred, 12_200. 12_200 until the three groups and the menu of issue
/// 137, measured then by `theseus census` at 12_774: the rule again, to the nearest hundred, 14_100, by the owner's
/// signed raise.
pub const HEADLESS_TOKENS: u64 = 14_100;

/// The tool-loading budgets: what `tools_defer::PlaceKind::tools_budget_tokens` reads, the line learned families are
/// demoted under and word-cued or judged admission starts from (`tools_defer::fit`, `want`). Each is the tool-loading
/// budget, held at the value before issue 44 while the first request's own budget was restated (cli and task 8_000, DM
/// 15_000, channel 8_900, headless 8_600), and raised once, by the owner's "a) yes" of 2026-12-06 (issue 77: the
/// default safe tools of issue 72 left the cli, a task and a headless run no room for a learned family, and the DM,
/// with his personas, none for its learned `aws`). The raise is the rule the first request's budgets follow, applied to
/// what moved: the tools' cost as the tool-loading total counts it, 1_369 tokens in a cli, a task, the DM and a headless
/// run and about 850 in a shared channel (which is offered three of them, under `[places] public_paths`), and a tenth
/// over, to the nearest hundred: 1_500 and 900. That gives back the room each place had, and nothing a place did not
/// have: the owner's own cli still demotes a learned family of 1_194 tokens (`aws`), as `tests_trim_tokens` holds.
/// `docs/design/safe-tools.md`, "What they cost".
///
/// A cli or task place's: 8_000, then 9_500.
pub const TOOLS_CLI_TASK_TOKENS: u64 = 9_500;
/// The owner's DM place's: 15_000, then 16_500.
pub const TOOLS_DM_TOKENS: u64 = 16_500;
/// A shared channel's: 8_900, then 9_800.
pub const TOOLS_CHANNEL_TOKENS: u64 = 9_800;
/// A headless run's: 8_600, then 10_100.
pub const TOOLS_HEADLESS_TOKENS: u64 = 10_100;

/// The budget of a kind of place: its census name (`cli`, `dm`, `channel`,
/// `task`, `headless`). `harness` has none: it is the benchmark's profile.
pub fn budget(place: &str) -> Option<u64> {
    match PlaceKind::parse(place)? {
        PlaceKind::Cli | PlaceKind::Task => Some(CLI_TASK_TOKENS),
        PlaceKind::Dm => Some(DM_TOKENS),
        PlaceKind::Channel => Some(CHANNEL_TOKENS),
        PlaceKind::Headless => Some(HEADLESS_TOKENS),
    }
}

/// What a fresh session's first request is on a kind of place.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstRequest {
    /// The whole request, in tokens as sent.
    pub tokens: u64,
    /// The tools it loads: not deferred, and neither the search tool nor `tools_find`.
    pub loaded: Vec<String>,
}

impl crate::rpc::Core {
    /// The first request of a fresh session on `place`, counted as the census counts it.
    pub fn first_request(&self, place: &str) -> Result<FirstRequest> {
        let (live, _) = self.live_profile();
        let next = self.runner.census_request(None, place, &live)?;
        let rates = TokenRates::of(&next.target.model);
        let tokens = crate::census::census_parts(&next.compiled.request, &next, rates).total_tokens;
        let loaded = next
            .compiled
            .request
            .tools
            .iter()
            .filter(|t| t.get("defer_loading") != Some(&Value::Bool(true)))
            .filter_map(|t| t["name"].as_str())
            .filter(|n| *n != SEARCH_TOOL && *n != FIND)
            .map(str::to_string)
            .collect();
        Ok(FirstRequest { tokens, loaded })
    }
}

/// The tools a place loads, each with the place kinds that load it and why.
/// The reason is the evidence: where the ledger shows the use it says so;
/// where it has not been read yet, it says that the entry is a committed
/// default (`tools_defer::PlaceKind::defaults`, `[tools.defer] always_loaded`)
/// the ledger's use column confirms or removes.
pub const ALWAYS_LOADED: &[(&str, &[&str], &str)] = &[
    (
        "fs_read",
        &["cli", "dm", "task", "headless"],
        "files: the work itself; always_loaded by default",
    ),
    ("fs_list", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    (
        "fs_stat",
        &["cli", "dm", "task", "headless"],
        "files: what `ls -l`, `wc -l`, `du` and `df` were run in a shell for, as a read; the owner's amendment to #230 \
         (2026-12-05), from the ledger's asks since 2026-09-26: about 24 of 52 `proc.run` asks were plain reads, \
         listings and counts; always_loaded by default",
    ),
    ("fs_glob", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("fs_grep", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("fs_edit", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("fs_patch", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("fs_write", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("git_diff", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    ("git_log", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    (
        "git_status",
        &["cli", "dm", "task", "headless"],
        "files: what `git status` was run in a shell for, as a read, natively; the owner's amendment to #230 (2026-12-05); \
         always_loaded by default",
    ),
    (
        "git_show",
        &["cli", "dm", "task", "headless"],
        "files: what `git show` and `git show REV:PATH` were run in a shell for, as a read, natively; the owner's amendment \
         to #230 (2026-12-05); always_loaded by default",
    ),
    ("text_diff", &["cli", "dm", "task", "headless"], "files: always_loaded by default"),
    (
        "file_read",
        &["cli", "dm", "task", "headless"],
        "files: reads what people gave the model; always_loaded by default",
    ),
    (
        "proc_run",
        &["cli", "dm", "task", "headless"],
        "commands: the work itself; always_loaded by default",
    ),
    (
        "proc_list",
        &["cli", "dm", "task", "headless"],
        "commands: what `ps`, `pgrep` and `pidof` were run in a shell for, as a read with the looks' wall (the owner's own \
         turn); the owner's amendment to #230 (2026-12-05); always_loaded by default",
    ),
    (
        "host_info",
        &["cli", "dm", "task", "headless"],
        "commands: what `date`, `uname`, `uptime`, `free` and `df` were run in a shell for, as a read with the looks' wall \
         (the owner's own turn); the owner's amendment to #230 (2026-12-05); always_loaded by default",
    ),
    ("job_read", &["cli", "dm", "task", "headless"], "commands: reads a proc_run's job; always_loaded"),
    ("job_wait", &["cli", "dm", "task", "headless"], "commands: waits for a proc_run's job; always_loaded"),
    ("job_stop", &["cli", "dm", "task", "headless"], "commands: stops a proc_run's job; always_loaded"),
    (
        "time_wait",
        &["cli", "dm", "task", "headless"],
        "commands: what `sleep` was run in a shell for, as a read a person's message ends at once; the owner's amendment to \
         #230 (2026-12-05) (the ledger's `proc.run` asks held `sleep` among the plain reads); always_loaded by default",
    ),
    (
        "context_history",
        &["dm", "channel"],
        "history: offered on every turn by the owner's design of 2026-11-21 (issue 44); a cli, task or headless \
         first request has no room for it under its budget, so there it is deferred",
    ),
    (
        "term_open",
        &["headless"],
        "terminals: a committed default of headless runs (programs that want a screen)",
    ),
    ("term_send", &["headless"], "terminals: headless default"),
    ("term_read", &["headless"], "terminals: headless default"),
    ("term_close", &["headless"], "terminals: headless default"),
    (
        "task_create",
        &["channel"],
        "tasks: a committed default of channel (PlaceKind::defaults); the DM defers them (no call in 30 days)",
    ),
    ("task_update", &["channel"], "tasks: channel default"),
    ("task_close", &["channel"], "tasks: channel default"),
    ("task_claim", &["channel"], "tasks: channel default"),
    ("task_split", &["channel"], "tasks: channel default"),
    ("task_ask", &["channel"], "tasks: channel default"),
    (
        "wake_at",
        &["dm", "channel"],
        "reminders: a person's ask; dm and channel default",
    ),
    ("wake_move", &["dm"], "reminders: dm default"),
    ("wake_cancel", &["dm"], "reminders: dm default"),
    (
        "web_search",
        &["dm", "channel"],
        "web: a committed default of dm (PlaceKind::defaults), offered where a search key is set; 5 calls in 30 days \
         (install #30's census)",
    ),
    (
        "http_fetch",
        &["dm", "channel"],
        "web: a committed default of dm (PlaceKind::defaults); a shared channel's public tool",
    ),
    (
        "channel_post",
        &["channel"],
        "channels: a shared channel is offered the public tools alone, and none is deferred; a DM defers them",
    ),
];

/// Whether `tool` is named for `place` in [`ALWAYS_LOADED`].
pub fn allowed(place: &str, tool: &str) -> bool {
    ALWAYS_LOADED
        .iter()
        .any(|(t, places, _)| *t == tool && places.contains(&place))
}
