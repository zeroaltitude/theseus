//! The self card (theseus-slvl.8): one short paragraph at the end of the
//! tools note that says what Theseus can do in a place beyond its tools: join
//! the voice channel, set wakes, run tasks, look up past conversations, the
//! chat route for the owner's own acts, and where the person sees its work.
//! Facts only, one sentence each, and each only when it holds here.
//!
//! It is built from the config, the catalog and the place's class alone, never
//! from a request, so it is the same bytes for every session of a place class
//! and the cached header does not churn. A change to the config or the
//! bindings is a recompile, as for the tools note.
//!
//! Two of its sentences say something about the place a turn was spoken in,
//! not about the project: the chat route and the voice channel. The header is
//! the same bytes on every surface of a project (the cached prefix is shared),
//! so the header is built without them (`PlaceView::for_header`), and they are
//! told in each turn's tail, after the cached prefix, beside the date and the
//! git state (`told`, `TurnRunner::env_tail`).

use crate::ceiling::PlaceView;
use crate::toolrun::ToolRuntime;

/// The card for a place, empty when the place has nothing to say.
pub fn card(cfg: &crate::Config, tools: &ToolRuntime, place: PlaceView) -> String {
    let offers =
        |name: &str| tools.registry.get(name).is_some() && place.offered(name, &tools.public_roots);
    let mut lines: Vec<String> = Vec::new();
    lines.extend(voice_line(cfg, place));
    if place.class == crate::places::PlaceClass::Private && !cfg.discord.enabled {
        lines.push(
            "You are not on Discord: wherever you would tell them something in direct messages, it is in \
             the conversation Notices instead, in their terminal and on the web page. What has a button there has a \
             `theseus` command here."
                .into(),
        );
    }
    if offers(crate::wake::AT) || offers("task.create") {
        lines.push("You can set a wake to follow up later and run background tasks.".into());
    }
    // Issue 43: a reference the turn cannot place is looked for first; issue 44: by the history tool,
    // the owner's design, before anything else.
    if offers(crate::view::history::HISTORY_TOOL) {
        lines.push(
            "Before asking the person what they meant by something you cannot place, read back \
             through this place's history, or another place's, with context_history."
                .into(),
        );
    }
    // Issue 103: "did I do X?" is answered from the record of tool calls, never conceded from a failed search. Issue 110
    // names the raw search beside it (about 6 tokens): an older exchange's exact command is found there.
    if place.class == crate::places::PlaceClass::Private && offers("look.theseus") {
        lines.push(
            "Asked whether you did something (pushed, ran, sent), read your tool calls before answering: \
             look_theseus ledger, kind tool.notified, or context_history (raw: exact text). Say what they show, found or not; \
             never \"if you say it was me\"."
                .into(),
        );
    }
    if place.class == crate::places::PlaceClass::Private && cfg.web.enabled {
        let host = match cfg.web.bind.contains(':') {
            true => format!("[{}]", cfg.web.bind),
            false => cfg.web.bind.clone(),
        };
        lines.push(format!(
            "The person can see everything you do in the cockpit at http://{host}:{}.",
            cfg.web.port
        ));
    }
    // F5 of the live freeze of 2026-11-13: the owner's acts have a CHAT
    // route, and the card never said so. Asked to untrust a repository from
    // his DM, the model searched the CLI's source, found only the terminal
    // route, and sent him to a shell -- against his standing wish that no
    // owner act need one. The product had the route (`/project trust`, from
    // 2026-11-12) and no way to say it existed.
    //
    // The line names the FAMILY and not a list, because the omission is
    // systematic rather than one command missing: the binding registers
    // twenty-nine slash commands (`theseus-discord/src/runtime/slash.rs`)
    // and this card named exactly one of them, `/join`, as a side effect of
    // the voice line above. Enumerating them here would go stale at the next
    // command and would spend the cached header on a list the person can
    // read from Discord's own menu; naming the family and the two acts a
    // model is most likely to send someone to a terminal for does not.
    //
    // It is LAST on purpose: every place with no chat route keeps the
    // card it had, byte for byte, so the three exact-match card tests and
    // the private-request golden are untouched by this commit.
    //
    // (1.0.7: a live turn's header never had this line or the voice one: the
    // turn's place view carried neither flag. They are now told in the turn's
    // tail (`told`, `env_tail`), since a header that differed by place would
    // break the one prefix every surface shares, and the header is built
    // without them, `PlaceView::for_header`. This card, read by its own tests,
    // still says them for a place that has them.)
    lines.extend(chat_line(place));
    lines.join(" ")
}

/// What the place tells the model of the person's own routes: the sentences
/// that depend on where the turn was spoken, in the order the card puts them,
/// for each turn's tail.
pub fn told(cfg: &crate::Config, place: PlaceView) -> Vec<String> {
    voice_line(cfg, place)
        .into_iter()
        .chain(chat_line(place))
        .collect()
}

fn voice_line(cfg: &crate::Config, place: PlaceView) -> Option<String> {
    (place.voice && cfg.voice.enabled).then(|| {
        "You can join a voice channel the bindings name: the person types /join in a private place to invite you."
            .into()
    })
}

fn chat_line(place: PlaceView) -> Option<String> {
    place.chat.then(|| {
        "The person can act here from chat with slash commands, which Discord lists when they \
         type `/` \u{2014} `/trust` clears the injection label from what this conversation read, and \
         `/project trust <path>` grants or revokes a repository's own instruction files; never send them to a terminal for something a command here does."
            .into()
    })
}
