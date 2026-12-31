//! Tool policy (spec §3.9). The finite, named list of tools (and, when MCP
//! lands, of MCP servers) is the surface the operator controls, so the gate
//! decides per tool and never infers what a command does. Every tool and every
//! MCP inherits one posture, with per-tool and per-MCP overrides:
//!
//! | posture   | what happens                       |
//! |-----------|------------------------------------|
//! | `open`    | run                                |
//! | `notify`  | run, and post a structured notice  |
//! | `approve` | wait for the operator's approval   |
//!
//! Nothing the gate decides refuses a call (theseus-8az): the strongest answer
//! is to wait for the operator, who may approve or decline.
//!
//! Evaluated after the toollet has validated its input and named its
//! resources (`Plan`), before anything runs. The first match wins:
//!
//! 1. the floor (Theseus's own state and the 1Password CLI's sign-in, as a
//!    path the call is GIVEN: a file tool's path, a command's working
//!    directory, an MCP call's argument; and an AWS guardrail: AWS design
//!    §3.6) waits for approval at every posture, and is marked as the floor.
//!    Since issue 146 the floor's paths are of two kinds (`toolrun::guarded`'s
//!    `Class`): a SECRET asks for every read and every write; Theseus's OWN
//!    TEXT asks for a write (a file tool's write, a command's working
//!    directory, a path or an argument given to a tool that is not a read,
//!    which may send it on or change it) and a READ of it by a tool that is a
//!    read follows the tool's posture, an `open` one raised to `notify` as a
//!    read outside the roots is, and is labelled, so it is never silent.
//!    A SEARCH (`fs.grep`, `fs.glob`, `fs.list`; `SEARCHES`) never asks for
//!    where it looks, a secret included (issue 151; the owner, 2026-12-21
//!    22:47: "I want no exceptions to what is searchable please, including ~
//!    and ~/.theseus"): it is told as a read of the own text is. Only the
//!    exits' masks stand between what it finds and the model's provider, and
//!    they know the vault's board: a secret that is not on it can appear.
//!    A key Theseus was given (the 1Password token file the daemon was
//!    pointed at) is not the floor's: it is told, never asked (issue 116,
//!    `keys`). It reads no command line: a program or a path a command's text
//!    names is the posture's to decide, as the rest of the command is (the
//!    owner, 2026-12-05). A shell can spell anything, and a floor that read
//!    the spellings held the common one and missed the next;
//! 2. an AWS session mint (STS `AssumeRole*` and its kin, theseus-a3s3), a URL
//!    whose host is a private address (DD5; a literal loopback or LAN one is
//!    told and not asked, issue 57), and an AWS call that deletes what
//!    holds state (§3.9) wait for approval. The roots wait for nothing: a
//!    read, a working directory or a write outside them follows the tool's
//!    posture, whichever tool makes it (theseus-ewi, theseus-m9fdg),
//!    and the decision names the path as `<verb> outside your project folder:
//!    <path> (roots: ...)`, a label and no gate. An `open` posture is raised
//!    to `notify` there, never higher, so the access is never silent;
//! 3. otherwise the tool's posture: `[policy.tools]`, then for an MCP tool
//!    `[policy.mcp]` "server/tool" and "server", for an AWS call
//!    `[policy.aws]` "service:Operation", "service", and its class (AWS
//!    design §3.9), then `[policy].enforcement`.
//!    A runtime tightening ("should have asked", theseus-sgh) applies here,
//!    after the config's posture, and the stricter of the two wins. So a
//!    tightening never loosens anything, and a config that already asks is
//!    unchanged.
//!
//! Reasons are written for the model and the operator to read
//! ("proc.run — approve (enforcement = approve)").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use theseus_tools::{paths, Access, Plan, Tool};

use crate::toolrun::Class;

pub mod grants;
pub mod keys;
pub mod modes;

/// What the gate does with a call: `[policy].enforcement` (the posture every
/// tool and MCP inherits) and each `[policy.tools]` / `[policy.mcp]` override.
/// A config naming any other value fails to load, and the error lists these.
/// They are ordered from the least strict to the strictest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Posture {
    /// Run.
    #[default]
    Open,
    /// Run, and post a structured notice.
    Notify,
    /// Wait for the operator's approval.
    Approve,
}

impl Posture {
    pub const ALL: [Posture; 3] = [Posture::Open, Posture::Notify, Posture::Approve];

    pub fn as_str(self) -> &'static str {
        match self {
            Posture::Open => "open",
            Posture::Notify => "notify",
            Posture::Approve => "approve",
        }
    }

    /// A posture by its name.
    pub fn parse(s: &str) -> Option<Posture> {
        Posture::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// A runtime tightening as the gate reads it (theseus-sgh): the posture a
/// "should have asked" press recorded for one tool, and who pressed.
#[derive(Debug, Clone, Copy)]
pub struct Tightened<'a> {
    pub posture: Posture,
    pub by: &'a str,
}

/// A tool's posture now: the config's, or a tightening's when that is
/// stricter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostureNow {
    pub posture: Posture,
    /// What chose it: the config's setting, or `tightened by <who>`.
    pub setting: String,
    /// What the config alone says.
    pub config: Posture,
    pub config_setting: String,
}

impl PostureNow {
    /// A tightening chose the posture.
    pub fn tightened(&self) -> bool {
        self.posture != self.config
    }

    /// Why, as a reason's parenthesis says it: the setting, and under a
    /// tightening what the config says as well.
    pub(crate) fn why(&self) -> String {
        if self.tightened() {
            format!("{}; the config says {}", self.setting, self.config_setting)
        } else {
            self.setting.clone()
        }
    }
}

/// The structured notice a `notify` posture posts: to the session's channel
/// (Discord, web UI, CLI) and to the ledger (`tool.notified`). The protocol's
/// type, since the gate's record carries it (theseus-0g4).
pub use theseus_protocol::Notice;

/// The policy's verdict on a call. The gate's record keeps it as a
/// `GateDecision` (`Decision::record`), which is its form on the wire.
#[derive(Debug, Clone)]
pub struct Decision {
    /// `Approve` waits for the operator; `Open` and `Notify` run.
    pub posture: Posture,
    pub reason: String,
    /// The notice a `notify` posture posts.
    pub notify: Option<Notice>,
    /// The floor asked: a path the call is given is Theseus's own state or the
    /// 1Password token, or it hits an AWS guardrail. No setting makes it run
    /// unasked.
    pub floor: bool,
    /// What the secret broker gives the call, by name: `gh got GH_TOKEN`
    /// (theseus-dcy). Its tool line and its notice say so.
    pub granted: Option<String>,
    /// What the call reaches outside the roots, worded (theseus-m9fdg): the
    /// labels `decide_with` folded into `reason`, carried so a layer that
    /// loosens the decision keeps them without reading the plan again. A read
    /// of Theseus's own text is labelled here too (issue 146).
    pub outside: Vec<String>,
    /// The call reads Theseus's own text, which is told and not asked (issue
    /// 146): its label, which `outside` and the reason carry too. A reader
    /// that shows what it reads with no notice of its own (the language
    /// servers' results) keeps such a path out.
    pub own_text: Option<String>,
}

impl Decision {
    /// The verdict as the gate's record keeps it (theseus-0g4).
    pub fn record(&self) -> theseus_protocol::GateDecision {
        theseus_protocol::GateDecision {
            posture: Some(self.posture.as_str().into()),
            mode: None,
            reason: self.reason.clone(),
            notify: self.notify.clone(),
            floor: self.floor,
            granted: self.granted.clone(),
            // The gate names an L1 call's class (M4 17b).
            class: None,
        }
    }

    pub(crate) fn new(posture: Posture, reason: String) -> Self {
        Self {
            posture,
            reason,
            notify: None,
            floor: false,
            granted: None,
            outside: vec![],
            own_text: None,
        }
    }

    /// This decision with `label` in its reason and its notice, at the
    /// posture it had: a label never changes what the gate decided
    /// (theseus-m9fdg). The label goes inside the reason's parenthesis, where
    /// `narrative::gate_why` reads the rule from.
    pub fn labelled(mut self, label: &str) -> Self {
        let put = |text: &str| match text.strip_suffix(')') {
            Some(head) => format!("{head}; {label})"),
            None => format!("{text} ({label})"),
        };
        self.reason = put(&self.reason);
        if let Some(n) = &mut self.notify {
            n.rule = put(&n.rule);
        }
        self
    }

    /// This decision at no looser a posture than `need` (theseus-dcy): a call
    /// given a secret runs at least at the secret's posture, whatever chose
    /// its own. `why` is the parenthesis of the new reason, and `setting` the
    /// notice's setting. A decision as strict already is kept.
    pub fn at_least(
        self,
        need: Posture,
        why: &str,
        setting: &str,
        tool: &str,
        summary: &str,
    ) -> Self {
        if need <= self.posture {
            return self;
        }
        let reason = format!("{tool} — {} ({why})", need.as_str());
        let granted = self.granted;
        match need {
            Posture::Approve => Decision {
                granted,
                ..Decision::new(need, format!("{summary}: {reason}"))
            },
            Posture::Notify => Decision {
                notify: Some(Notice {
                    kind: "notify".into(),
                    setting: setting.into(),
                    rule: reason.clone(),
                }),
                granted,
                ..Decision::new(need, reason)
            },
            Posture::Open => Decision {
                granted,
                ..Decision::new(need, reason)
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolPolicy {
    /// Canonical workspace roots: what a call reaches outside them follows the
    /// posture and is labelled with its path (theseus-m9fdg).
    pub roots: Vec<PathBuf>,
    /// The posture every tool and MCP inherits (`[policy].enforcement`).
    pub enforcement: Posture,
    /// Per-tool postures by canonical name (`[policy.tools]`).
    pub tools: BTreeMap<String, Posture>,
    /// Per-MCP postures by `server/tool` or `server` (`[policy.mcp]`).
    pub mcp: BTreeMap<String, Posture>,
    /// An AWS call's postures (`[policy.aws]`, AWS design §3.9): by
    /// `service:Operation`, by `service`, then by class (`read`).
    pub aws: BTreeMap<String, Posture>,
    /// Who confirms (the execution's principal).
    pub confirmer: String,
    /// Paths that always wait for approval when a call is given one (a typed
    /// path, never a command's text): Theseus's store, spool, and bindings
    /// file, and the 1Password CLI's credentials and token (canonical). A
    /// path of `keys` among them is told instead (issue 116).
    pub floor_paths: Vec<PathBuf>,
    /// The floor's paths that are Theseus's own text (issue 146,
    /// `toolrun::guarded::Class::OwnText`; canonical): a write asks, a read is
    /// told. Every other path of `floor_paths` is a secret, so a policy made
    /// with none here asks for every read and write of the floor, as before.
    pub own_text: Vec<PathBuf>,
    /// The keys Theseus was given, as files (canonical): the 1Password token
    /// file the daemon was pointed at. A call given one runs at no looser a
    /// posture than notify and is told by the key's name, never asked for
    /// it (issue 116; `keys.rs`).
    pub keys: Vec<PathBuf>,
    /// The files that go into every prompt, which also always wait for
    /// approval: their souls follow the book as it changes (issue 23).
    pub prompt: crate::toolrun::prompt_floor::PromptFloor,
    /// A URL whose host is a private address: `Ask` waits for approval,
    /// `Open` judges it as any other (`[policy] private_addresses`,
    /// theseus-7gir.20).
    pub private_addresses: crate::web::net::PrivateAddresses,
}

/// An MCP tool's canonical name is `mcp:<server>/<tool>`.
pub const MCP_PREFIX: &str = "mcp:";

/// What the floor's paths hold, in the operator's words: Theseus's own state,
/// or the 1Password CLI's sign-in (`keys::floor_words`). A key Theseus was
/// given is not on it (issue 116).
pub(crate) const FLOOR_STATE: &str = "Theseus's own state";

/// A floor path that is a secret, after [`FLOOR_STATE`] (issue 146): a read is the harm.
/// A search of it is told instead (issue 151).
pub(crate) const SECRET_WORDS: &str =
    "a secret: every read and every write of it asks, a search is told";

/// A floor path that is Theseus's own text, after [`FLOOR_STATE`] (issue 146): a write is the harm.
pub(crate) const OWN_TEXT_WORDS: &str = "its own text: a write of it always asks, a read is told";

/// The label of a read of Theseus's own text (issue 146), before the floor's sentence: it runs at
/// the tool's posture, at least a notice, and is told.
pub(crate) const OWN_TEXT_READ: &str = "read Theseus's own text, told and not asked";

/// The label of a search of a floor path that is a secret, or that holds one (issue 151), before the
/// floor's sentence, which names the path: it runs at the tool's posture, at least a notice.
pub(crate) const SECRET_SEARCH: &str =
    "searched a place of Theseus's own that is or holds a secret, told and not asked";

/// The setting such a search names when it raised an `open` line (issue 151).
pub(crate) const SECRET_SEARCH_SETTING: &str = "a search of Theseus's own secrets";

/// The tools that search (issue 151): no path they look in asks for approval. By their names, a closed list: an
/// MCP server's tool is `mcp:<server>/<tool>`, so none can take one of these.
pub(crate) const SEARCHES: [&str; 3] = ["fs.grep", "fs.glob", "fs.list"];

/// The setting a read of Theseus's own text names when it raised an `open` line (issue 146).
pub(crate) const OWN_TEXT_SETTING: &str = "a read of Theseus's own text";

/// The longest string read as a path: Linux's `PATH_MAX`. A longer one names
/// no file.
const PATH_MAX: usize = 4096;

/// One string a call is given as a typed value (an MCP call's argument),
/// judged WHOLE as the path it would be: `~` read as the home, a relative one
/// resolved against `cwd`, links and `..` followed. Nothing in it is read as a
/// shell line, a flag (`--file=x` is the path `--file=x`, not `x`) or a
/// program, so a string that only mentions a floored path, or names the
/// vault's program or Theseus's own, is no path of the floor's (the owner,
/// 2026-12-05: no security decision reads a command line). None for a string
/// that can name no file: empty, longer than `PATH_MAX`, or holding a NUL.
pub(crate) fn typed_path(s: &str, cwd: &Path) -> Option<PathBuf> {
    if s.is_empty() || s.len() > PATH_MAX || s.contains('\0') {
        return None;
    }
    let expanded = crate::config::expand_home(s);
    let full = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    Some(paths::canonical_best_effort(&full))
}

/// What the gate reads of a call's plan (`ToolPolicy::view`).
struct View {
    /// Its resources made canonical: the paths the call is GIVEN (a file
    /// tool's path, a command's working directory), which the roots label and
    /// the floor read.
    resources: Vec<PathBuf>,
    /// Each resource's access, in the same order: the floor asks for a write
    /// of Theseus's own text and tells a read of it (issue 146).
    access: Vec<Access>,
    /// Each string an MCP call is given (`Plan::lines`), judged whole as the
    /// path it would be (`typed_path`): the floor.
    handed: Vec<(String, PathBuf)>,
}

/// What the floor found in a call (issue 146): the first path it asks about, the first read of
/// Theseus's own text it tells, and the first secret a search looks in, told too (issue 151); each
/// in the floor's words.
#[derive(Default)]
struct OnFloor {
    asks: Option<String>,
    told: Option<String>,
    searched: Option<String>,
}

/// How a call uses the paths it is given, for the floor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// One of [`SEARCHES`].
    Search,
    /// Another tool that is a read, by its class or the call's own.
    Read,
    /// A tool that is not a read.
    Other,
}

impl Use {
    fn of(tool: &dyn Tool, plan: &Plan) -> Self {
        let reads = plan.class.unwrap_or(tool.class()) == theseus_tools::ToolClass::Read;
        match reads {
            true if SEARCHES.contains(&tool.name()) => Use::Search,
            true => Use::Read,
            false => Use::Other,
        }
    }
}

/// What a floor path of class `c` holds, in the floor's words (issue 146): the 1Password CLI's own
/// sign-in as before (`keys::floor_words`), else Theseus's own state and which kind of it.
fn floor_words(p: &Path, c: Class) -> String {
    let said = keys::floor_words(p);
    if said != FLOOR_STATE {
        return said.to_string();
    }
    match c {
        Class::Secret => format!("{FLOOR_STATE}, {SECRET_WORDS}"),
        Class::OwnText => format!("{FLOOR_STATE}, {OWN_TEXT_WORDS}"),
    }
}

pub(crate) fn prefix_match(argv: &[String], prefix: &[String]) -> bool {
    !prefix.is_empty() && argv.len() >= prefix.len() && argv.iter().zip(prefix).all(|(a, p)| a == p)
}

/// What of an AWS call waits for the operator at every posture, in the
/// gate's words: an AWS session mint (theseus-a3s3; the owner, 2026-10-07:
/// the operator approves each, and no config makes it looser), or deleting
/// what holds state, a stack, or a change set that replaces or removes it
/// (§3.9's approve list).
fn aws_asks(a: &theseus_tools::AwsPlan) -> Option<String> {
    if let Some(what) = &a.session_mint {
        return Some(what.clone());
    }
    a.destructive.then(|| {
        "destructive: it deletes, replaces, or removes something that holds state".to_string()
    })
}

/// The program name without its directory: `/usr/bin/sudo` matches `sudo`.
pub(crate) fn normalized_argv(argv: &[String]) -> Vec<String> {
    let mut v = argv.to_vec();
    if let Some(first) = v.first_mut() {
        if let Some(base) = Path::new(first.as_str()).file_name() {
            *first = base.to_string_lossy().into_owned();
        }
    }
    v
}

impl ToolPolicy {
    /// A tool's posture and the setting that chose it: `[policy.tools]`, then
    /// for an MCP tool (`mcp:<server>/<tool>`) `[policy.mcp]` "server/tool"
    /// and "server" (an extension's, `ext-<name>`, then notify), for an AWS tool its own class's `[policy.aws]` line
    /// (`aws::tool_class`), then `[policy].enforcement`. An AWS call's own
    /// lines, by its operation, service, and class, are the gate's to read
    /// (`decide_with`).
    pub fn posture(&self, name: &str) -> (Posture, String) {
        if let Some(p) = self.tools.get(name) {
            return (*p, format!("[policy.tools] \"{name}\" = {}", p.as_str()));
        }
        // A command as root is never silent.
        if name == crate::sudo::TOOL && self.enforcement == Posture::Open {
            return (Posture::Notify, "proc.sudo's default (notify)".into());
        }
        if let Some(full) = name.strip_prefix(MCP_PREFIX) {
            let server = full.split_once('/').map_or(full, |(s, _)| s);
            for key in [full, server] {
                if let Some(p) = self.mcp.get(key) {
                    return (*p, format!("[policy.mcp] \"{key}\" = {}", p.as_str()));
                }
            }
            // An extension's tools run at notify unless its line says
            // otherwise (M7 43b), never looser than the enforcement.
            if server.starts_with(crate::extend::SERVER_PREFIX) {
                let p = self.enforcement.max(Posture::Notify);
                return (p, format!("an extension's default ({})", p.as_str()));
            }
        }
        if let Some(class) = crate::aws::tool_class(name) {
            if let Some(p) = self.aws.get(class) {
                return (*p, format!("[policy.aws] {class} = {}", p.as_str()));
            }
        }
        (
            self.enforcement,
            format!("enforcement = {}", self.enforcement.as_str()),
        )
    }

    /// An AWS call's own line (AWS design §3.9): `[policy.aws]` for its
    /// operation, then for its service, then for its class (`read`, `write`,
    /// `run`). None: the tool's posture decides.
    fn aws_line(
        &self,
        a: &theseus_tools::AwsPlan,
        class: Option<theseus_tools::ToolClass>,
    ) -> Option<(Posture, String)> {
        let op = format!("{}:{}", a.service, a.operation);
        let class = class.map(|c| c.as_str());
        for k in [Some(op.as_str()), Some(a.service.as_str()), class]
            .into_iter()
            .flatten()
        {
            if let Some(p) = self.aws.get(k) {
                let key = if Some(k) == class {
                    k.to_string()
                } else {
                    format!("\"{k}\"")
                };
                return Some((*p, format!("[policy.aws] {key} = {}", p.as_str())));
            }
        }
        None
    }

    /// A tool's posture now: the config's posture, then a tightening, and
    /// the stricter one wins (theseus-sgh).
    pub fn posture_now(&self, name: &str, tightened: Option<Tightened<'_>>) -> PostureNow {
        Self::now_from(self.posture(name), tightened)
    }

    /// The config's posture and its setting, then a tightening.
    pub(crate) fn now_from(
        (config, config_setting): (Posture, String),
        tightened: Option<Tightened<'_>>,
    ) -> PostureNow {
        match tightened {
            Some(t) if t.posture > config => PostureNow {
                posture: t.posture,
                setting: format!("tightened by {}", t.by),
                config,
                config_setting,
            },
            _ => PostureNow {
                posture: config,
                setting: config_setting.clone(),
                config,
                config_setting,
            },
        }
    }

    /// The gate's answer for one call from the config alone.
    pub fn decide(&self, tool: &dyn Tool, plan: &Plan) -> Decision {
        self.decide_with(tool, plan, None)
    }

    /// The gate's answer for one call, with the tool's tightening if it has
    /// one; the order is in the module doc.
    pub fn decide_with(
        &self,
        tool: &dyn Tool,
        plan: &Plan,
        tightened: Option<Tightened<'_>>,
    ) -> Decision {
        let name = tool.name();
        let v = self.view(plan);
        if let Some(d) = self.preempted(tool, plan, &v) {
            return d;
        }
        // Nothing outside the roots waits for that alone: the posture below
        // decides, and the decision names the path (theseus-m9fdg).
        let outside = self.outside_roots(plan, &v.resources);
        // An AWS call with no `[policy.tools]` line takes its operation's,
        // its service's, or its class's `[policy.aws]` line first.
        let line = plan
            .aws
            .as_ref()
            .filter(|_| !self.tools.contains_key(name))
            .and_then(|a| self.aws_line(a, plan.class));
        let now = match line {
            Some(line) => Self::now_from(line, tightened),
            None => self.posture_now(name, tightened),
        };
        // An access outside the roots is at least a notice, so an `open`
        // line (the read tools') cannot make it silent; it is never raised
        // past `notify`, because the roots label and never block
        // (theseus-m9fdg).
        let now = if now.posture == Posture::Open && !outside.is_empty() {
            PostureNow {
                posture: Posture::Notify,
                setting: "outside [tools].roots".into(),
                ..now
            }
        } else {
            now
        };
        // A literal loopback or LAN address runs at the posture and is told,
        // so an `open` line cannot make it silent either (issue 57). A line
        // that asks asks, in its own words.
        let told = self
            .told_address(plan)
            .filter(|_| now.posture != Posture::Approve)
            .map(|why| format!("{why}, which is told and not asked"));
        let now = match (&told, now.posture) {
            (Some(_), Posture::Open) => PostureNow {
                posture: Posture::Notify,
                setting: "[policy] private_addresses".into(),
                ..now
            },
            _ => now,
        };
        // A key Theseus was given is told, never asked (issue 116): an `open`
        // line is raised to notify, so its use is never silent, and nothing
        // about the key asks.
        let key = self.key_used(&v);
        let now = match (&key, now.posture) {
            (Some(_), Posture::Open) => PostureNow {
                posture: Posture::Notify,
                setting: keys::SETTING.into(),
                ..now
            },
            _ => now,
        };
        // A read of Theseus's own text follows the posture and is told (issue 146; the owner,
        // 2026-12-21 20:11 MST): an `open` line is raised to notify, as a read outside the roots
        // is, so it is never silent, and the label names the path. Nothing about it asks. A search
        // that looks in a secret is told the same way, in its own words (issue 151).
        let found = self.on_floor(&v, Use::of(tool, plan));
        let (label, setting) = match found.searched {
            Some(_) => (SECRET_SEARCH, SECRET_SEARCH_SETTING),
            None => (OWN_TEXT_READ, OWN_TEXT_SETTING),
        };
        let own_text = found
            .searched
            .or(found.told)
            .map(|said| format!("{label}: {said}"));
        let now = match (&own_text, now.posture) {
            (Some(_), Posture::Open) => PostureNow {
                posture: Posture::Notify,
                setting: setting.into(),
                ..now
            },
            _ => now,
        };
        let labels: Vec<String> = own_text.iter().cloned().chain(outside.clone()).collect();
        let why = std::iter::once(now.why())
            .chain(key)
            .chain(told)
            .chain(own_text.clone())
            .chain(outside)
            .collect::<Vec<_>>()
            .join("; ");
        let reason = format!("{name} — {} ({why})", now.posture.as_str());
        let d = match now.posture {
            Posture::Approve => Decision::new(now.posture, format!("{}: {reason}", plan.summary)),
            Posture::Notify => Decision {
                notify: Some(Notice {
                    kind: "notify".into(),
                    setting: now.setting,
                    rule: reason.clone(),
                }),
                ..Decision::new(now.posture, reason)
            },
            Posture::Open => Decision::new(now.posture, reason),
        };
        Decision {
            outside: labels,
            own_text,
            ..d
        }
    }

    /// What the gate reads of a call's plan: its resources made canonical (the
    /// paths it is given), and each string an MCP call is given, judged whole
    /// as a typed argument.
    ///
    /// It reads no command line. A shell can spell a program or a path any
    /// number of ways, and a gate that read the spellings held the common one
    /// and missed the next: the program floor, the shell-line reader, issue
    /// 72's lookup exemption and the argv prefix lists are gone (the owner,
    /// 2026-12-05). What a command's text names is the posture's to decide, as
    /// the rest of the command is.
    fn view(&self, plan: &Plan) -> View {
        let resources: Vec<PathBuf> = plan
            .resources
            .iter()
            .map(|r| paths::canonical_best_effort(&r.path))
            .collect();
        // A command's resources are only its working directory.
        let cwds: Vec<PathBuf> = plan
            .resources
            .iter()
            .zip(&resources)
            .filter(|(r, _)| r.access == Access::Exec)
            .map(|(_, p)| p.clone())
            .collect();
        let cwd = cwds
            .first()
            .cloned()
            .or_else(|| self.roots.first().cloned())
            .unwrap_or_default();
        // An MCP call's arguments are typed: each string is judged whole as
        // the path it would be, resolved against every directory the call
        // runs in. Nothing in it is read as a shell line, a flag or a program.
        let dirs: Vec<&Path> = match cwds.is_empty() {
            true => vec![cwd.as_path()],
            false => cwds.iter().map(PathBuf::as_path).collect(),
        };
        let handed = plan
            .lines
            .iter()
            .flat_map(|l| {
                dirs.iter()
                    .filter_map(move |d| typed_path(l, d).map(|p| (l.clone(), p)))
            })
            .collect();
        let access = plan.resources.iter().map(|r| r.access).collect();
        View {
            resources,
            access,
            handed,
        }
    }

    /// The answers that come before the posture: the floor,
    /// a layer-1 change, a private address, and an AWS call's own asks. Each
    /// waits for approval whatever the tool's posture says.
    fn preempted(&self, tool: &dyn Tool, plan: &Plan, v: &View) -> Option<Decision> {
        let name = tool.name();
        // The floor: Theseus's own state and the vault's token as a path the
        // call is given, and an AWS guardrail (AWS design §3.6), which asks at
        // every posture.
        // Of the floor's paths, a secret's every access and a write of Theseus's own text ask
        // here; a read of Theseus's own text is told, after the posture (issue 146), and so is a
        // search of either (issue 151).
        let guardrail = plan.aws.as_ref().and_then(|a| a.guardrail.clone());
        if let Some(what) = self.on_floor(v, Use::of(tool, plan)).asks.or(guardrail) {
            return Some(Decision {
                floor: true,
                ..Decision::new(
                    Posture::Approve,
                    format!("{}: {name} — approve (floor: {what})", plan.summary),
                )
            });
        }
        // The operator's authority (39a's layer 1): a task's objective,
        // acceptance, or abandonment waits for the operator's yes at every
        // posture, as the floor does.
        if let Some(what) = &plan.authority {
            return Some(Decision::new(
                Posture::Approve,
                format!("{}: {name} — approve (layer 1: {what})", plan.summary),
            ));
        }
        if let Some(why) = self.private_address(plan) {
            return Some(Decision::new(
                Posture::Approve,
                format!("{}: {name} — approve ({why})", plan.summary),
            ));
        }
        // The approve list's AWS half (§3.9), and an AWS session mint
        // (theseus-a3s3): whatever `[policy.aws]` or `[policy.tools]` says.
        if let Some(why) = plan.aws.as_ref().and_then(aws_asks) {
            return Some(Decision::new(
                Posture::Approve,
                format!("{}: {name} — approve ({why})", plan.summary),
            ));
        }
        None
    }

    /// Whether a call of a self session that waits for approval may go ahead
    /// with a notice instead (theseus-cudar; the owner, 2026-10-19 20:08 and
    /// 2026-10-20 07:26: self-improvement fails open, no answer means go
    /// ahead). Only the soft holds open: a tool's own `approve` posture (the
    /// roots hold nothing, theseus-m9fdg). Everything the owner keeps stays a
    /// wait: the floor (store, spool, bindings, the 1Password token, sealed
    /// sets, each as a path the call is given), a task's layer 1, an AWS call,
    /// and a private address. Since 1.0.4 the approve lists are gone, so
    /// nothing they used to hold — `~/.ssh`, a program on `approve_argv` —
    /// reaches here to be weighed; and since the floor reads no command line,
    /// a command's text decides nothing here either.
    pub(crate) fn fails_open(&self, plan: &Plan) -> bool {
        if plan.authority.is_some() || plan.aws.is_some() {
            return false;
        }
        // Every private address, a told one too: what runs unasked is the
        // posture's to say, never a self session's fail-open.
        if self.any_private_address(plan).is_some() {
            return false;
        }
        self.floor(&self.view(plan)).is_none()
    }

    /// Whether only the tool's posture would decide this call: nothing the
    /// floor, a layer-1 change, a private address or an AWS rule asks for
    /// comes first. An edits mode (`modes`) loosens that alone.
    pub(crate) fn posture_only(&self, tool: &dyn Tool, plan: &Plan) -> bool {
        self.preempted(tool, plan, &self.view(plan)).is_none()
    }

    fn within_roots(&self, p: &Path) -> bool {
        self.roots.iter().any(|root| paths::within(p, root))
    }

    /// The roots as a label shows them.
    fn roots_shown(&self) -> String {
        if self.roots.is_empty() {
            "none configured, set [tools].projects_dir".into()
        } else {
            let roots: Vec<String> = self.roots.iter().map(|r| r.display().to_string()).collect();
            roots.join(", ")
        }
    }

    /// The label for one path the call reaches outside the roots, in the
    /// owner's words: `read outside your project folder: /etc/hosts (roots:
    /// /w)` (theseus-m9fdg; the owner, 2026-10-30 12:04: "I think this also
    /// should be a 'i did this outside of my project folder' notify, not a
    /// block", and "That whole system of project folders should work that
    /// way generally"). The roots are a label, not a gate: the label rides on
    /// the decision the posture made, in its reason, its notice and so the
    /// ledger, and never changes the posture.
    pub(crate) fn outside_label(&self, access: Access, p: &Path) -> String {
        let verb = match access {
            Access::Read => "read",
            Access::Write => "wrote",
            Access::Exec => "ran",
        };
        format!(
            "{verb} outside your project folder: {} (roots: {})",
            p.display(),
            self.roots_shown()
        )
    }

    /// The labels of what a call reaches outside the roots: its resources
    /// (a path read or written, a working directory), each once. A command's
    /// text is not read for paths: the label is for what the call is given.
    fn outside_roots(&self, plan: &Plan, resources: &[PathBuf]) -> Vec<String> {
        let mut seen: Vec<&Path> = vec![];
        let mut labels = vec![];
        let reached = resources
            .iter()
            .zip(plan.resources.iter().map(|r| r.access));
        for (p, access) in reached {
            if !self.within_roots(p) && !seen.contains(&p.as_path()) {
                seen.push(p);
                labels.push(self.outside_label(access, p));
            }
        }
        labels
    }

    /// What of the call is on the floor, any class and any access: a path it is given (a file
    /// tool's path, a command's working directory), or a string an MCP call is given that is such
    /// a path whole, in a floor path or in a copy kept beside one (`store-cold-*`,
    /// `bindings.toml.bak-*`). Never a command's text. What the self refusal and a self session's
    /// fail-open read (issue 116: unchanged by issue 146).
    fn floor(&self, v: &View) -> Option<String> {
        let f = self.on_floor(v, Use::Read);
        f.asks.or(f.told)
    }

    /// The floor's two kinds as lists (issue 146): its secrets, its own text, and the keys Theseus
    /// was given, which are neither (a key is told, issue 116). The floor's own entries without the
    /// keys: nothing else the floor holds is moved off it by a key's name or place, so a path on the
    /// floor by any other entry (the state dir's files, a copy beside one, a prompt file, the CLI's
    /// sign-in) is held whatever a key is called or where it sits. A floor path not on the own-text
    /// list is a secret.
    pub(crate) fn classes(&self) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
        let keys = self.usable_keys();
        let (text, secrets): (Vec<PathBuf>, Vec<PathBuf>) = self
            .floor_paths
            .iter()
            .filter(|f| !keys.contains(f))
            .cloned()
            .partition(|f| self.own_text.contains(f));
        (secrets, text, keys)
    }

    /// Which kind of the floor's `p` is, or none (issue 146). A secret first: in a secret, or in a
    /// copy kept beside one, or inside a copy of a floor path where the original holds a secret
    /// there. Then Theseus's own text: in it, in a copy beside it, or a prompt file; but own text
    /// that holds a secret or a key inside it (the store, which holds the MCP servers' sign-ins; a
    /// key kept in a persona's home) is read as the secret, since a walk of it reads that too.
    fn class_of(
        &self,
        p: &Path,
        secrets: &[PathBuf],
        text: &[PathBuf],
        keys: &[PathBuf],
    ) -> Option<Class> {
        let on = |q: &Path, list: &[PathBuf]| {
            list.iter().any(|f| paths::within(q, f)) || crate::toolrun::in_a_copy(q, list)
        };
        // A path inside a copy of a floor path is also read as it lies in the original, so a secret inside the
        // original (an MCP server's sign-in inside the store) is a secret inside its copy too.
        let at: Vec<PathBuf> = std::iter::once(p.to_path_buf())
            .chain(crate::toolrun::in_originals(p, &self.floor_paths))
            .collect();
        if at.iter().any(|q| on(q, secrets)) {
            return Some(Class::Secret);
        }
        // The prompt files are Theseus's own text only where the policy has an own-text list: one made with none
        // asks for every read and write of the floor, prompt files included, as before (review r1, finding 6).
        // The prompt floor is asked only of a path the own-text list does not hold (review r2, N3).
        let in_text = on(p, text);
        let prompt = !in_text && self.prompt.holds(p);
        if prompt && self.own_text.is_empty() {
            return Some(Class::Secret);
        }
        if !(in_text || prompt) {
            return None;
        }
        let holds = (secrets.iter().chain(keys)).any(|s| at.iter().any(|q| paths::within(s, q)));
        Some(if holds { Class::Secret } else { Class::OwnText })
    }

    /// What of the call the floor asks about, and what it tells (issue 146): every access to a
    /// secret, and a write of Theseus's own text (a file tool's write; a command's working
    /// directory, where its relative writes land and whose command line the gate does not read;
    /// a path or an argument given to a tool that is not a read, which may change it or send it
    /// on, as an upload's part or a mail's attachment does), ask; a read of Theseus's own text by a
    /// tool that is a read (`by`: its class, or the call's own) is told, and so is a search of a
    /// secret (issue 151). Each the first such path, in the floor's words, which say which kind
    /// held it.
    fn on_floor(&self, v: &View, by: Use) -> OnFloor {
        let reads = by != Use::Other;
        let (secrets, text, keys) = self.classes();
        let class = |p: &Path| self.class_of(p, &secrets, &text, &keys);
        let mut out = OnFloor::default();
        for (p, access) in v.resources.iter().zip(&v.access) {
            let Some(c) = class(p) else {
                continue;
            };
            let said = format!("{} is {}", p.display(), floor_words(p, c));
            match (c, access) {
                (Class::OwnText, Access::Read) if reads => {
                    out.told.get_or_insert(said);
                }
                (Class::Secret, Access::Read) if by == Use::Search => {
                    out.searched.get_or_insert(said);
                }
                (Class::OwnText, Access::Read) => {
                    out.asks.get_or_insert(format!(
                        "{said}; the tool is not a read, so it may send it on or change it"
                    ));
                }
                (Class::OwnText, Access::Exec) => {
                    out.asks
                        .get_or_insert(format!("{said}; a command run in it may write it"));
                }
                _ => {
                    out.asks.get_or_insert(said);
                }
            }
        }
        for (a, p) in &v.handed {
            let Some(c) = class(p) else {
                continue;
            };
            let said = format!("argument `{a}` is {}", floor_words(p, c));
            match c {
                Class::OwnText if reads => {
                    out.told.get_or_insert(said);
                }
                Class::OwnText => {
                    out.asks.get_or_insert(format!(
                        "{said}; the tool is not a read, so it may send it on or change it"
                    ));
                }
                Class::Secret => {
                    out.asks.get_or_insert(said);
                }
            }
        }
        out
    }

    /// What of the call is on Theseus's own state as the floor holds it, in
    /// the floor's words, or none: what a self session is refused instead of
    /// carded (issue 116, `rsi::own_state`). A key Theseus was given is not.
    pub(crate) fn state_of(&self, plan: &Plan) -> Option<String> {
        self.floor(&self.view(plan))
    }

    /// The key a call is given, in the words its notice says, or none: a path
    /// of `keys` (or a copy kept beside one) the call is given, or an MCP
    /// call's argument that is one whole (issue 116).
    pub(crate) fn key_of(&self, plan: &Plan) -> Option<String> {
        self.key_used(&self.view(plan))
    }

    fn key_used(&self, v: &View) -> Option<String> {
        let found = v.resources.iter().any(|p| self.is_key(p))
            || v.handed.iter().any(|(_, p)| self.is_key(p));
        found.then(|| keys::LABEL.to_string())
    }

    /// Whether `p` is a key Theseus was given, or a copy kept beside one: the key file itself, never
    /// what is under it.
    fn is_key(&self, p: &Path) -> bool {
        if self.keys.is_empty() {
            return false;
        }
        let keys = self.usable_keys();
        keys.iter().any(|k| p == k) || crate::toolrun::in_a_copy(p, &keys)
    }

    /// The keys that are keys (review r1 of issue 116): a file, not a directory, that nothing else
    /// on the floor holds (it is in no other floor path, no copy of one, and no prompt file). A key
    /// named as the store, inside it, or as a copy of a floor file stays the floor's, so no key's
    /// name or place moves anything else off the floor.
    fn usable_keys(&self) -> Vec<PathBuf> {
        self.keys
            .iter()
            .filter(|k| !k.is_dir())
            // The floor names the key once, for the key; a second entry for the same path is
            // another reason it is on the floor (a token file named as the bindings file), and
            // that one is kept.
            .filter(|k| self.floor_paths.iter().filter(|f| f == k).count() <= 1)
            .filter(|k| {
                let others: Vec<PathBuf> = self
                    .floor_paths
                    .iter()
                    .filter(|f| f != k)
                    .cloned()
                    .collect();
                !(others.iter().any(|f| paths::within(k, f))
                    || crate::toolrun::in_a_copy(k, &others)
                    || self.prompt.holds(k))
            })
            .cloned()
            .collect()
    }

    /// A URL whose host is a private address (DD5), unless
    /// `private_addresses` is open: the one thing left between the floor and
    /// the posture that waits for approval on its own.
    ///
    /// Nothing a path is or is under waits any more. Until 1.0.4 this read an
    /// approve list of paths and of programs too; the owner retired both on
    /// 2026-11-03 ("why have a configurable list of special directories? We
    /// state that the environment theseus is presented is safe by
    /// definition"), and no program list stands in for them: a command runs at
    /// its tool's posture. Nothing outside the roots is listed either: a read, a
    /// working directory or a write there follows the tool's posture,
    /// whichever tool makes it, and `outside_roots` names the path
    /// (theseus-ewi for writes, the owner, 2026-09-30: one rule for writes
    /// outside the roots; theseus-m9fdg for the rest), and a notify at least:
    /// an `open` line cannot make it silent. The floor still refuses, for
    /// every tool.
    ///
    /// A literal loopback or LAN address is not this (issue 57; the owner,
    /// 2026-11-25: the approve is for what is truly dangerous and cannot be
    /// undone): it runs at the tool's posture, at least a notice
    /// ([`Self::told_address`]), and the owner is told. A shared place keeps
    /// its card for it (`toolrun::told::in_shared`).
    fn private_address(&self, plan: &Plan) -> Option<String> {
        if self.told_address(plan).is_some() {
            return None;
        }
        self.any_private_address(plan)
            .map(|why| format!("{why}, and a private address waits for approval"))
    }

    /// Why the call's URL names a private address, told or not, while
    /// `private_addresses` asks.
    fn any_private_address(&self, plan: &Plan) -> Option<String> {
        let ask = self.private_addresses == crate::web::net::PrivateAddresses::Ask;
        plan.url
            .as_deref()
            .filter(|_| ask)
            .and_then(crate::web::net::private_url)
    }

    /// Why the call's URL is a private address that runs and is told rather
    /// than asked (`web::net::told_host`), while `private_addresses` asks.
    pub(crate) fn told_address(&self, plan: &Plan) -> Option<String> {
        let ask = self.private_addresses == crate::web::net::PrivateAddresses::Ask;
        plan.url
            .as_deref()
            .filter(|_| ask)
            .and_then(crate::web::net::told_url)
    }

    /// Does any resource of this plan write?
    pub fn writes(plan: &Plan) -> bool {
        plan.resources.iter().any(|r| r.access == Access::Write)
    }
}

// This module's own tests live in `policy/tests.rs` (theseus-st2wz): 1,196 of
// this file's lines were its tests, and its `scripts/long-files.txt` note named
// moving them out as the right fix. The module path is unchanged.
#[cfg(test)]
mod tests;
