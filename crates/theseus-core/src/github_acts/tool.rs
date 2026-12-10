//! The five acts as tools: their inputs, schemas and plans. Each runs in the daemon
//! (`Backend::Async`) and never as a job; [`super::run`] does the work.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::ConfirmPreview;
use theseus_tools::{AsyncRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::{Acts, COMMENT, DELETE, REPLY, RESOLVE, UNRESOLVE};

/// The longest text a reply or comment may be, in characters.
pub const MAX_BODY: usize = 16_000;

/// Which act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Reply,
    Resolve,
    Unresolve,
    Comment,
    Delete,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Reply,
        Kind::Resolve,
        Kind::Unresolve,
        Kind::Comment,
        Kind::Delete,
    ];

    /// The act a tool's name is, if it is one.
    pub fn of(tool: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.name() == tool)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Reply => REPLY,
            Kind::Resolve => RESOLVE,
            Kind::Unresolve => UNRESOLVE,
            Kind::Comment => COMMENT,
            Kind::Delete => DELETE,
        }
    }

    fn description(self) -> &'static str {
        match self {
            Kind::Reply => {
                "Reply in a pull request's review thread (its node id, PRRT_...), as the owner's \
                 GitHub account. Undone by github_comment_delete, which its result names."
            }
            Kind::Resolve => {
                "Mark a pull request's review thread (PRRT_...) resolved. Undone by \
                 github_thread_unresolve."
            }
            Kind::Unresolve => {
                "Mark a resolved review thread (PRRT_...) unresolved again. Undone by \
                 github_thread_resolve."
            }
            Kind::Comment => {
                "Comment on a pull request's conversation, as the owner's GitHub account (to ask a \
                 review bot to look again, say). Undone by github_comment_delete."
            }
            Kind::Delete => {
                "Delete one of the owner's own comments on a pull request (IC_... or a review \
                 reply PRRC_..., with its thread). Undone by posting its words again, which its \
                 result names."
            }
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Kind::Reply => &["repo", "pr", "thread", "body"],
            Kind::Resolve | Kind::Unresolve => &["repo", "pr", "thread"],
            Kind::Comment => &["repo", "pr", "body"],
            Kind::Delete => &["repo", "pr", "comment", "thread"],
        }
    }
}

/// Every act's input: each takes the fields [`Kind::fields`] names.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub repo: String,
    pub pr: u64,
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
}

/// A GitHub node id as GraphQL gives one.
fn node_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'='))
}

impl Input {
    /// Parse and check `input` for `kind`: an error begins `invalid input`.
    pub fn of(kind: Kind, input: &Value) -> Result<Self, String> {
        let bad = |why: String| format!("invalid input: {why}");
        let i: Input = theseus_tools::parse(input)?;
        let given = |f: &str, v: bool| match (kind.fields().contains(&f), v) {
            (false, true) => Err(bad(format!("{} takes no {f}", kind.name()))),
            _ => Ok(()),
        };
        given("thread", i.thread.is_some())?;
        given("comment", i.comment.is_some())?;
        given("body", i.body.is_some())?;
        if !crate::config::github_acts::repo_ok(&i.repo) {
            return Err(bad(format!("repo {:?} is not owner/name", i.repo)));
        }
        if i.pr == 0 {
            return Err(bad("pr is a pull request's number".into()));
        }
        let needs_thread = matches!(kind, Kind::Reply | Kind::Resolve | Kind::Unresolve);
        match (&i.thread, needs_thread) {
            (None, true) => return Err(bad("thread is the review thread's node id".into())),
            (Some(t), _) if !node_ok(t) => return Err(bad("thread is not a node id".into())),
            _ => {}
        }
        match (&i.comment, kind == Kind::Delete) {
            (None, true) => return Err(bad("comment is the comment's node id".into())),
            (Some(c), _) if !node_ok(c) => return Err(bad("comment is not a node id".into())),
            _ => {}
        }
        let needs_body = matches!(kind, Kind::Reply | Kind::Comment);
        match (&i.body, needs_body) {
            (None, true) => return Err(bad("body is the text to post".into())),
            (Some(b), true) if b.trim().is_empty() => return Err(bad("body is empty".into())),
            (Some(b), true) if b.chars().count() > MAX_BODY => {
                return Err(bad(format!("body is over {MAX_BODY} characters")))
            }
            _ => {}
        }
        Ok(i)
    }

    /// What the call does, as a card's plain words open with it (issue 93): the verb, the pull
    /// request, and the thread or comment it names. The words a reply or comment posts are the
    /// question's preview ([`preview`]), whole.
    pub fn plain(&self, kind: Kind) -> String {
        let at = format!("{}#{}", self.repo, self.pr);
        let id = |s: &Option<String>| format!("`{}`", s.as_deref().unwrap_or(""));
        let chars = self.body.as_deref().map_or(0, |b| b.chars().count());
        let thread = id(&self.thread);
        match kind {
            Kind::Reply => {
                format!("reply as you on {at}, in review thread {thread} ({chars} characters)")
            }
            Kind::Resolve => format!("resolve review thread {thread} on {at}"),
            Kind::Unresolve => format!("unresolve review thread {thread} on {at}"),
            Kind::Comment => format!("comment as you on {at} ({chars} characters)"),
            Kind::Delete => {
                let inside = match self.thread {
                    Some(_) => format!(", in review thread {thread}"),
                    None => String::new(),
                };
                format!("delete your comment {} on {at}{inside}", id(&self.comment))
            }
        }
    }

    /// The call in one line, for the card and the record.
    pub fn summary(&self, kind: Kind) -> String {
        let at = format!("{}#{}", self.repo, self.pr);
        let chars = |b: &Option<String>| b.as_deref().map_or(0, |b| b.chars().count());
        let thread = self.thread.as_deref().unwrap_or("");
        match kind {
            Kind::Reply => format!(
                "reply in review thread {thread} on {at} ({} characters)",
                chars(&self.body)
            ),
            Kind::Resolve => format!("resolve review thread {thread} on {at}"),
            Kind::Unresolve => format!("unresolve review thread {thread} on {at}"),
            Kind::Comment => format!("comment on {at} ({} characters)", chars(&self.body)),
            Kind::Delete => format!(
                "delete the owner's comment {} on {at}",
                self.comment.as_deref().unwrap_or("")
            ),
        }
    }
}

/// The plain words of a call of `tool` (an act's name), when it is an act and its input reads.
pub fn plain(tool: &str, input: &Value) -> Option<String> {
    let kind = Kind::of(tool)?;
    Some(Input::of(kind, input).ok()?.plain(kind))
}

/// What a reply's or a comment's question shows: the words it posts, whole and exactly as the
/// call carries them (issue 93). The question is bound to the call's input, so what the owner
/// reads is what runs; a text holding a secret's value is shown masked, and refused at the run.
pub fn preview(tool: &str, input: &Value) -> Option<ConfirmPreview> {
    Kind::of(tool).filter(|k| matches!(k, Kind::Reply | Kind::Comment))?;
    Some(ConfirmPreview {
        kind: ConfirmPreview::POST.into(),
        body: input.get("body")?.as_str()?.to_string(),
    })
}

/// One act, holding the configured acts.
pub struct Act {
    kind: Kind,
    acts: Arc<Acts>,
}

impl Act {
    pub fn new(kind: Kind, acts: Arc<Acts>) -> Self {
        Self { kind, acts }
    }
}

impl Tool for Act {
    fn name(&self) -> &str {
        self.kind.name()
    }

    fn description(&self) -> &str {
        self.kind.description()
    }

    fn input_schema(&self) -> Value {
        let mut props = serde_json::Map::new();
        for f in self.kind.fields() {
            let p = match *f {
                "repo" => json!({"type": "string", "description": "owner/name"}),
                "pr" => {
                    json!({"type": "integer", "minimum": 1, "description": "the pull request's number"})
                }
                "thread" => {
                    json!({"type": "string", "description": "the review thread's node id (PRRT_...)"})
                }
                "comment" => {
                    json!({"type": "string", "description": "the comment's node id (IC_... or PRRC_...)"})
                }
                _ => json!({"type": "string", "description": "the text, in Markdown"}),
            };
            props.insert((*f).into(), p);
        }
        let required: Vec<&str> = self
            .kind
            .fields()
            .iter()
            .copied()
            .filter(|f| !(self.kind == Kind::Delete && *f == "thread"))
            .collect();
        json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = Input::of(self.kind, input)?;
        Ok(Plan {
            summary: i.summary(self.kind),
            class: Some(ToolClass::Write),
            ..Default::default()
        })
    }

    fn run_async(&self, input: &Value, _ctx: &ToolCtx) -> AsyncRun {
        let (kind, acts, input) = (self.kind, self.acts.clone(), input.clone());
        Box::pin(async move { acts.act(kind, &input).await })
    }
}
