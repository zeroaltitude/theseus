//! What each act does at GitHub, after the gate. Before it changes anything it reads what it
//! names and checks it is in the repository and pull request the call gave (which the gate and
//! a grant judged), so a thread or comment of another pull request is never reached through a
//! call that names this one. Each act that changes something returns its inverse: the call that
//! undoes it, recorded in its `github.acted` row and named in its result.

use serde_json::{json, Value};
use theseus_tools::{AsyncResult, External, ToolFailure, ToolOutput};

use super::api::{whose, Failed};
use super::tool::{Input, Kind, MAX_BODY};
use super::{Acts, JUDGMENT};

const THREAD: &str = "query($t:ID!){node(id:$t){__typename ... on PullRequestReviewThread{isResolved pullRequest{number repository{nameWithOwner}} comments(first:1){nodes{id}}}}}";
const COMMENT_OF: &str = "query($c:ID!){node(id:$c){__typename ... on IssueComment{body viewerDidAuthor pullRequest{number repository{nameWithOwner}}} ... on PullRequestReviewComment{body viewerDidAuthor replyTo{id} pullRequest{number repository{nameWithOwner}}}}}";
const REPLY: &str = "mutation($t:ID!,$b:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$t,body:$b}){comment{id url body}}}";
const RESOLVE: &str =
    "mutation($t:ID!){resolveReviewThread(input:{threadId:$t}){thread{isResolved}}}";
const UNRESOLVE: &str =
    "mutation($t:ID!){unresolveReviewThread(input:{threadId:$t}){thread{isResolved}}}";
const COMMENT: &str = "mutation($s:ID!,$b:String!){addComment(input:{subjectId:$s,body:$b}){commentEdge{node{id url body}}}}";
const DELETE_ISSUE: &str = "mutation($c:ID!){deleteIssueComment(input:{id:$c}){clientMutationId}}";
const DELETE_REVIEW: &str =
    "mutation($c:ID!){deletePullRequestReviewComment(input:{id:$c}){clientMutationId}}";

/// How much of what GitHub says a posted text is the result shows.
const ECHO: usize = 200;

/// What an act did.
pub struct Done {
    pub words: String,
    /// The node it created, when it created one.
    pub made: Option<String>,
    /// The call that undoes it; None when nothing changed.
    pub inverse: Option<(Kind, Value)>,
}

impl Done {
    fn unchanged(words: String) -> Self {
        Self {
            words,
            made: None,
            inverse: None,
        }
    }
}

fn refused(why: String) -> Failed {
    Failed::before(why)
}

/// A refusal whose words quote GitHub's.
fn quoting(why: String) -> Failed {
    Failed {
        quotes: true,
        ..Failed::before(why)
    }
}

impl Acts {
    /// Run one act; its result is outside text, and every text in it is scrubbed.
    pub async fn act(&self, kind: Kind, input: &Value) -> AsyncResult {
        let i = Input::of(kind, input).map_err(ToolFailure::new)?;
        let marker = format!("github:{}#{}", i.repo.to_ascii_lowercase(), i.pr);
        let done = match self.listed(&i.repo) {
            false => Err(refused(format!("{} is not in [github.acts] repos", i.repo))),
            true => match kind {
                Kind::Reply => self.reply(&i).await,
                Kind::Resolve => self.resolution(&i, true).await,
                Kind::Unresolve => self.resolution(&i, false).await,
                Kind::Comment => self.comment(&i).await,
                Kind::Delete => self.delete(&i).await,
            },
        };
        match done {
            Ok(d) => {
                let meta = json!({"github_acted": row(kind, &i, &d)});
                let undo = match &d.inverse {
                    Some((k, input)) => {
                        format!("\nUndo: {} {input}", theseus_tools::wire_name(k.name()))
                    }
                    None => "\nNothing changed, so there is nothing to undo.".into(),
                };
                let text = self.clean(&format!("{}{undo}", d.words));
                Ok((ToolOutput { text, meta }, Some(External { url: marker })))
            }
            Err(f) => Err(ToolFailure {
                message: self.clean(&format!("{}: {}", kind.name(), f.message)),
                meta: json!({"external": f.mark(marker), "outcome_unknown": f.unknown}),
            }),
        }
    }

    /// A text is never posted with a secret's value in it.
    fn postable<'a>(&self, body: Option<&'a str>) -> Result<&'a str, Failed> {
        let body = body.unwrap_or("");
        match self.scrubber.scrub(body).1 {
            0 => Ok(body),
            _ => Err(refused(
                "the text holds the value of one of Theseus's secrets; nothing was posted".into(),
            )),
        }
    }

    /// The thread the call names, checked to be in its pull request: whether it is resolved, and
    /// its first comment's id (every reply in it is a reply to that one).
    async fn thread(&self, i: &Input, thread: &str) -> Result<(bool, Option<String>), Failed> {
        let data = match self.graphql(THREAD, json!({"t": thread})).await {
            Ok(d) => d,
            Err(f) => return Err(self.unseen(i, thread, f).await),
        };
        let n = &data["node"];
        if n["__typename"] != "PullRequestReviewThread" {
            return Err(refused(format!("{thread} is not a review thread")));
        }
        same_pull(i, n, thread)?;
        let first = n["comments"]["nodes"][0]["id"].as_str().map(str::to_string);
        Ok((n["isResolved"].as_bool().unwrap_or(false), first))
    }

    /// GitHub's "no such node" for the id a call names, told apart by asking for the repository:
    /// GitHub answers a token that may not see a repository just as it answers a wrong id, and
    /// the two are mended by different hands (the owner gives the token access; the caller reads
    /// the right id). Either way nothing was sent, and the same call again fails the same way.
    async fn unseen(&self, i: &Input, id: &str, f: Failed) -> Failed {
        if !f.missing {
            return f;
        }
        let said = format!("GitHub said: {}", f.message);
        match self.sees_repo(&i.repo).await {
            Ok(false) => quoting(format!(
                "the GitHub token ([secrets] {}) cannot see {}: GitHub answers that neither {id} \
                 nor the repository exists, which is how it answers a token without access to it. \
                 Nothing was sent, and calling again with this or any other id of {} fails the \
                 same way: the owner must give the token access to {} (a fine-grained token's \
                 repositories, or the organization's approval of the token). {said}",
                self.token_secret, i.repo, i.repo, i.repo
            )),
            Ok(true) => quoting(format!(
                "GitHub knows no node {id}, though the token sees {}: the id is wrong, or what it \
                 named was deleted. Nothing was sent; read {}#{}'s review threads again for the \
                 id, and do not call again with this one. {said}",
                i.repo, i.repo, i.pr
            )),
            Err(_) => f,
        }
    }

    async fn reply(&self, i: &Input) -> Result<Done, Failed> {
        let thread = i.thread.as_deref().unwrap_or("");
        let body = self.postable(i.body.as_deref())?;
        self.thread(i, thread).await?;
        let data = self.graphql(REPLY, json!({"t": thread, "b": body})).await?;
        let c = &data["addPullRequestReviewThreadReply"]["comment"];
        let id = made(c)?;
        Ok(Done {
            words: format!(
                "Replied in review thread {thread} on {}#{}: {} (comment {id}). GitHub has it as: {}",
                i.repo,
                i.pr,
                c["url"].as_str().unwrap_or(""),
                head(&self.clean(c["body"].as_str().unwrap_or("")))
            ),
            inverse: Some((
                Kind::Delete,
                json!({"repo": i.repo, "pr": i.pr, "comment": id, "thread": thread}),
            )),
            made: Some(id),
        })
    }

    async fn resolution(&self, i: &Input, resolve: bool) -> Result<Done, Failed> {
        let thread = i.thread.as_deref().unwrap_or("");
        let (resolved, _) = self.thread(i, thread).await?;
        let word = if resolve { "resolved" } else { "unresolved" };
        if resolved == resolve {
            return Ok(Done::unchanged(format!(
                "Review thread {thread} on {}#{} was already {word}.",
                i.repo, i.pr
            )));
        }
        let (query, field) = match resolve {
            true => (RESOLVE, "resolveReviewThread"),
            false => (UNRESOLVE, "unresolveReviewThread"),
        };
        let data = self.graphql(query, json!({"t": thread})).await?;
        let now = data[field]["thread"]["isResolved"].as_bool();
        if now != Some(resolve) {
            return Err(Failed {
                message: format!("GitHub did not say the thread is {word} now"),
                unknown: true,
                ..refused(String::new())
            });
        }
        let back = if resolve {
            Kind::Unresolve
        } else {
            Kind::Resolve
        };
        Ok(Done {
            words: format!("Review thread {thread} on {}#{} is {word}.", i.repo, i.pr),
            made: None,
            inverse: Some((back, json!({"repo": i.repo, "pr": i.pr, "thread": thread}))),
        })
    }

    async fn comment(&self, i: &Input) -> Result<Done, Failed> {
        let body = self.postable(i.body.as_deref())?;
        let (subject, _) = self.pull(&i.repo, i.pr).await?;
        let data = self
            .graphql(COMMENT, json!({"s": subject, "b": body}))
            .await?;
        let c = &data["addComment"]["commentEdge"]["node"];
        let id = made(c)?;
        Ok(Done {
            words: format!(
                "Commented on {}#{}: {} (comment {id}). GitHub has it as: {}",
                i.repo,
                i.pr,
                c["url"].as_str().unwrap_or(""),
                head(&self.clean(c["body"].as_str().unwrap_or("")))
            ),
            inverse: Some((
                Kind::Delete,
                json!({"repo": i.repo, "pr": i.pr, "comment": id}),
            )),
            made: Some(id),
        })
    }

    async fn delete(&self, i: &Input) -> Result<Done, Failed> {
        let id = i.comment.as_deref().unwrap_or("");
        let data = match self.graphql(COMMENT_OF, json!({"c": id})).await {
            Ok(d) => d,
            Err(f) => return Err(self.unseen(i, id, f).await),
        };
        let n = &data["node"];
        let review = match n["__typename"].as_str() {
            Some("IssueComment") => false,
            Some("PullRequestReviewComment") => true,
            _ => return Err(refused(format!("{id} is not a comment on a pull request"))),
        };
        same_pull(i, n, id)?;
        if n["viewerDidAuthor"] != json!(true) {
            return Err(refused(format!(
                "{id} is not the owner's own comment: only his own are deleted"
            )));
        }
        // Its inverse posts its words back: a delete whose words could not be posted (too long, or
        // holding a secret's value, which no act posts and no row keeps) is not made.
        let body = n["body"].as_str().unwrap_or("").to_string();
        let postable = self.postable(Some(&body)).is_ok();
        if body.trim().is_empty() || body.chars().count() > MAX_BODY || !postable {
            return Err(refused(format!(
                "{id}'s words could not be posted back, so it is not deleted here"
            )));
        }
        let inverse = match (review, i.thread.as_deref()) {
            (false, None) => (
                Kind::Comment,
                json!({"repo": i.repo, "pr": i.pr, "body": body}),
            ),
            (false, Some(_)) => return Err(refused(format!("{id} is in no review thread"))),
            (true, None) => {
                return Err(refused(format!(
                    "{id} is a review reply: give its thread, so its words can be posted back there"
                )))
            }
            (true, Some(thread)) => {
                let (_, first) = self.thread(i, thread).await?;
                if first.as_deref() == Some(id) {
                    return Err(refused(format!(
                        "{id} begins its thread, and posting it back would not begin it again"
                    )));
                }
                if first.is_none() || n["replyTo"]["id"].as_str() != first.as_deref() {
                    return Err(refused(format!("{id} is not in thread {thread}")));
                }
                (
                    Kind::Reply,
                    json!({"repo": i.repo, "pr": i.pr, "thread": thread, "body": body}),
                )
            }
        };
        let query = if review { DELETE_REVIEW } else { DELETE_ISSUE };
        self.graphql(query, json!({"c": id})).await?;
        Ok(Done {
            words: format!("Deleted the owner's comment {id} on {}#{}.", i.repo, i.pr),
            made: None,
            inverse: Some(inverse),
        })
    }
}

/// The id of what a mutation created: without one, whether it was made is not known, and no
/// inverse could name it.
fn made(c: &Value) -> Result<String, Failed> {
    match c["id"].as_str().filter(|id| !id.is_empty()) {
        Some(id) => Ok(id.to_string()),
        None => Err(Failed {
            message: "GitHub's answer named no comment, so whether it was posted is not known"
                .into(),
            unknown: true,
            ..refused(String::new())
        }),
    }
}

/// Whether a thread or comment GitHub described is on the call's repository and pull request.
fn same_pull(i: &Input, node: &Value, id: &str) -> Result<(), Failed> {
    match whose(node) {
        Some((repo, pr)) if repo == i.repo.to_ascii_lowercase() && pr == i.pr => Ok(()),
        _ => Err(refused(format!(
            "{id} is not on {}#{}: nothing was changed",
            i.repo, i.pr
        ))),
    }
}

/// The first characters of what GitHub says, on one line.
fn head(s: &str) -> String {
    let (cut, more) = crate::scrub::safe::head(s, ECHO);
    let one = cut.replace('\n', " ");
    match more {
        true => format!("{one}…"),
        false => one,
    }
}

/// The `github.acted` row: what was acted on, the verdict code gave, and the inverse call. Never
/// the token; a posted text only where the inverse posts it back.
fn row(kind: Kind, i: &Input, d: &Done) -> Value {
    json!({
        "tool": kind.name(),
        "repo": i.repo.to_ascii_lowercase(),
        "pr": i.pr,
        "thread": i.thread,
        "comment": i.comment,
        "made": d.made,
        "verdict": "reversible",
        "judgment": JUDGMENT,
        "inverse": d.inverse.as_ref().map(|(k, input)| json!({"tool": k.name(), "input": input})),
    })
}
