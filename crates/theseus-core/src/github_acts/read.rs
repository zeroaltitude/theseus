//! `github.read`: one issue or pull request as people wrote it, by the typed way (issue 174). `gh` in a shell prints the
//! same words, and nothing reads a shell line to tell that they are a stranger's; this result always carries the outside
//! mark. It is offered with the acts, under the owner's wall ([`super::refusal`]), and reads any repository the token
//! sees. It changes nothing.

use std::fmt::Write as _;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{
    AsyncRun, Backend, External, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::{Acts, READ};

/// The newest comments, reviews and threads one read gives.
const QUERY: &str = "query($o:String!,$n:String!,$p:Int!){repository(owner:$o,name:$n){issueOrPullRequest(number:$p){__typename ... on Issue{title url state body author{login} labels(first:20){nodes{name}} comments(last:50){totalCount nodes{id body createdAt author{login}}}} ... on PullRequest{title url state body author{login} labels(first:20){nodes{name}} comments(last:50){totalCount nodes{id body createdAt author{login}}} reviews(last:20){totalCount nodes{id state body createdAt author{login}}} reviewThreads(last:50){totalCount nodes{id isResolved path line comments(last:20){totalCount nodes{id body createdAt author{login}}}}}}}}}";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    repo: String,
    number: u64,
}

impl Read {
    /// The call's input, checked, with nothing of a secret's value in it: its repository and number go to GitHub, and
    /// into the plan and the mark.
    fn input(&self, input: &Value) -> Result<Input, String> {
        let i: Input = theseus_tools::parse(input).map_err(|_| {
            "invalid input: give `repo`, as owner/name, and `number`, a whole number, and nothing else"
        })?;
        let at = format!("{} {}", i.repo, i.number);
        if self.0.clean(&at) != at {
            return Err(
                "invalid input: it holds the value of one of Theseus's secrets; nothing was asked"
                    .into(),
            );
        }
        if !crate::config::github_acts::repo_ok(&i.repo) {
            return Err(format!(
                "invalid input: repo {:?} is not owner/name",
                i.repo
            ));
        }
        Ok(i)
    }
}

pub struct Read(pub Arc<Acts>);

impl Tool for Read {
    fn name(&self) -> &str {
        READ
    }

    fn description(&self) -> &str {
        "Read one GitHub issue or pull request: its text, labels, newest comments, reviews and review threads (with the \
         ids the review acts take). Use it rather than gh in a shell."
    }

    fn input_schema(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["repo", "number"], "properties": {
            "repo": {"type": "string", "description": "owner/name"},
            "number": {"type": "integer", "minimum": 1, "description": "the issue's or pull request's number"}}})
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = self.input(input)?;
        Ok(Plan {
            summary: format!("read {}#{}", i.repo, i.number),
            ..Plan::default()
        })
    }

    fn run_async(&self, input: &Value, _ctx: &ToolCtx) -> AsyncRun {
        let (acts, input) = (self.0.clone(), self.input(input));
        Box::pin(async move {
            let i = input.map_err(ToolFailure::new)?;
            let url = format!("github:{}#{}", i.repo.to_ascii_lowercase(), i.number);
            let (o, n) = i.repo.split_once('/').unwrap_or((&i.repo, ""));
            let vars = json!({"o": o, "n": n, "p": i.number});
            let data = acts.graphql(QUERY, vars).await.map_err(|f| ToolFailure {
                message: acts.clean(&format!("{READ}: {}", f.message)),
                meta: json!({"external": f.mark(url.clone())}),
            })?;
            let at = &data["repository"]["issueOrPullRequest"];
            if !at.is_object() {
                return Err(ToolFailure::new(format!(
                    "{READ}: {}#{} is no issue or pull request the token sees",
                    i.repo, i.number
                )));
            }
            let output = ToolOutput {
                text: acts.clean(&page(at)),
                meta: json!({"repo": i.repo, "number": i.number}),
            };
            Ok((output, Some(External { url })))
        })
    }
}

/// The issue or pull request in words: who wrote each part, and when.
fn page(at: &Value) -> String {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let who = |v: &Value| v["author"]["login"].as_str().unwrap_or("ghost").to_string();
    let list = |v: &Value| v["nodes"].as_array().cloned().unwrap_or_default();
    let labels: Vec<String> = list(&at["labels"]).iter().map(|l| s(l, "name")).collect();
    let mut out = format!(
        "{} \"{}\", {}, by {}{}\n{}\n\n{}\n",
        s(at, "__typename"),
        s(at, "title"),
        s(at, "state").to_lowercase(),
        who(at),
        match labels.is_empty() {
            true => String::new(),
            false => format!(", labels: {}", labels.join(", ")),
        },
        s(at, "url"),
        s(at, "body"),
    );
    for (part, name) in [("comments", "Comment"), ("reviews", "Review")] {
        let all = list(&at[part]);
        let total = at[part]["totalCount"].as_u64().unwrap_or(0);
        if total > all.len() as u64 {
            let _ = writeln!(out, "\n[the newest {} of {total} {part}]", all.len());
        }
        for c in &all {
            let state = s(c, "state").to_lowercase();
            let sep = if state.is_empty() { "" } else { ", " };
            let (id, at, body) = (s(c, "id"), s(c, "createdAt"), s(c, "body"));
            let _ = writeln!(
                out,
                "\n{name} {id} by {}, {at}{sep}{state}:\n{body}",
                who(c)
            );
        }
    }
    let threads = list(&at["reviewThreads"]);
    let total = at["reviewThreads"]["totalCount"].as_u64().unwrap_or(0);
    if total > threads.len() as u64 {
        let _ = writeln!(out, "\n[the newest {} of {total} threads]", threads.len());
    }
    for t in &threads {
        let state = if t["isResolved"] == true {
            "resolved"
        } else {
            "open"
        };
        let line = t["line"]
            .as_u64()
            .map_or(String::new(), |l| format!(":{l}"));
        let _ = writeln!(
            out,
            "\nThread {}, {state}, {}{line}:",
            s(t, "id"),
            s(t, "path")
        );
        let said = list(&t["comments"]);
        let total = t["comments"]["totalCount"].as_u64().unwrap_or(0);
        if total > said.len() as u64 {
            let _ = writeln!(out, "[the newest {} of {total} comments]", said.len());
        }
        for c in &said {
            let _ = writeln!(out, "{} ({}): {}", who(c), s(c, "id"), s(c, "body"));
        }
    }
    out
}
