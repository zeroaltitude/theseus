//! The tool families (theseus-7m7w.2): every tool Theseus offers belongs to
//! one, and a request loads whole families or none of one.
//!
//! A family is a coarser thing than `Tool::family()`, which is the name's
//! first dotted part (`fs`, `git`, `text`): `files` holds those three and
//! `file.read`. The classification is by the tool's wire name, so it needs
//! nothing of the registry and a request's tool definitions are enough; a
//! tool it does not know is in `other`, which always loads, so a new tool is
//! never hidden before someone puts it in a family (a test fails the build
//! when a registered tool is in `other`).

use serde::{Deserialize, Serialize};

/// The family of an unknown tool: always loaded.
pub const OTHER: &str = "other";
/// The family of `tools_find`: loaded wherever it is offered.
pub const TOOLS: &str = "tools";
/// The family of the task tools: deferred in a DM, loaded for a message that asks for a task
/// (`want::asks_for_task`, theseus-gg78p).
pub const TASKS: &str = "tasks";
/// The family of `task_wait` and `task_fan_out`.
pub const HELPERS: &str = "helpers";
/// The family of `card_observed` (theseus-6f8t0): what has been learned about
/// the owner from his own words, deferred everywhere.
pub const CARD: &str = "card";
/// The family of `context_history` (issue 44): loaded where the first request has room for it.
pub const HISTORY: &str = "history";

/// The families, with the line that says what each holds. An MCP server's
/// tools are the family `mcp:<server>`, outside this table.
pub const FAMILIES: &[(&str, &str)] = &[
    (
        "files",
        "read, search, edit and write files; git history and diffs; read the files people gave you",
    ),
    (
        "commands",
        "run programs and shell commands; read, wait for and stop their background jobs; list processes, read the machine's facts, pause a while",
    ),
    ("web", "search the web and fetch web pages"),
    (
        TASKS,
        "tasks and sub-sessions, and the task graph; background work with a budget is task_create",
    ),
    // `task_wait` and `task_fan_out` (theseus-z9mze.2, .3) are a family of their
    // own, which no place loads and a request to start a task does not: the
    // tasks family loads whole on that cue, and these tools add to the owner's
    // locked DM task flow's request (and the shared channel's, which is at its
    // budget). A search finds them, and a later row (theseus-z9mze.4) gives them a cue.
    (
        HELPERS,
        "wait in this turn for the tasks you started and read their reports; start helpers that each read one area at once",
    ),
    (
        "reminders",
        "wakes and reminders: set one, move it, cancel it",
    ),
    (
        "routines",
        "routines that run on a schedule, and watches that tell you when something changes",
    ),
    (
        HISTORY,
        "read further back through this place's history, one line an exchange, and open one",
    ),
    // Deferred everywhere (theseus-6f8t0): the owner asks what has been
    // learned about him now and then, nowhere near one session in five, so
    // `first_request::ALWAYS_LOADED` is not where it belongs; a search for
    // the question finds it.
    (
        CARD,
        "what you have learned or noticed about the owner lately, from their own words, which is on their card only once they answer",
    ),
    (
        "terminals",
        "interactive programs on a terminal: open, send keys, read the screen, close",
    ),
    (
        "sudo",
        "run one command as root with sudo; each call waits for the owner's own press of Approve",
    ),
    (
        "code",
        "language servers: read or replace a symbol by name, definitions, references, implementations, calls, diagnostics, renames",
    ),
    ("channels", "post to other places and channels"),
    // The typed GitHub review acts (issue 92): offered only where `[github.acts]` names a repository.
    (
        "github",
        "GitHub pull-request review: reply in a review thread, resolve or unresolve it, comment on a pull request, delete your own comment",
    ),
    // The AWS tools are five families, by use (theseus-3msy0): the whole set is 6,869
    // tokens, more than any place can add, and a message that names one tool needs only
    // that tool's family (each is at most 1,300 tokens; `aws::tests` holds the cap).
    (
        "aws",
        "AWS: any API call, the API catalog, and who the account is",
    ),
    ("aws-s3", "AWS S3: list, read and write buckets and objects"),
    (
        "aws-logs",
        "AWS CloudWatch Logs: Insights queries and recent log lines",
    ),
    (
        "aws-review",
        "AWS account review: what Theseus made, what it cost, and CloudTrail's event history",
    ),
    (
        "aws-stacks",
        "AWS CloudFormation stacks: plan, apply, status and delete",
    ),
    (
        "aws-tags",
        "AWS tags: list the account's resources with their tags, and set or remove tags by ARN",
    ),
    (
        "aws-hands",
        "AWS hands: run a command as hands on Lambda or Fargate",
    ),
    // Google Workspace (the Google design, §3): every tool is deferred, in three
    // families by use.
    ("mail", "Gmail: search, read, draft, send and label mail"),
    ("calendar", "Google Calendar: read events, create, change and cancel them"),
    (
        "docs",
        "Google Drive, Docs, Sheets and Slides: find, read, write and share files; any Google API call",
    ),
    (
        "ask",
        "ask the owner a question with options, and wait for the answer",
    ),
    (
        "projects",
        "long-term projects: attach this conversation to one",
    ),
    (
        "plan",
        "plan mode: put a plan to the owner for approval, and mark its steps as you do them",
    ),
    ("extensions", "propose a new extension of your own tools"),
    (
        "settings",
        "read and change Theseus's own settings (a budget, a cap, a switch, a server) or restart it, on the owner's word; the settings file is never opened, so do not use the shell for it",
    ),
    (
        "look",
        "look at Theseus itself (models, provider keys, health, build) and at the vault's names, with no shell: the vault's program has no session by design",
    ),
    // Issue 118: its own family, since the looks' is held to a token bound.
    (
        "classifications",
        "Jev's classifications by the moment in the loop each judges, their stored rubrics, and a search of their past judgments",
    ),
    (
        "profile",
        "ask another model profile a question, hand it work to DO with tools, or put this conversation on one, with no shell: Theseus's own command line in a shell is not the way",
    ),
    (
        "vault",
        "use a secret that is in the vault, by its name: the daemon finds the item and field, checks it can read them, and the owner approves one card, or send one in an HTTPS request to one address; its value never reaches you, and the vault's program in a shell has no session by design",
    ),
    (
        "prompt-files",
        "read and change the files that are Theseus's own prompt text (its context files and each persona's file), on the owner's word; the daemon writes them after the owner's yes, so do not use the shell or a file tool for them",
    ),
    (
        "sign-in",
        "offer the owner a Sign in button for an MCP server that signs in, or Jev's waiting people as cards with Accept and Reject; only his own press begins or answers anything",
    ),
    (
        "mcp-restart",
        "start an MCP server again that failed or is stuck, on the owner's word, and see whether it came up; it changes no setting",
    ),
    (
        "self",
        "propose and inspect changes to Theseus itself, and list what is open on its own development",
    ),
    // Issue 102: deferred everywhere; the owner asks for it in his own words.
    (
        "defcon",
        "acknowledge DEFCON's open hard signals for the owner: a card lists every one, and his own press of Approve acknowledges them",
    ),
    // Issue 83: deferred everywhere; the owner asks for it in his own words.
    (
        "rex",
        "the owner's Rex terminal multiplexer: list its sessions and panes, read a pane's screen, and, on his own press each time, open a pane, type into one or press keys",
    ),
    // Issue 125: runs the owner starts in his own words, each on his own press.
    (
        "owner-runs",
        "the owner's own runs, each on his press of a card that says what it does: judge his recorded history with a classification, import a notes directory into memory",
    ),
];

/// What `mcp:<server>` holds.
pub fn mcp_summary(server: &str) -> String {
    format!("the tools of the {server} MCP server")
}

/// The family of a tool, by its wire name.
pub fn of_wire(wire: &str) -> String {
    if let Some(rest) = wire.strip_prefix("mcp__") {
        let server = rest.split("__").next().unwrap_or(rest);
        return format!("mcp:{server}");
    }
    // A loaded flow is a family of its own (theseus-pw1q.21.4).
    if let Some(name) = wire.strip_prefix(crate::flow::tool::WIRE_PREFIX) {
        return format!("flow:{name}");
    }
    let family = match wire {
        "tools_find" | "tools_describe" => TOOLS,
        "context_history" => HISTORY,
        "file_read" => "files",
        "card_observed" => CARD,
        "proc_run" | "proc_list" | "host_info" | "time_wait" => "commands",
        // A command as root loads only when asked for (lane D).
        "proc_sudo" => "sudo",
        // DEFCON's acknowledgement, the owner's press (issue 102): deferred everywhere.
        "defcon_ack" => "defcon",
        // Judging recorded history, the owner's press each run (issue 125): deferred everywhere.
        "judge_backfill" => "owner-runs",
        // Importing agent notes, the owner's press each time (issue 127): deferred everywhere.
        "import_notes" => "owner-runs",
        "owner_ask" => "ask",
        // The files that are Theseus's own prompt text (issue 23) are a family
        // of their own: the settings' family is held to a token bound.
        "config_propose_file" | "config_read_file" => "prompt-files",
        // The owner's Sign in button for an MCP server (issue 59): its own
        // family, for the same bound.
        "mcp_sign_in_offer" | "google_sign_in_offer" | "alerts_confirm_offer" => "sign-in",
        // An MCP server started again (issue 70): its own family, since the settings' is held to a
        // token bound and this tool is the owner's one line, not a setting.
        "mcp_restart" => "mcp-restart",
        // Jev's classifications (issue 118): a look by its wall, a family of its own by its size.
        "look_classifications" => "classifications",
        "ontology_proposals_offer" => "sign-in",
        "task_wait" | "task_fan_out" => HELPERS,
        // A request with a key from the vault loads with the vault's tools (issue 65).
        "http_request" => "vault",
        _ => match wire.split('_').next().unwrap_or("") {
            "fs" | "git" | "text" => "files",
            "job" => "commands",
            "web" | "http" => "web",
            "task" => "tasks",
            "wake" => "reminders",
            "routine" | "watch" => "routines",
            "project" => "projects",
            "plan" => "plan",
            "term" => "terminals",
            "lsp" | "code" => "code",
            "channel" => "channels",
            "github" => "github",
            "aws" => aws_family(wire),
            "gmail" => "mail",
            "calendar" => "calendar",
            "drive" | "sheets" | "slides" | "google" => "docs",
            "extend" => "extensions",
            "config" | "daemon" | "mcp" => "settings",
            "look" => "look",
            "profile" => "profile",
            "vault" => "vault",
            "self" => "self",
            "rex" => "rex",
            _ => OTHER,
        },
    };
    family.to_string()
}

/// The family of an AWS tool, by use: the generic call, the catalog and the identity are `aws`.
fn aws_family(wire: &str) -> &'static str {
    match wire {
        w if w.starts_with("aws_s3_") => "aws-s3",
        w if w.starts_with("aws_logs_") => "aws-logs",
        "aws_inventory" | "aws_cost" | "aws_trail" => "aws-review",
        w if w.starts_with("aws_stack_") => "aws-stacks",
        w if w.starts_with("aws_tag_") => "aws-tags",
        w if w.starts_with("aws_hands_") => "aws-hands",
        _ => "aws",
    }
}

/// The summary line of a family: the table's, an MCP server's, or none.
pub fn summary(family: &str) -> Option<String> {
    if let Some(server) = family.strip_prefix("mcp:") {
        return Some(mcp_summary(server));
    }
    if let Some(name) = family.strip_prefix("flow:") {
        return Some(format!(
            "the frozen flow {name}: a fixed sequence of steps over your own tools"
        ));
    }
    FAMILIES
        .iter()
        .find(|(n, _)| *n == family)
        .map(|(_, s)| (*s).to_string())
}

/// Whether a family may be hidden at all: `other` and `tools` never are.
pub fn hideable(family: &str) -> bool {
    family != OTHER && family != TOOLS
}

/// The kinds of place a session speaks in, which the loaded set is kept for.
/// Which one a turn is in is a fact of the daemon and the session, never of
/// who runs it: a headless daemon (`--stdio`) is `Headless` whatever it is
/// asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The CLI, the terminal UI and the web UI.
    Cli,
    /// A direct message.
    Dm,
    /// A channel of a group place.
    Channel,
    /// A task's session.
    Task,
    /// A daemon with one client and no place of its own (`--stdio`).
    Headless,
}

impl PlaceKind {
    pub const ALL: [PlaceKind; 5] = [
        PlaceKind::Cli,
        PlaceKind::Dm,
        PlaceKind::Channel,
        PlaceKind::Task,
        PlaceKind::Headless,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Cli => "cli",
            PlaceKind::Dm => "dm",
            PlaceKind::Channel => "channel",
            PlaceKind::Task => "task",
            PlaceKind::Headless => "headless",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The kind of a turn: its session's kind, where its words go (the
    /// outbox's target, `discord:dm:…`), and whether the daemon is headless.
    pub fn of(task: bool, target: Option<&str>, headless: bool) -> Self {
        match (task, target) {
            (true, _) => PlaceKind::Task,
            (false, Some(t)) if t.contains(":dm:") => PlaceKind::Dm,
            (false, Some(_)) => PlaceKind::Channel,
            (false, None) if headless => PlaceKind::Headless,
            (false, None) => PlaceKind::Cli,
        }
    }

    /// Whether this kind of place is the owner's own conversation, which no
    /// one else reads: the cli (with the terminal and the web UI) and a DM,
    /// as the place rule has them (`places.rs`, `PlaceClass::Private`). A
    /// shared channel is not; a task's session speaks where its parent does
    /// and is its own kind here; a headless run is one client's. It is what
    /// `[tools.defer] always_admitted_private` is read for.
    pub fn private(self) -> bool {
        matches!(self, PlaceKind::Cli | PlaceKind::Dm)
    }

    /// The most tokens of tool definitions a request in this kind of place
    /// may carry when a message's words load more families for a model
    /// without tool search (theseus-jpjcd). It was the owner's first-request
    /// budget of the kind, one set of numbers; since issue 44 restated that
    /// budget for the view's larger request, this reads the tool-loading
    /// budgets held at their earlier values (`first_request::TOOLS_*`), until
    /// the owner makes them one number again.
    pub fn tools_budget_tokens(self) -> u64 {
        use crate::first_request as fr;
        match self {
            PlaceKind::Cli | PlaceKind::Task => fr::TOOLS_CLI_TASK_TOKENS,
            PlaceKind::Dm => fr::TOOLS_DM_TOKENS,
            PlaceKind::Channel => fr::TOOLS_CHANNEL_TOKENS,
            PlaceKind::Headless => fr::TOOLS_HEADLESS_TOKENS,
        }
    }

    /// The families this kind of place loads before the ledger says
    /// anything, beyond `[tools.defer] always_loaded` (committed: the
    /// role's needs, never a harness's or a benchmark's). The `aws` families, the
    /// extensions, `self` and the MCP servers are deferred everywhere until a
    /// place's own use loads them.
    pub fn defaults(self) -> &'static [&'static str] {
        match self {
            // A coding session at a terminal: the files and commands every
            // place loads (its memory family went with `memory.lookup`, D6
            // step 6). The tasks are the largest family
            // (about 6,000 tokens of 15,500), and a coding session's use of
            // them is what the ledger learns. The language servers (`code`,
            // seven tools, about 1,860 tokens) are deferred in every place
            // (theseus-ykc7o, the owner's "Go for it!" of 2026-10-15): no
            // `lsp_*` call in 30 days across every session (install #30's
            // census), and with them the owner's cli read 9,510 tokens of
            // its 8,000; a search loads them, and the ledger's use puts them
            // back where a place calls them.
            PlaceKind::Cli => &[],
            // A person's message: reminders, the web. Posting
            // to and reading other places is deferred (theseus-to0xw): a
            // direct message answers in itself, and the family is 855 tokens
            // of the DM's 15,000 budget; a search loads it, and the ledger's
            // use puts it back where a DM calls it in 1 of 10 turns. Routines
            // and watches are deferred the same way (2026-10-15, the owner's
            // "Go for it!"): `routine_create` and `watch` had no call in 30
            // days across every session (install #30's census).
            //
            // The tasks themselves are deferred there (theseus-rwpbg.3, the owner's rule of
            // 2026-10-14): `task_create`, `task_update`, `task_close`, `task_claim` and
            // `task_split` had no call in 30 days, and with them the DM's request read 13,290
            // tokens; `wake_at` had one, so the reminders stay. A shared channel keeps both.
            //
            // The history tool loads in both (issue 44, the owner's design: offered on every turn). The
            // terminal's first request has no room for it under its budget, so there it is one search away.
            PlaceKind::Dm => &[HISTORY, "reminders", "web"],
            PlaceKind::Channel => &[HISTORY, "tasks", "reminders", "web", "channels"],
            // A task's session works: the files and commands. Its wakes and
            // sub-tasks, and the language servers, load once its place kind
            // has used them.
            PlaceKind::Task => &[],
            // One client and one run: the work itself, with terminals for
            // programs that want a screen.
            PlaceKind::Headless => &["terminals"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_fall_into_their_families() {
        for (wire, want) in [
            ("fs_read", "files"),
            ("fs_stat", "files"),
            ("git_diff", "files"),
            ("git_status", "files"),
            ("git_show", "files"),
            ("text_diff", "files"),
            ("file_read", "files"),
            ("proc_run", "commands"),
            ("proc_list", "commands"),
            ("host_info", "commands"),
            ("time_wait", "commands"),
            ("plan_present", "plan"),
            ("plan_step", "plan"),
            ("job_wait", "commands"),
            ("http_fetch", "web"),
            ("web_search", "web"),
            ("task_create", "tasks"),
            ("task_wait", "helpers"),
            ("task_fan_out", "helpers"),
            ("wake_at", "reminders"),
            ("wake_move", "reminders"),
            ("wake_cancel", "reminders"),
            ("routine_create", "routines"),
            ("watch", "routines"),
            ("project_attach", "projects"),
            ("term_open", "terminals"),
            ("proc_sudo", "sudo"),
            ("defcon_ack", "defcon"),
            ("judge_backfill", "owner-runs"),
            ("import_notes", "owner-runs"),
            ("lsp_definition", "code"),
            ("channel_post", "channels"),
            ("github_thread_reply", "github"),
            ("github_comment_delete", "github"),
            ("aws_call", "aws"),
            ("aws_describe", "aws"),
            ("aws_whoami", "aws"),
            ("aws_s3_list", "aws-s3"),
            ("aws_s3_put", "aws-s3"),
            ("aws_logs_tail", "aws-logs"),
            ("aws_cost", "aws-review"),
            ("aws_trail", "aws-review"),
            ("aws_inventory", "aws-review"),
            ("aws_stack_plan", "aws-stacks"),
            ("aws_stack_delete", "aws-stacks"),
            ("aws_hands_run", "aws-hands"),
            ("extend_propose", "extensions"),
            ("config_propose", "settings"),
            ("config_show", "settings"),
            ("look_theseus", "look"),
            ("look_vault", "look"),
            ("look_work", "look"),
            ("look_classifications", "classifications"),
            ("profile_ask", "profile"),
            ("profile_hold", "profile"),
            ("profile_run", "profile"),
            ("vault_use", "vault"),
            ("config_propose_file", "prompt-files"),
            ("config_read_file", "prompt-files"),
            ("mcp_sign_in_offer", "sign-in"),
            ("google_sign_in_offer", "sign-in"),
            ("alerts_confirm_offer", "sign-in"),
            ("mcp_restart", "mcp-restart"),
            ("ontology_proposals_offer", "sign-in"),
            ("daemon_restart", "settings"),
            ("mcp_attach", "settings"),
            ("mcp_detach", "settings"),
            ("self_propose_change", "self"),
            ("mcp__docs__search", "mcp:docs"),
            ("tools_find", TOOLS),
            ("context_history", HISTORY),
            ("something_new", OTHER),
        ] {
            assert_eq!(of_wire(wire), want, "{wire}");
        }
    }

    #[test]
    fn every_table_family_has_a_summary_and_other_has_none() {
        for (n, _) in FAMILIES {
            assert!(summary(n).is_some());
        }
        assert!(summary(OTHER).is_none());
        assert_eq!(summary("mcp:docs").unwrap(), mcp_summary("docs"));
    }

    /// The private kinds are the place rule's private ones (theseus-6su0y): the owner's
    /// own cli and DM, and nothing shared.
    #[test]
    fn the_private_kinds_are_the_owners_own_conversations() {
        assert!(PlaceKind::Cli.private() && PlaceKind::Dm.private());
        for k in [PlaceKind::Channel, PlaceKind::Task, PlaceKind::Headless] {
            assert!(!k.private(), "{}", k.as_str());
        }
    }

    #[test]
    fn a_places_kind_is_read_from_its_target_and_the_daemon() {
        assert_eq!(PlaceKind::of(false, None, false), PlaceKind::Cli);
        assert_eq!(PlaceKind::of(false, None, true), PlaceKind::Headless);
        assert_eq!(
            PlaceKind::of(false, Some("discord:dm:1"), false),
            PlaceKind::Dm
        );
        assert_eq!(
            PlaceKind::of(false, Some("discord:channel:2"), true),
            PlaceKind::Channel
        );
        assert_eq!(
            PlaceKind::of(true, Some("discord:dm:1"), true),
            PlaceKind::Task
        );
        for k in PlaceKind::ALL {
            assert_eq!(PlaceKind::parse(k.as_str()), Some(k));
        }
    }

    /// The helpers family (`task_wait`, `task_fan_out`) is in no place's defaults, so it is deferred
    /// everywhere until something admits it (theseus-z9mze.4); the other families' defaults are as
    /// they were.
    #[test]
    fn the_helpers_family_is_deferred_by_default_in_every_place() {
        for k in PlaceKind::ALL {
            assert!(!k.defaults().contains(&HELPERS), "{}", k.as_str());
        }
        let was: [(PlaceKind, &[&str]); 5] = [
            (PlaceKind::Cli, &[]),
            (PlaceKind::Dm, &[HISTORY, "reminders", "web"]),
            (
                PlaceKind::Channel,
                &[HISTORY, "tasks", "reminders", "web", "channels"],
            ),
            (PlaceKind::Task, &[]),
            (PlaceKind::Headless, &["terminals"]),
        ];
        for (k, d) in was {
            assert_eq!(k.defaults(), d, "{}", k.as_str());
        }
    }

    /// The committed defaults name families that exist, and no harness or
    /// benchmark (the task's rule: a headless run has the defaults of its
    /// place kind, nothing keyed on what is running it).
    #[test]
    fn the_defaults_name_real_families_and_no_benchmark() {
        for k in PlaceKind::ALL {
            for f in k.defaults() {
                assert!(summary(f).is_some(), "{} defaults name {f}", k.as_str());
            }
        }
        // Every file of the feature, but a test module's own words.
        let files = [
            include_str!("family.rs"),
            include_str!("select.rs"),
            include_str!("board.rs"),
            include_str!("find.rs"),
            include_str!("list.rs"),
            include_str!("../tools_defer.rs"),
            include_str!("../turn/defer_step.rs"),
            include_str!("../config/defer.rs"),
        ];
        // The template's own section.
        let template = include_str!("../../config/theseus.example.toml");
        let section = template
            .split("[tools.defer]")
            .nth(1)
            .and_then(|r| r.split("\n[").next())
            .unwrap();
        let banned = [
            "terminal-bench",
            "terminal_bench",
            "harbor",
            "swe-bench",
            "tbench",
        ];
        let bodies = files
            .iter()
            .map(|src| src.split("#[cfg(test)]").next().unwrap())
            .chain([section]);
        for body in bodies {
            let body = body.to_lowercase();
            for w in banned {
                assert!(!body.contains(w), "a file of the feature names {w}");
            }
        }
    }
}
