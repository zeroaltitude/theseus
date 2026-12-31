//! A question with options on Discord (theseus-j7cje): the words of its
//! settle and of its needs-you post. A child module of `render` (which is at
//! its ceiling); `discord-board` dresses the card later.

use theseus_core::outbox::Closed;

use super::clip;

/// How a card reads once its `owner_ask` closed: the owner's choice, or the
/// clock's.
pub fn settled(closed: &Closed, line: &str) -> String {
    let by = closed
        .by
        .as_deref()
        .map_or_else(|| "the owner".into(), theseus_protocol::by_words);
    let note = closed.note.as_deref().unwrap_or("");
    match closed.how.as_str() {
        "asked_expired" => format!(
            "⌛ **Expired**: nobody answered within {note}; its default applies, or the model \
             decides · {line}"
        ),
        _ => format!("✅ **Answered** by {by}: {} · {line}", clip(note, 200)),
    }
}

/// The needs-you post's text: who needs you, what, the options numbered, and
/// when it expires, or since when it has been held (a Discord timestamp the
/// client draws).
pub fn needs_you(body: &serde_json::Value) -> String {
    needs_you_with(body, "")
}

/// The needs-you post as its messages (issue 93): a GitHub act's words (`post`) whole, in the
/// post when it holds them, else first as messages of their own, the post with its buttons last.
pub fn needs_you_parts(body: &serde_json::Value) -> (String, Vec<String>) {
    match body["post"].as_str() {
        Some(words) => super::post::around(words, |hunk| needs_you_with(body, hunk)),
        None => (needs_you(body), Vec::new()),
    }
}

/// [`needs_you`], with `hunk` (a post's quoted words) under what it wants.
fn needs_you_with(body: &serde_json::Value, hunk: &str) -> String {
    if body["card"].is_object() {
        return card_text(body, hunk);
    }
    let who = body["asked_by"].as_str().unwrap_or("A task");
    let prompt = body["prompt"].as_str().unwrap_or("");
    let mut t = format!("🔔 **Needs you** · {who}\n**{}**", clip(prompt, 500));
    for (i, c) in body["choices"].as_array().into_iter().flatten().enumerate() {
        t.push_str(&format!("\n{}. {}", i + 1, c.as_str().unwrap_or("")));
    }
    t.push_str(hunk);
    // Held, not expired, past its first life (theseus-la5oc): the same two
    // clauses `card_text` says below, for the one-line post (`dm_cards` off).
    if body["held"] == true {
        if let Some(r) = body["requested_at_ms"].as_u64().filter(|r| *r > 0) {
            t.push_str(&format!(
                "\n-# held since <t:{}:R> · still waiting",
                r / 1000
            ));
        }
    } else if let Some(e) = body["expires_at_ms"].as_u64().filter(|e| *e > 0) {
        t.push_str(&format!("\n-# expires <t:{}:R>", e / 1000));
    }
    t
}

/// A needs-you card in plain words (theseus-suvpe): what it wants in bold (a
/// batch's card leads with its number), a question's options numbered, why it
/// asks, and what yes does; then when it expires and how to answer it.
fn card_text(body: &serde_json::Value, hunk: &str) -> String {
    let c = &body["card"];
    let said = |k: &str| c[k].as_str().unwrap_or("");
    let lead = match (c["n"].as_u64(), c["of"].as_u64()) {
        (Some(n), Some(of)) => format!("**{n} of {of}** · "),
        _ => String::new(),
    };
    // An approval in plain words (theseus-cudar): who wants to do what, the
    // risk and the model's reason, what Yes and No do, and the rule that held it.
    let plain = !said("who").is_empty();
    let mut t = match plain {
        true => format!(
            "🔔 {lead}**{}** wants to **{}**",
            clip(said("who"), 160),
            clip(said("what"), 300)
        ),
        false => format!("🔔 {lead}**{}**", clip(said("what"), 400)),
    };
    for (i, ch) in body["choices"].as_array().into_iter().flatten().enumerate() {
        t.push_str(&format!("\n{}. {}", i + 1, ch.as_str().unwrap_or("")));
    }
    if plain {
        t.push_str(&format!(
            "\n{} **{}**",
            risk_mark(said("risk")),
            said("risk")
        ));
        if !said("why").is_empty() {
            t.push_str(&format!(" · why: {}", clip(said("why"), 200)));
        }
        if body["choices"].as_array().is_none_or(Vec::is_empty) {
            t.push_str(&format!(
                "\n✅ {}\n❎ {}",
                clip(said("yes"), 200),
                clip(said("no"), 200)
            ));
        }
        // The approve list's clause is often the model's reason too: say it once.
        if !said("held").is_empty() && said("held") != said("why") {
            t.push_str(&format!("\n-# held because {}", clip(said("held"), 200)));
        }
    } else {
        t.push_str(&format!("\n{}", clip(said("why"), 300)));
        if body["choices"].as_array().is_none_or(Vec::is_empty) {
            t.push_str(&format!("\n{}", clip(said("yes"), 200)));
        }
    }
    t.push_str(hunk);
    t.push_str("\n-# Needs you");
    t.push_str(&when_clause(body));
    // A call the floor holds is approved by its own button or `theseus answer`
    // only: a reply can decline, and a yes in a reply is refused.
    if body["floor"] == true && body["choices"].as_array().is_none_or(Vec::is_empty) {
        t.push_str(" · tap Approve or Decline, or `theseus answer` in your terminal; a reply can only decline");
        return t;
    }
    t.push_str(match body["choices"].as_array().is_none_or(Vec::is_empty) {
        true => " · tap, or reply yes or no",
        // Words in a chat do not answer a card of the daemon's own.
        false if body["by_press"] == true => " · tap one",
        false => " · tap, or reply with its number",
    });
    t
}

/// Held, not expired, past its first life (theseus-la5oc): the same words
/// `render::heldquestion::footer_clause` says for the card it posts at ask
/// time, said here for the needs-you post that may still say so long after.
pub(super) fn when_clause(body: &serde_json::Value) -> String {
    if body["held"] == true {
        if let Some(r) = body["requested_at_ms"].as_u64().filter(|r| *r > 0) {
            return format!(" · held since <t:{}:R> · still waiting", r / 1000);
        }
    } else if let Some(e) = body["expires_at_ms"].as_u64().filter(|e| *e > 0) {
        return format!(" · expires <t:{}:R>", e / 1000);
    }
    String::new()
}

/// The mark that goes with a risk badge's words.
fn risk_mark(risk: &str) -> &'static str {
    match risk {
        "read-only" => "👁️",
        "writes" => "✏️",
        "runs a program" => "⚙️",
        "network" => "🌐",
        "spends" => "💲",
        "touches secrets" => "🔑",
        "touches Theseus's own state" => "🔒",
        _ => "▫️",
    }
}

/// What the Details press shows its presser alone: the whole request, as the
/// core lists it: what, the target, its preview, the rule that held it, who
/// asked, when it expires — or, for a held question, how long it has been
/// waiting (`heldquestion`) — and the question's id.
pub fn details(req: &theseus_protocol::ConfirmRequest) -> String {
    if super::settings::is_settings(req) {
        return super::settings::details(req);
    }
    let mut t = format!(
        "**Details**\n**What:** {}",
        clip(
            &theseus_protocol::term::words::summarize(&req.tool, &req.input),
            300
        )
    );
    if let Some(r) = req.resource.as_deref().filter(|r| !r.is_empty()) {
        t.push_str(&format!(
            "\n**Target:** `{}`",
            clip(&r.replace('`', "'"), 200)
        ));
    }
    t.push_str(&format!("\n**Tool:** `{}`", req.tool));
    t.push_str(&format!("\n**Rule:** {}", clip(req.reason.trim(), 400)));
    let asker = match (&req.plain, &req.task) {
        (Some(p), _) => p.who.clone(),
        (_, Some(task)) => format!("task {}", task.short),
        _ => format!("conversation …{}", tail(&req.session_id)),
    };
    if let Some(p) = &req.plain {
        t.push_str(&format!("\n**Risk:** {}", p.risk));
    }
    t.push_str(&format!("\n**Asked by:** {asker}"));
    if let Some(when) = super::heldquestion::details_line(req) {
        t.push_str(&when);
    }
    t.push_str(&format!("\n**Id:** `{}`", req.correlation_id));
    let hunk = super::code::command_shown(req).unwrap_or_else(|| super::preview::hunk(req));
    // Counted as Discord counts (UTF-16): a post of emoji is twice its characters.
    if !hunk.is_empty() && super::post::units(&t) + super::post::units(&hunk) < 1900 {
        t.push_str(&hunk);
    } else if let Some(words) = super::post::words(req) {
        // A GitHub act's words are never cut (issue 93): this note says where they are whole.
        t.push_str(&format!(
            "\n-# Its words, {} characters, are too long for this note: they are whole on its \
             card, in `theseus answer` and in the web UI",
            words.chars().count()
        ));
    }
    super::post::clip_units(&clip(&t, 2000), 2000)
}

fn tail(id: &str) -> String {
    let mut t: Vec<char> = id.chars().rev().take(8).collect();
    t.reverse();
    t.into_iter().collect()
}

/// The card of an `owner_ask` question: the question, its options numbered
/// (`Buttons::Ask` draws one button each), and when it expires and what it
/// expires to. `task` is the line's task prefix.
pub fn card(
    req: &theseus_protocol::ConfirmRequest,
    task: &str,
    route: &super::Route,
    elsewhere: &str,
) -> super::CardText {
    let ask = theseus_protocol::work::ask::AskInput::parse(&req.input).ok();
    let question = ask.as_ref().map_or("a question", |a| a.question.as_str());
    let mut content = format!("❓ **{task}{}**", clip(question, 500));
    for (i, o) in ask.iter().flat_map(|a| a.options.iter()).enumerate() {
        content.push_str(&format!("\n**{}.** {}", i + 1, o.label));
        if let Some(d) = o.detail.as_deref().filter(|d| !d.trim().is_empty()) {
            content.push_str(&format!(" — {}", clip(d, 200)));
        }
    }
    let asked_for = match route {
        super::Route::Dm { place, .. } => format!("for {place} · "),
        _ => String::new(),
    };
    let also = match elsewhere {
        "" => String::new(),
        e => format!(" · you can also answer {e}"),
    };
    let fallback = ask
        .as_ref()
        .map_or("no default".to_string(), |a| a.on_expiry());
    content.push_str(&format!(
        "\n-# {asked_for}expires <t:{}:R> ({fallback}){also}",
        req.expires_at_ms / 1000
    ));
    super::CardText {
        content,
        line: format!("{task}asks: {}", clip(question, 80)),
        budget: false,
        more: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// A card shows what, why and what yes does, in that order, with the
    /// expiry and how to answer beneath; a batch's leads with its number; an
    /// ask's options are numbered. A post without a `card` reads as before.
    #[test]
    fn the_card_speaks_plain_words() {
        let card = json!({"kind": "approval", "what": "edit `crates/theseus-core/src/compiler/effort.rs`",
            "why": "Theseus's self-repair: Calls from harness fail asks: `fs.edit` is set to ask before it runs.",
            "yes": "Yes runs this one call."});
        let body = json!({"kind": "needs_you", "card": card, "asked_by": "x", "prompt": "edit",
            "choices": [], "expires_at_ms": 1_700_000_000_000_u64, "text": "plain"});
        let t = super::needs_you(&body);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 4, "{t}");
        assert_eq!(
            lines[0],
            "🔔 **edit `crates/theseus-core/src/compiler/effort.rs`**"
        );
        assert!(lines[1].contains("is set to ask before it runs"), "{t}");
        assert_eq!(lines[2], "Yes runs this one call.");
        assert!(
            lines[3].starts_with("-# Needs you · expires <t:1700000000:R>"),
            "{t}"
        );
        assert!(
            !t.contains("enforcement") && !t.contains("theseus answer"),
            "{t}"
        );

        let mut nth = body;
        nth["card"]["n"] = json!(2);
        nth["card"]["of"] = json!(3);
        assert!(
            super::needs_you(&nth).starts_with("🔔 **2 of 3** · **edit"),
            "{nth}"
        );

        let ask = json!({"kind": "needs_you", "choices": ["Careful", "Ship it"],
            "card": {"kind": "ask", "what": "Which plan?", "why": "Theseus asks you to choose.", "yes": "x"}});
        let t = super::needs_you(&ask);
        assert!(t.contains("\n1. Careful\n2. Ship it\n"), "{t}");
        assert!(!t.contains("\nx\n"), "an ask has no yes line: {t}");

        let old = json!({"asked_by": "Theseus", "prompt": "Ship it?", "choices": []});
        assert_eq!(
            super::needs_you(&old),
            "🔔 **Needs you** · Theseus\n**Ship it?**"
        );
    }

    /// A card in plain words (theseus-cudar) says who wants to do what, the
    /// risk and the model's reason, what Yes and No do, and why it is held;
    /// the line its settle repeats keeps all of that, so an Expired card is
    /// still the question it was.
    #[test]
    fn an_approval_card_names_who_what_why_risk_and_yes_no() {
        let line = "Theseus's self-repair: fix the tides wanted to read its own report from the 05:12 run · read-only · why: to see why the last run stopped";
        let card = json!({"kind": "approval", "what": "read its own report from the 05:12 run",
            "who": "Theseus's self-repair: fix the tides", "risk": "read-only",
            "why": "to see why the last run stopped", "held": "`fs.read` is set to ask before it runs",
            "yes": "Yes runs this one call.", "no": "No refuses it; the session is told and carries on without it.",
            "line": line});
        let body = json!({"kind": "needs_you", "card": card, "choices": [], "prompt": "x"});
        let t = super::needs_you(&body);
        assert!(
            t.starts_with("🔔 **Theseus's self-repair: fix the tides** wants to **read its own report from the 05:12 run**"),
            "{t}"
        );
        assert!(
            t.contains("👁️ **read-only** · why: to see why the last run stopped"),
            "{t}"
        );
        assert!(
            t.contains("✅ Yes runs this one call.\n❎ No refuses it"),
            "{t}"
        );
        assert!(t.contains("-# held because `fs.read` is set to ask"), "{t}");
        for raw in ["tsk_", "ses_", "…", "enforcement"] {
            assert!(!t.contains(raw), "{raw} in {t}");
        }
        // The Expired edit repeats the whole question.
        let closed = theseus_core::outbox::Closed {
            how: "expired".into(),
            note: Some("5 min".into()),
            ..Default::default()
        };
        let settled = crate::render::settled(&closed, line, false);
        assert!(
            settled.starts_with("⌛ **Expired**: nobody answered within 5 min"),
            "{settled}"
        );
        for kept in [
            "self-repair: fix the tides",
            "05:12 run",
            "read-only",
            "why: to see why",
        ] {
            assert!(settled.contains(kept), "{kept} in {settled}");
        }
    }

    /// A card whose reason and held clause are the same words says them once;
    /// one whose clauses differ keeps the `held because` line.
    #[test]
    fn a_held_clause_equal_to_the_reason_is_printed_once() {
        let card = |why: &str, held: &str| {
            let card = json!({"kind": "approval", "what": "write a file", "who": "Calls from harness",
                "risk": "writes", "why": why, "held": held, "yes": "Yes runs this one call.",
                "no": "No refuses it.", "line": "x"});
            super::needs_you(
                &json!({"kind": "needs_you", "card": card, "choices": [], "prompt": "x"}),
            )
        };
        let same = card(
            "/work/outside is on the approve list",
            "/work/outside is on the approve list",
        );
        assert_eq!(
            same.matches("/work/outside is on the approve list").count(),
            1,
            "{same}"
        );
        assert!(!same.contains("held because"), "{same}");
        let differs = card("to save the notes", "`fs.write` is set to ask");
        assert!(
            differs.contains("-# held because `fs.write` is set to ask"),
            "{differs}"
        );
    }

    #[test]
    fn details_name_the_tool_the_rule_the_asker_and_the_id() {
        let req = theseus_protocol::ConfirmRequest {
            correlation_id: "act_0000feed".into(),
            session_id: "ses_00000000harbour".into(),
            tool: "fs.edit".into(),
            input: json!({"path": "a/b.rs"}),
            resource: Some("/work/a/b.rs".into()),
            reason: "fs.edit — approve (enforcement = approve)".into(),
            requested_at_ms: 1_699_999_700_000,
            expires_at_ms: 1_700_000_000_000,
            ..Default::default()
        };
        let t = super::details(&req);
        for part in [
            "Edit a/b.rs",
            "`/work/a/b.rs`",
            "`fs.edit`",
            "enforcement = approve",
            "act_0000feed",
            // An `fs.edit` is a held question, so the Details say how long it
            // has waited, not a deadline it does not have (theseus-lrc3m).
            "**Held since:** <t:1699999700:R> · still waiting",
            "conversation …0harbour",
        ] {
            assert!(t.contains(part), "{part}: {t}");
        }
    }

    /// A call the floor holds says its reply can only decline: a yes in a
    /// reply is refused, so the post never offers one.
    #[test]
    fn a_floor_holds_post_does_not_offer_a_reply_yes() {
        let body = |floor: bool| {
            serde_json::json!({
                "card": {"who": "Theseus", "what": "run `cat x`", "risk": "touches secrets", "yes": "y", "no": "n"},
                "choices": [], "floor": floor, "held": false, "expires_at_ms": 0,
            })
        };
        let held = super::needs_you(&body(true));
        assert!(
            held.contains("a reply can only decline") && !held.contains("reply yes"),
            "{held}"
        );
        assert!(super::needs_you(&body(false)).contains("tap, or reply yes or no"));
    }
}
