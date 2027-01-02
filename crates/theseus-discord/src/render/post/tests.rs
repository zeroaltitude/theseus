//! A GitHub act's card (issue 93): each act's words, and a post's text whole at any length.

use serde_json::{json, Value};
use theseus_core::github_acts::tool::{plain, preview};
use theseus_protocol::{ConfirmRequest, PlainWords};

use super::{units, GOES_ON};
use crate::render::{card, CardText, Route, DISCORD_LIMIT};

const REPO: &str = "tidewater/harbor-ops";
const HELD: &str = "a GitHub act waits for the owner's press, or a grant";

/// A question for one call of `tool` with `input`, worded as the core words it: the act's own
/// plain words and preview, the functions the core calls.
fn asked(tool: &str, input: Value) -> ConfirmRequest {
    let what = plain(tool, &input).expect("an act's input");
    ConfirmRequest {
        correlation_id: "act_01J0000000000000000c4rd93".into(),
        session_id: "ses_review".into(),
        execution_id: "exe_review".into(),
        tool: tool.into(),
        preview: preview(tool, &input),
        input,
        reason: format!("{tool} — approve ({HELD})"),
        by: "operator".into(),
        requested_at_ms: 1,
        expires_at_ms: 1_790_000_000_000,
        plain: Some(PlainWords {
            who: "How is the review going?".into(),
            what,
            why: String::new(),
            held: HELD.into(),
            risk: "writes".into(),
            yes: "runs this one call.".into(),
            no: "refuses it; the conversation is told and carries on without it.".into(),
            detail: String::new(),
        }),
        ..ConfirmRequest::default()
    }
}

fn on(extra: Value) -> Value {
    let mut v = json!({"repo": REPO, "pr": 16_956});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    v
}

/// A body of exactly `n` characters: a mention of everyone, a code fence, a spoiler, a masked
/// link and non-ASCII text in its first fifty, then sentences and paragraphs.
fn body(n: usize) -> String {
    let para = "@everyone ```fix``` café 漢字 🚀 naïve ||not hidden|| [the diff](https://example.test/d)\n\
                The training step now runs before the blueprint registers, so a cold start keeps \
                the import order.\n\n";
    para.chars().cycle().take(n).collect()
}

/// A card's messages in the order they are sent: the words first, the card with its buttons last.
fn sent(c: &CardText) -> Vec<String> {
    let mut all = c.more.clone();
    all.push(c.content.clone());
    all
}

/// The words a card's messages show, read back: each quote row without its mark and its breaks,
/// a row marked as going on joined to the row before it. The card's own `> -#` line is not words.
fn read_back(msgs: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for l in msgs.iter().flat_map(|m| m.lines()) {
        let Some(row) = l.strip_prefix("> ").filter(|r| !r.starts_with("-# ")) else {
            continue;
        };
        let row: String = row.chars().filter(|c| *c != '\u{200b}').collect();
        match row.strip_prefix(GOES_ON) {
            Some(rest) => lines
                .last_mut()
                .expect("a row to go on from")
                .push_str(rest),
            None => lines.push(row),
        }
    }
    lines.join("\n")
}

/// Nothing in a card's messages can act on Discord: no mention, no code fence, no spoiler, no
/// masked link; and each message fits.
fn inert(msgs: &[String]) {
    for m in msgs {
        assert!(units(m) <= DISCORD_LIMIT, "{} units: {m}", units(m));
        assert!(
            !m.contains("```") && !m.contains("||") && !m.contains("]("),
            "{m}"
        );
        for (i, _) in m.match_indices('@') {
            assert!(m[i + 1..].starts_with('\u{200b}'), "a live @ in {m}");
        }
    }
}

/// The five acts' cards, as the owner reads them: where each acts, on which thread or comment,
/// and a reply's and a comment's words quoted whole under that line.
#[test]
fn each_acts_card_reads_as_its_golden() {
    let reply = on(json!({"thread": "PRRT_kwDOAbCdEf7CJMAY",
        "body": "Fixed in the next commit: the import now runs first.\n\nThanks @reviewer-bot!"}));
    let comment = on(json!({"body": "@reviewer-bot review"}));
    let thread = on(json!({"thread": "PRRT_kwDOAbCdEf7CJMAY"}));
    let delete = on(json!({"comment": "PRRC_kwDOAbCdEf6x0Q", "thread": "PRRT_kwDOAbCdEf7CJMAY"}));
    let tail =
        "**Approve** runs this one call · **Decline** refuses it; the conversation is told and \
                carries on\n-# held since <t:0:R> · still waiting";
    let head = "✋ **Approve?** *How is the review going?* wants to ";
    let why = format!("risk: writes · why it asks: {HELD}");
    let cases = [
        (
            "github.thread_reply",
            reply,
            format!(
                "{head}**reply** as you on tidewater/harbor-ops#16956, in review thread \
                 `PRRT_kwDOAbCdEf7CJMAY` (75 characters)\n{why}\n\
                 > Fixed in the next commit: the import now runs first.\n> \u{200b}\n\
                 > Thanks @\u{200b}reviewer-bot!\n{tail}"
            ),
        ),
        (
            "github.thread_resolve",
            thread.clone(),
            format!(
                "{head}**resolve** review thread `PRRT_kwDOAbCdEf7CJMAY` on \
                 tidewater/harbor-ops#16956\n{why}\n{tail}"
            ),
        ),
        (
            "github.thread_unresolve",
            thread,
            format!(
                "{head}**unresolve** review thread `PRRT_kwDOAbCdEf7CJMAY` on \
                 tidewater/harbor-ops#16956\n{why}\n{tail}"
            ),
        ),
        (
            "github.pr_comment",
            comment,
            format!(
                "{head}**comment** as you on tidewater/harbor-ops#16956 (20 characters)\n{why}\n\
                 > @\u{200b}reviewer-bot review\n{tail}"
            ),
        ),
        (
            "github.comment_delete",
            delete,
            format!(
                "{head}**delete** your comment `PRRC_kwDOAbCdEf6x0Q` on tidewater/harbor-ops#16956, \
                 in review thread `PRRT_kwDOAbCdEf7CJMAY`\n{why}\n{tail}"
            ),
        ),
    ];
    for (tool, input, golden) in cases {
        let q = asked(tool, input.clone());
        let c = card(&q, &Route::Here, "");
        assert_eq!(c.content, golden, "{tool}");
        assert!(c.more.is_empty(), "{tool}: one message");
        assert!(
            !c.content.contains(tool),
            "{tool}: no tool name on its card"
        );
        if let Some(b) = input.get("body").and_then(Value::as_str) {
            assert_eq!(read_back(&sent(&c)), b, "{tool}");
        }
        inert(&sent(&c));
    }
}

/// A reply of 50, 1,500 and 5,000 characters, with a mention of everyone, a code fence and
/// non-ASCII text: every character is on the card, nothing can act on Discord, each message fits,
/// and when the card's message cannot hold the words they go first, the card with its buttons
/// last, saying where they are.
#[test]
fn a_replys_words_are_whole_at_any_length() {
    for n in [50, 1_500, 5_000] {
        let text = body(n);
        let q = asked(
            "github.thread_reply",
            on(json!({"thread": "PRRT_kwDOAbCdEf7CJMAY", "body": text})),
        );
        for route in [
            Route::Here,
            Route::Dm {
                user: 1,
                dm: "your DM".into(),
                place: "#harbor".into(),
                why: "the place is shared".into(),
            },
        ] {
            let c = card(&q, &route, "with `theseus answer`");
            let msgs = sent(&c);
            assert_eq!(read_back(&msgs), text, "{n}");
            inert(&msgs);
            assert!(c.content.contains("**Approve** runs this one call"), "{n}");
            match n {
                50 => assert!(c.more.is_empty(), "{n}: one message"),
                _ => {
                    // The words are above the card, each part numbered; the card points at them.
                    let parts = c.more.len();
                    assert!(parts > usize::from(n > 2_000), "{n}: {parts}");
                    for (i, m) in c.more.iter().enumerate() {
                        let head = format!("-# What it posts, whole ({}/{parts}):\n", i + 1);
                        assert!(m.starts_with(&head), "{m}");
                    }
                    let says = format!("its words, all {n} characters, are ");
                    assert!(c.content.contains(&says), "{}", c.content);
                    assert!(c.content.contains("just above this card"), "{}", c.content);
                }
            }
        }
    }
}

/// A line too long for one message goes on in the next, marked, and reads back whole; a
/// character a reader would not see is written out, so the card never shows other words than
/// the ones that post.
#[test]
fn a_long_line_goes_on_marked_and_an_unseen_character_is_written_out() {
    let line = "word ".repeat(1_000);
    let q = asked("github.pr_comment", on(json!({"body": line.trim_end()})));
    let c = card(&q, &Route::Here, "");
    assert!(c.more.len() >= 3, "{}", c.more.len());
    assert!(c.more[1].contains(&format!("> {GOES_ON}")), "{}", c.more[1]);
    assert_eq!(read_back(&sent(&c)), line.trim_end());
    inert(&sent(&c));

    let hidden = "approve\u{202e}evil\u{1b}[2J done";
    let q = asked("github.pr_comment", on(json!({"body": hidden})));
    let c = card(&q, &Route::Here, "");
    assert!(
        c.content.contains("> approve\\u{202e}evil\\u{1b}[2J done"),
        "{}",
        c.content
    );
}

/// The classic card (a request without plain words, as an older daemon sent) shows a post's
/// words whole too: they go first, and the card after them fits its message. (Its own first
/// line is the tool's summary of before, which this change leaves as it was.)
#[test]
fn the_classic_card_shows_a_posts_words_whole() {
    let text = body(3_000);
    let mut q = asked(
        "github.thread_reply",
        on(json!({"thread": "PRRT_kwDOAbCdEf7CJMAY", "body": text})),
    );
    q.plain = None;
    let c = card(&q, &Route::Here, "");
    assert!(!c.more.is_empty());
    assert_eq!(read_back(&sent(&c)), text);
    inert(&c.more);
    assert!(units(&c.content) <= DISCORD_LIMIT, "{}", c.content);
    assert!(c.content.contains("just above this card"), "{}", c.content);
}

/// The Details note shows a short post's words, and says where a long one's are whole.
#[test]
fn details_never_cut_a_posts_words_silently() {
    let short = asked("github.pr_comment", on(json!({"body": "@bot review"})));
    let d = crate::render::question_details(&short);
    assert!(d.contains("> @\u{200b}bot review"), "{d}");
    let long = asked("github.pr_comment", on(json!({"body": body(2_500)})));
    let d = crate::render::question_details(&long);
    assert!(
        d.contains("Its words, 2500 characters, are too long for this note"),
        "{d}"
    );
}

/// Details is counted as Discord counts (UTF-16): a post of 1,200 emoji (2,400 units, 1,200
/// characters) gets the pointer, and the note stays under the limit (review r1).
#[test]
fn details_count_an_emoji_post_as_discord_does() {
    let rockets = "🚀".repeat(1_200);
    let q = asked("github.pr_comment", on(json!({"body": rockets})));
    let d = crate::render::question_details(&q);
    assert!(units(&d) <= DISCORD_LIMIT, "{} units", units(&d));
    assert!(
        d.contains("Its words, 1200 characters, are too long for this note"),
        "{d}"
    );
}

/// The needs-you card (a question escalated to the owner's DM): a short post's words quoted in
/// it, a long one's first as messages of their own, read back exactly, each under the limit
/// (review r1).
#[test]
fn the_needs_you_card_shows_a_posts_words_whole() {
    let card = json!({"who": "How is the review going?", "what": "reply as you on tidewater/harbor-ops#7",
        "why": "", "risk": "writes", "yes": "runs this one call.", "no": "refuses it.", "held": ""});
    for n in [50, 5_000] {
        let text = body(n);
        let b = json!({"kind": "needs_you", "question": "act_1", "card": card, "choices": [],
            "asked_by": "x", "prompt": "reply", "post": text});
        let (content, before) = crate::render::needs_you_parts(&b);
        let mut msgs = before.clone();
        msgs.push(content.clone());
        assert_eq!(read_back(&msgs), text, "{n}");
        inert(&msgs);
        assert!(content.contains("-# Needs you"), "{content}");
        match n {
            50 => assert!(before.is_empty(), "{n}"),
            _ => {
                assert!(before.len() >= 3, "{}", before.len());
                assert!(content.contains("just above this card"), "{content}");
            }
        }
    }
    // Without a post, the card is as it was.
    let plain = json!({"kind": "needs_you", "question": "act_1", "card": card, "choices": []});
    assert_eq!(
        crate::render::needs_you_parts(&plain),
        (crate::render::needs_you(&plain), vec![])
    );
}

/// Issue 102 (review r1's B3): `defcon_ack`'s card lists every signal it acknowledges, whole. Fourteen signals (the
/// 05:33 burst was twelve) are well past the 800 characters a text preview is cut at; as a post preview they go first
/// as messages of their own, read back exactly, every id and the total among them, with no cut marker anywhere.
#[test]
fn the_defcon_ack_card_shows_every_signal_whole() {
    use theseus_protocol::defcon::DefconSignalView;
    let signals: Vec<DefconSignalView> = (0..14u64)
        .map(|i| DefconSignalView {
            id: format!("signing_refused@{}", 1_208_469 + 2 * i),
            kind: "signing_refused".into(),
            hard: true,
            at_ms: 1_765_456_397_000 + i * 400,
            row: "signing.refused".into(),
            session_id: None,
            what: String::new(),
            old: false,
        })
        .collect();
    let text = theseus_core::defcon::ack_tool::card_text(2, &signals);
    assert!(text.chars().count() > 1_600, "{}", text.chars().count());
    let q = ConfirmRequest {
        correlation_id: "act_01J00000000000000defcon02".into(),
        session_id: "ses_dm".into(),
        execution_id: "exe_dm".into(),
        tool: "defcon.ack".into(),
        input: json!({}),
        reason: "acknowledge DEFCON's open hard signals: defcon.ack — approve".into(),
        by: "operator".into(),
        requested_at_ms: 1,
        expires_at_ms: 1_790_000_000_000,
        preview: Some(theseus_protocol::ConfirmPreview {
            kind: theseus_protocol::ConfirmPreview::POST.into(),
            body: text.clone(),
        }),
        plain: Some(PlainWords {
            who: "clear those false positives".into(),
            what: "acknowledge DEFCON's open hard signals".into(),
            why: String::new(),
            held: "the owner's acknowledgement of DEFCON, his own press".into(),
            risk: "writes".into(),
            yes: "runs this one call.".into(),
            no: "refuses it; the conversation is told and carries on without it.".into(),
            detail: String::new(),
        }),
        ..ConfirmRequest::default()
    };
    let c = card(&q, &Route::Here, "");
    let msgs = sent(&c);
    assert_eq!(read_back(&msgs), text);
    for s in &signals {
        assert!(read_back(&msgs).contains(&s.id), "{}", s.id);
    }
    assert!(read_back(&msgs).contains("Total: 14."));
    for m in &msgs {
        assert!(units(m) <= DISCORD_LIMIT, "{} units", units(m));
        assert!(!m.contains("is cut"), "{m}");
    }
}
