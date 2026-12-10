//! What an act's question shows the owner (issue 93), through the whole core: each act's card
//! says in plain words where it acts and on which thread or comment, and a reply's or a comment's
//! question carries the words it posts as its preview, whole and exactly the call's input (the
//! question is bound to that input, so what the owner reads is what runs), at 50, 1,500 and
//! 5,000 characters, with an `@everyone`, a triple backtick and non-ASCII text in them.

use serde_json::{json, Value};
use theseus_protocol::{ConfirmPreview, ConfirmRequest};

use super::tests_core::{call, rig, Rig, REPO};

/// A body of exactly `n` characters, holding a mention of everyone, a code fence, a spoiler, a
/// masked link and non-ASCII text from its first fifty.
pub(super) fn body(n: usize) -> String {
    let para = "@everyone ```fix``` café 漢字 🚀 naïve ||not hidden|| [the diff](https://example.test/d)\n\
                The training step now runs before the blueprint registers, so a cold start keeps \
                the import order.\n\n";
    para.chars().cycle().take(n).collect()
}

/// The owner's DM, where one call of `tool` (its wire name) with `input` waits: its question.
async fn asked(r: &Rig, input: &Value) -> ConfirmRequest {
    let sid = r.dm();
    let res = r.owners_turn(&sid, "work through the review").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{input}: {res:?}");
    let mut qs = r.core.pending_confirms(&sid).unwrap();
    assert_eq!(qs.len(), 1, "{input}");
    qs.remove(0)
}

fn on12(extra: Value) -> Value {
    let mut v = json!({"repo": REPO, "pr": 12});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

/// Each act's question: its plain words name where it acts and the thread or comment, and only a
/// reply or a comment carries a preview, which is its body exactly.
#[tokio::test]
async fn each_acts_card_says_where_and_a_post_shows_its_words_whole() {
    let words = "Renamed in the next commit.";
    let cases = [
        (
            "github_thread_reply",
            on12(json!({"thread": "PRRT_a", "body": words})),
            "reply as you on example/repo#12, in review thread `PRRT_a` (27 characters)",
        ),
        (
            "github_thread_resolve",
            on12(json!({"thread": "PRRT_a"})),
            "resolve review thread `PRRT_a` on example/repo#12",
        ),
        (
            "github_thread_unresolve",
            on12(json!({"thread": "PRRT_a"})),
            "unresolve review thread `PRRT_a` on example/repo#12",
        ),
        (
            "github_pr_comment",
            on12(json!({"body": words})),
            "comment as you on example/repo#12 (27 characters)",
        ),
        (
            "github_comment_delete",
            on12(json!({"comment": "PRRC_old", "thread": "PRRT_a"})),
            "delete your comment `PRRC_old` on example/repo#12, in review thread `PRRT_a`",
        ),
    ];
    for (tool, input, what) in cases {
        let r = rig(call("t1", tool, input.clone()), |_| {}).await;
        let q = asked(&r, &input).await;
        let plain = q.plain.as_ref().expect("plain words");
        assert_eq!(plain.what, what, "{tool}");
        assert_eq!(
            q.input, input,
            "{tool}: the question is the call's own input"
        );
        match input.get("body").and_then(Value::as_str) {
            Some(b) => {
                let p = q.preview.as_ref().expect("a post's preview");
                assert_eq!(p.kind, ConfirmPreview::POST, "{tool}");
                assert_eq!(p.body, b, "{tool}");
            }
            None => assert!(q.preview.is_none(), "{tool}: {:?}", q.preview),
        }
    }
}

/// A reply's words at 50, 1,500 and 5,000 characters, and a comment's at 5,000: the preview is
/// the whole body, character for character, mention, fence and non-ASCII included.
#[tokio::test]
async fn a_posts_preview_is_its_whole_body_at_any_length() {
    for (tool, n) in [
        ("github_thread_reply", 50),
        ("github_thread_reply", 1_500),
        ("github_thread_reply", 5_000),
        ("github_pr_comment", 5_000),
    ] {
        let text = body(n);
        assert_eq!(text.chars().count(), n);
        let input = match tool {
            "github_thread_reply" => on12(json!({"thread": "PRRT_a", "body": text})),
            _ => on12(json!({"body": text})),
        };
        let r = rig(call("t1", tool, input.clone()), |_| {}).await;
        let q = asked(&r, &input).await;
        let p = q.preview.clone().expect("a post's preview");
        assert_eq!(p.body, text, "{tool} at {n}");
        // The needs-you card's payload (a question escalated to the owner's DM) carries the
        // words whole too, from the display copy the escalation draws (review r1).
        let a = r
            .core
            .kernel
            .pending_confirms()
            .unwrap()
            .into_iter()
            .find(|a| a.correlation_id == q.correlation_id)
            .expect("its action");
        let shown = r.core.display_question(&q);
        let body = crate::needs_you::card_body(&a, &shown, "Theseus", None);
        assert_eq!(body["post"], json!(text), "{tool} at {n}: the card's post");
        let line = crate::needs_you::body_of(&a, &shown, "Theseus");
        assert_eq!(
            line["post"],
            json!(text),
            "{tool} at {n}: the one-line post's"
        );
        assert!(
            q.plain
                .unwrap()
                .what
                .ends_with(&format!("({n} characters)")),
            "{tool} at {n}"
        );
    }
}
