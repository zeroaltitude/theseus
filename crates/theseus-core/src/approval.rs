//! Approval (spec §3.9 "Approval"; theseus-zmgb): an answer to a waiting
//! call, a tool call or a budget question, counts only from a private place,
//! by the owner, under the place rule (`places::owner_in_private`). The
//! private places are the CLI, the web UI (checked to the daemon's own uid at
//! accept), a DM with the owner, and a guild channel the bindings file binds
//! `private = true`, whose viewers the binding reads at its start. The owner
//! is `[places] owner`, else the person of a DM the bindings file binds. A
//! shared place's cards go to the owner's DM. The undo of a tightening, a
//! trust, and a publish take the same rule. The `[approval]` matrix of
//! trusted users and channels it replaces is retired: a config that still
//! has the section loads, with a warning.
//!
//! The answer is judged in one place, `Core::judge_act`, which every surface
//! reaches through its method. The judgment trusts the connection, never
//! what a client says. The listener that accepts a connection names its
//! surface: the Unix socket and `--stdio` are the CLI, the loopback bridge is
//! the web UI, and the in-process binding is Discord. Only the Discord
//! binding may name a Discord channel and user.

use theseus_protocol::DiscordOrigin;

/// Where a protocol connection comes from, as the listener that accepted it
/// knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The Unix socket (mode 0600) or `--stdio`: `theseus` on this machine.
    Cli,
    /// The loopback web UI's WebSocket.
    Web,
    /// The Discord binding, in process.
    Discord,
    /// Theseus's own MCP server (step 41b), in process: an MCP client on
    /// this machine. Never an approval surface: an answer, a trust, a press,
    /// an undo, or a publish from it is refused (`unknown`).
    Mcp,
    /// A connection no listener named (a test's). Never a private place.
    Unnamed,
}

/// What a person reads for a surface's stored name: the CLI is `terminal`, the web UI `cockpit`; every other name
/// (`discord`, `mcp`, `voice`) reads as stored. The one place a stored surface becomes a displayed one.
pub fn display_name(stored: &str) -> &str {
    match stored {
        "cli" => "terminal",
        "web" => "cockpit",
        other => other,
    }
}

impl Surface {
    /// The stored name (`cli`, `web`, …): ledger rows and labels keep it. Show a person `display_name` of it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Web => "web",
            Self::Discord => "discord",
            Self::Mcp => "mcp",
            Self::Unnamed => "unnamed",
        }
    }

    /// Whether a read from this surface is a private place's (theseus-7n3e):
    /// the CLI on this machine and the loopback web UI. The owner's own
    /// history (an imported session) and a request's parts give their text
    /// only to these; Discord's in-process binding, the MCP server, and a
    /// connection no listener named read sizes and labels alone.
    pub(crate) fn reads_private(self) -> bool {
        matches!(self, Self::Cli | Self::Web)
    }

    /// The surface in a sentence.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Cli => "the CLI",
            Self::Web => "the web UI",
            Self::Discord => "the Discord binding",
            Self::Mcp => "the MCP server",
            Self::Unnamed => "a connection no listener named",
        }
    }
}

/// A protocol connection: the label that names it in logs and the ledger
/// (`sock#3`, `web#1`, `discord`), and its surface.
#[derive(Debug, Clone)]
pub struct Client {
    pub label: String,
    pub surface: Surface,
    /// Where the process at the other end is found, when the listener can
    /// say: who is behind its answers (`peer_proc`, theseus-5rvss). The
    /// socket gives its peer's pid (`SO_PEERCRED`; `--stdio`'s parent), the
    /// web UI the connection's two addresses (theseus-iie8e), and a surface
    /// with no process to read is the owner's own.
    pub peer: crate::peer_proc::Source,
    /// A test's word for who is behind the connection, in place of a process.
    #[cfg(test)]
    pub behind: Option<crate::peer_proc::Behind>,
}

impl Client {
    pub fn new(label: impl Into<String>, surface: Surface) -> Self {
        Self {
            label: label.into(),
            surface,
            peer: crate::peer_proc::Source::Owner,
            #[cfg(test)]
            behind: None,
        }
    }

    /// A connection whose socket peer is process `pid`.
    pub fn with_pid(self, pid: Option<u32>) -> Self {
        let peer = pid.map_or(
            crate::peer_proc::Source::Owner,
            crate::peer_proc::Source::Pid,
        );
        Self { peer, ..self }
    }

    /// A loopback web connection, by its two addresses as its listener
    /// accepted them (theseus-iie8e): the process holding the client's end
    /// is found at the first act that asks who answered. A connection whose
    /// own server address could not be read has no such end to look for, and
    /// its answers are an agent's.
    pub fn with_web_ends(
        self,
        server: Option<std::net::SocketAddr>,
        client: std::net::SocketAddr,
    ) -> Self {
        Self {
            peer: crate::peer_proc::Source::Web { server, client },
            ..self
        }
    }

    /// A connection whose peer a test says is `behind`.
    #[cfg(test)]
    pub fn behind(self, behind: crate::peer_proc::Behind) -> Self {
        Self {
            behind: Some(behind),
            ..self
        }
    }
}

/// A bare label is a connection no listener named.
impl From<String> for Client {
    fn from(label: String) -> Self {
        Self::new(label, Surface::Unnamed)
    }
}

impl From<&str> for Client {
    fn from(label: &str) -> Self {
        Self::new(label, Surface::Unnamed)
    }
}

/// Who answered a waiting call, and through what.
#[derive(Debug, Clone)]
pub struct Answerer {
    /// Shown and ledgered as `by`: the answer's `author`, else the
    /// connection's label.
    pub label: String,
    pub surface: Surface,
    /// What the Discord binding read off the button press.
    pub discord: Option<DiscordOrigin>,
    /// The agent behind a CLI answer from an agent's process (`peer_proc`,
    /// theseus-5rvss): its name, which is also in `label` as `agent:<name>`.
    /// None is the owner's own, or a surface with no process to read.
    pub agent: Option<String>,
}

/// A bare label, a test's, answers as the CLI on this machine does. Tests
/// only: every answer in the daemon comes through a listener, which names
/// its surface.
#[cfg(test)]
impl From<&str> for Answerer {
    fn from(label: &str) -> Self {
        Self {
            label: label.to_string(),
            surface: Surface::Cli,
            discord: None,
            agent: None,
        }
    }
}

impl Answerer {
    /// The place the answer came from, as a refusal names it: `cli`, `web`,
    /// `discord:dm`, or `discord:<channel id>`.
    pub fn via(&self) -> String {
        match (self.surface, &self.discord) {
            (Surface::Discord, Some(d)) if d.guild_id.is_none() => "discord:dm".into(),
            (Surface::Discord, Some(d)) => format!("discord:{}", d.channel_id),
            (s, _) => s.as_str().into(),
        }
    }

    /// Who answered: a Discord user by id, anyone else by label.
    pub fn who(&self) -> String {
        match (&self.discord, self.surface) {
            (Some(d), Surface::Discord) => format!("discord:{} ({})", d.user_id, self.label),
            _ => self.label.clone(),
        }
    }

    /// Why this answerer's surface can make no approval-like act at all,
    /// before the place rule is asked: a connection no listener named, the
    /// binding naming nobody, or a Discord claim from another surface.
    pub(crate) fn unknown(&self) -> Option<String> {
        match (self.surface, &self.discord) {
            (s, Some(_)) if s != Surface::Discord => Some(format!(
                "only the Discord binding can name a Discord channel and user, and this answer \
                 came through {}",
                s.name()
            )),
            (Surface::Mcp, _) => Some(format!(
                "it came through {}, which is never an approval surface: the operator answers \
                 from the CLI, the web UI, or a private place on Discord",
                Surface::Mcp.name()
            )),
            (Surface::Unnamed, _) => Some(format!(
                "it came through {}, which is never a private place",
                Surface::Unnamed.name()
            )),
            (Surface::Discord, None) => {
                Some("the Discord binding named no channel and user for it".into())
            }
            _ => None,
        }
    }
}

/// The AWS tools that only read what AWS already holds and cost nothing per
/// request (their plans are not `cost_bearing`): an agent may answer them.
const AWS_READS: [&str; 6] = [
    "aws.describe",
    "aws.whoami",
    "aws.s3.list",
    "aws.s3.get",
    "aws.logs.tail",
    "aws.trail",
];

/// Whether answering a question about `tool` spends money or changes AWS
/// (theseus-5rvss): the budget question and the spend reset it answers, and
/// every AWS tool but the free reads: the stack tools, `aws.call` (which
/// asks only when it writes, runs, or is guarded), an S3 put, the hands, and
/// the cost-bearing reads (`aws.cost`, `aws.inventory`, `aws.logs.query`).
/// Only the owner answers these, never an agent on the CLI.
pub(crate) fn owners_alone(tool: &str) -> bool {
    tool == theseus_kernel::BUDGET_TOOL || (tool.starts_with("aws.") && !AWS_READS.contains(&tool))
}

/// `owners_alone`, for a call whose input says more than its name does: a running task's budget
/// (`task.update { patch: { budget_usd } }`, issue 90) is money, so an agent's yes to its card is
/// refused as the budget question's is.
pub(crate) fn owners_alone_call(tool: &str, input: &serde_json::Value) -> bool {
    owners_alone(tool)
        || (tool == crate::task_graph::tools::UPDATE
            && crate::task_graph::budget::is_budget(input))
}

/// Where a Discord card says an approval can also be answered: the owner's
/// own surfaces, both private places (`web_on`: `[web] enabled`).
pub fn elsewhere(web_on: bool) -> &'static str {
    if web_on {
        "in the web UI or with `theseus answer`"
    } else {
        "with `theseus answer`"
    }
}

/// A Discord id as a `[places] owner` entry names it, `discord:<user id>`,
/// or the error that names the form.
pub fn parse_user(s: &str) -> Result<u64, String> {
    s.strip_prefix("discord:")
        .and_then(snowflake)
        .ok_or_else(|| format!("{s:?} is not a surface-qualified id: write \"discord:<user id>\""))
}

/// A Discord id: 15 to 21 decimal digits.
fn snowflake(s: &str) -> Option<u64> {
    let digits = (15..=21).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| s.parse().ok()).flatten()
}

/// Why an act does not count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub who: String,
    pub via: String,
    pub why: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the answer from {} does not count: {}. It keeps waiting for an answer that does",
            self.who, self.why
        )
    }
}

impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;

    fn discord(user: &str, guild: Option<&str>) -> Option<DiscordOrigin> {
        Some(DiscordOrigin {
            user_id: user.into(),
            channel_id: "444444444444444444".into(),
            guild_id: guild.map(str::to_string),
        })
    }

    /// A stored `cli` or `web` shows as `terminal` or `cockpit` wherever a person reads a surface; the stored
    /// names stay what the ledger holds.
    #[test]
    fn a_stored_surface_shows_its_display_name() {
        use crate::standing::surface_name;
        use Surface::*;
        assert_eq!(Cli.as_str(), "cli");
        assert_eq!(Web.as_str(), "web");
        assert_eq!(surface_name(Cli, false), Some("terminal"));
        assert_eq!(surface_name(Web, false), Some("cockpit"));
        assert_eq!(surface_name(Discord, false), Some("discord"));
        assert_eq!(surface_name(Discord, true), Some("voice"));
        assert_eq!(surface_name(Mcp, false), Some("mcp"));
        assert_eq!(surface_name(Unnamed, false), None);
        assert_eq!(display_name("cli"), "terminal");
        assert_eq!(display_name("web"), "cockpit");
        assert_eq!(display_name("discord:dm"), "discord:dm");
    }

    fn answerer(surface: Surface, discord: Option<DiscordOrigin>) -> Answerer {
        Answerer {
            label: "x".into(),
            surface,
            discord,
            agent: None,
        }
    }

    /// The places an answer names: `cli`, `web`, `discord:dm`, or the guild
    /// channel's id; and the surfaces that can make no act at all.
    #[test]
    fn an_answerer_names_its_place_and_an_unknown_surface_why() {
        use Surface::{Cli, Discord, Unnamed, Web};
        let owner = "271828182845904523";
        assert_eq!(answerer(Cli, None).via(), "cli");
        assert_eq!(answerer(Web, None).via(), "web");
        assert_eq!(answerer(Discord, discord(owner, None)).via(), "discord:dm");
        let guild = answerer(Discord, discord(owner, Some("314159265358979323")));
        assert_eq!(guild.via(), "discord:444444444444444444");
        assert_eq!(guild.who(), format!("discord:{owner} (x)"));
        for a in [answerer(Cli, None), answerer(Web, None), guild] {
            assert_eq!(a.unknown(), None, "{a:?}");
        }
        let why = |a: Answerer| a.unknown().unwrap();
        assert!(why(answerer(Unnamed, None)).contains("never a private place"));
        assert!(why(answerer(Surface::Mcp, None)).contains("never an approval surface"));
        assert!(why(answerer(Discord, None)).contains("named no channel and user"));
        assert!(why(answerer(Cli, discord(owner, None)))
            .starts_with("only the Discord binding can name a Discord channel and user"));
    }

    #[test]
    fn a_user_is_a_surface_qualified_snowflake() {
        assert_eq!(
            parse_user("discord:271828182845904523"),
            Ok(271_828_182_845_904_523)
        );
        for bad in [
            "zeroaltitude",
            "discord:zeroaltitude",
            "discord:12",
            "271828182845904523",
        ] {
            assert!(
                parse_user(bad)
                    .unwrap_err()
                    .contains("surface-qualified id"),
                "{bad}"
            );
        }
    }
}
