//! The settings keys the cut retired (issue 44): the old way of building a
//! request is gone, and with it every key that tuned it. A settings file that
//! still names one must LOAD, because the sections that held them reject an
//! unknown key and a live daemon would otherwise not start. So each key in
//! [`RETIRED`] is taken out of the document before the strict parse, one
//! warning line names it and says why it is gone, and the start keeps the
//! list (`Config::ignored_keys`) for `theseus health` to show.
//!
//! This is the one table of them, kept whole whether or not the code that
//! read a key is deleted yet: while it is not, that code sees its default.
//! An unknown key that is NOT here still fails the load, as it always did.
//! (`renamed.rs`'s `RETIRED` is the other kind: names that fail the load on
//! purpose, with the new name.)

/// Every section's `*` (`profiles.*`, `lsp.servers.*`): the key in each table under it.
const EACH: &str = "*";

/// One retired key: its section, dotted when it is nested (`policy.tools`;
/// `profiles.*` for each profile; empty for the top level), its name, and one
/// sentence of what replaced it or why it is gone.
pub struct Retired {
    pub section: &'static str,
    pub key: &'static str,
    pub why: &'static str,
}

const VIEW: &str = "every request is built by the view now, so there is nothing to choose";
const KEPT: &str =
    "the kept copy of each conversation's request is gone: the view builds every turn's \
                    request afresh";
const LEDGER: &str = "the exchange ledger is what the view reads, so it can no longer be switched \
                      off";
const SUMMARY: &str = "compaction and its summary call are gone: a turn that outgrows the window \
                       makes room itself, or fails plainly";
const WARM: &str = "nothing is kept warm between turns any more";
const WAIT: &str = "nothing is kept warm during a wait any more (2026-11-22): no saved request is \
                    sent again";
const STUB: &str = "attachments are no longer replaced by stubs: there is no cold rewrite of a \
                    conversation any more";
const EXPERIMENT: &str =
    "the arm-assignment rows that named the experiment are no longer written: every \
                          conversation runs the one arm";
const CAP: &str =
    "recall no longer pauses at a cap on a conversation's notes: each request lays recall \
                   afresh, within the view's own budget for it";
const COLD: &str = "a thread is no longer resumed cold from a cut transcript: the view reads its \
                    conversation's exchanges";
const PREFIX: &str = "the prefix library is gone (2026-11-22): each request's system sections are \
                      rendered afresh by the view, with the same content, and no saved header is reused";
const THREADS: &str = "threads are no longer containers (2026-11-22): a thread's own recall, its \
                       growth, its home's size and its seals are gone";
const MAX_LIVE: &str =
    "threads are no longer containers (2026-11-22): nothing counts live threads, so \
                        there is no bound to set";
const EFFORT_FIXED: &str =
    "nothing reads it since the effort bounds and their clamp went: a profile's \
                            effort is what it sets, or what the route pack answers";
const STORE_ENGINE: &str =
    "redb is the only index engine behind the WAL, so there is nothing to choose";
const INERT: &str = "nothing read it any more: the link offer, the Discord thread mirror and the \
                     place tail's half-life went with threads as containers";
const LOOK_BACK: &str =
    "the history tool, context.history, is the one way to look back (issue 46): it \
                         reads every place, by words, a thing or a place, so this tool is gone";
const NARRATIVE: &str = "the narrative always runs and the web UI always shows its tab (issue 46)";
const VOICE: &str =
    "a call's timings are the code's, and Flux ends a turn by its own defaults (issue 46)";
const DISCORD: &str =
    "fixed at what it did by default: replies edited every 1.2 s, no embed per notified call, \
                       the status line and the bot's own emojis on (issue 46)";
const STEER: &str =
    "a message sent while a turn runs always joins that turn at its next loop (issue 46)";
const LOOP: &str = "Theseus no longer works on himself by a way of his own (build 326): what he finds is a task like any other, and \
                    `[landing]` says where finished work on him goes";
const BACKFILL: &str = "judging recorded history is the owner's own press each run (issue 125): the \
                        judge_backfill tool's card, or `theseus judge backfill` from his own terminal, so \
                        there is no standing consent to set";
const NOTES: &str = "importing agent notes is the owner's own act each time (issue 127): `theseus import \
                     notes DIR` previews a directory and `--write` writes it from his own terminal, or the \
                     import_notes tool's card on his press; a folder to read every night is named in \
                     `[import.notes.folders]`";
const LSP: &str = "a language server is a service of the machine's that Theseus connects to, and never starts, \
                   stops or caps (issue 143, docs/lsp-service.md): how it runs is the service's own file's to say";
const TOPICS: &str = "Theseus no longer suggests topics for a conversation (issue 176), so there is no topic to keep \
                      from being suggested";
const DIGEST: &str =
    "the place digest is gone (2026-11-22): no turn waits on Jev's scope answer, and \
                      no request carries a digest of the other threads";

const REPLAY: &str = "past turns are no longer replayed at night on cheaper models (issue 176): nothing acted on what it \
                      found. `theseus model replay` still sends one past turn to another model when you ask";

const INJECTION: &str = "no label stops a conversation any more (build 316): one that reads like an attempt to steer Theseus is \
                         told once, by the item it came in, and nothing is refused for it";
const STANDING: &str = "standing records are retired (build 315): a rule for every conversation is a line of your own \
                        instruction file, the AGENTS.md in Theseus's state directory; ask Theseus to add it";
const STALE: &str = "the owner card no longer asks whether a standing record still holds: those records are retired \
                     (build 315)";

/// The whole list (the map of the cut, §6 step 8), less the one key something that stays still reads:
/// `[cache] keep_warm_min_tokens` (the sticky effort rule), a live setting. The thread keys whose readers
/// went on 2026-11-22 are here too, and `[cache] keep_warm_every_minutes`, whose one reader (the read
/// during a wait) went that day. So are the prefix library's (`[prefix]`), gone the same day.
pub const RETIRED: &[Retired] = &[
    r("context", "assembly", VIEW),
    r("ontology", "not_topics", TOPICS),
    r("memory", "session_recall_cap_tokens", CAP),
    r("memory", "experiment", EXPERIMENT),
    r("context", "kept_mb", KEPT),
    r("context", "ledger", LEDGER),
    r("memory", "summary_profile", SUMMARY),
    r("cache", "keep_warm_hours", WARM),
    r("cache", "keep_warm_every_minutes", WAIT),
    r("cache", "threads_keep_warm_hours", WARM),
    r("cache", "stub_min_tokens", STUB),
    r("cache", "stub_after_turns", STUB),
    r("profiles.*", "keep_warm_hours", WARM),
    // Their older names (they were `config/renamed.rs` rows): retired with them, not asked to be renamed.
    r("model", "keep_warm_hours", WARM),
    r("cache", "keep_warm_minutes", WAIT),
    r("threads", "enabled", THREADS),
    r("threads", "keep_warm_hours", WARM),
    r("threads", "working_tokens", COLD),
    r("threads", "working_percent", COLD),
    r("threads", "cross_recall_penalty", THREADS),
    r("threads", "cross_recall_bar", THREADS),
    r("threads", "cross_recall_beats_own", THREADS),
    r("threads", "cross_recall_needs_entity", THREADS),
    r("threads", "base_distance", THREADS),
    r("threads", "own_top_admissible", THREADS),
    r("threads", "cross_recall_judge", THREADS),
    r("threads", "cross_recall_judge_k", THREADS),
    r("threads", "working_set_grows", THREADS),
    r("threads", "bench_clock", THREADS),
    r("threads", "resume_keep_turns", THREADS),
    r("threads", "home_warn_percent", THREADS),
    r("threads", "seal_recommend", THREADS),
    // XD3: inert keys, with the readers that went (the link offer, the Discord thread mirror, the place tail).
    r("threads", "link_proposals", INERT),
    r("threads", "discord_channel", INERT),
    r("threads", "sticky_half_life_secs", INERT),
    r("prefix", "enabled", PREFIX),
    r("prefix", "max_bytes", PREFIX),
    r("prefix", "act", PREFIX),
    r("prefix", "confirm", PREFIX),
    r("prefix", "candidates", PREFIX),
    // Settings nothing read any more (2026-11-22): a thread bound that went with D1, a clamp that went with
    // the effort bounds, an engine with one choice.
    r("threads", "max_live", MAX_LIVE),
    r("profiles.*", "effort_fixed", EFFORT_FIXED),
    r("server", "store_engine", STORE_ENGINE),
    // A posture set for a tool that is gone (issue 46).
    r("policy.tools", "thread.read", LOOK_BACK),
    r("policy.tools", "channel.read", LOOK_BACK),
    r("policy.tools", "memory.lookup", LOOK_BACK),
    r("threads", "place_digest", DIGEST),
    r("threads", "place_digest_line_chars", DIGEST),
    r("threads", "route_wait_ms", DIGEST),
    // Settings nobody set, fixed at what they do today (issue 46).
    r("", "narrative", NARRATIVE),
    r("voice", "judge_ms", VOICE),
    r("voice", "pause_ms", VOICE),
    r("voice", "lead_in_ms", VOICE),
    r("voice", "gap_lead_in_ms", VOICE),
    r("voice", "merge_ms", VOICE),
    r("voice", "eot_threshold", VOICE),
    r("voice", "eager_eot_threshold", VOICE),
    r("voice", "eot_timeout_ms", VOICE),
    r("discord", "edit_interval_ms", DISCORD),
    r("discord", "notice_embeds", DISCORD),
    r("discord", "status_line", DISCORD),
    r("discord", "app_emojis", DISCORD),
    r("kernel", "steer_queued", STEER),
    // The loop that Theseus changed himself by (build 326): its sections whole, and the postures of its tools.
    r("", "self", LOOP),
    r("", "self_issues", LOOP),
    r("", "self_fix", LOOP),
    r("", "contribute", LOOP),
    r("policy.tools", "self.propose_change", LOOP),
    r("policy.tools", "self.evidence", LOOP),
    r("policy.tools", "self.hand_in", LOOP),
    r("policy.tools", "self.resume", LOOP),
    r("policy.tools", "self.retry", LOOP),
    // The standing consent to a backfill (issue 125): each run is the owner's press now.
    r("judge", "backfill_consent", BACKFILL),
    // The agent-notes import's switches (issue 127): each import is the owner's own act now.
    r("import.notes", "enabled", NOTES),
    r("import.notes", "keep_run_state", NOTES),
    // The language servers Theseus ran itself (issue 143): their start, stop, caps, memory and confinement.
    r("lsp", "idle_stop_mins", LSP),
    r("lsp", "cold_timeout_secs", LSP),
    r("lsp", "max_servers", LSP),
    r("lsp", "max_light_servers", LSP),
    r("lsp", "memory_mb", LSP),
    r("lsp", "min_available_mb", LSP),
    r("lsp", "self_builds", LSP),
    r("lsp", "self_light", LSP),
    r("lsp", "self_during_compile", LSP),
    r("lsp", "warm", LSP),
    r("lsp.servers.*", "command", LSP),
    r("lsp.servers.*", "roots", LSP),
    r("lsp.servers.*", "settings", LSP),
    r("lsp.servers.*", "enabled", LSP),
    r("lsp.servers.*", "start_on_edit", LSP),
    r("lsp.servers.*", "heavy", LSP),
    // The nightly replay of past turns on cheaper models, and the label a judged match became (issue 176).
    r("route_bench", "replay_day_usd", REPLAY),
    r("route_bench", "whole_label_bar", REPLAY),
    // The standing records, and the owner card's questions about them (build 315).
    r("standing", "capture", STANDING),
    r("card", "stale_per_night", STALE),
    // What a label on a conversation did to its calls (build 316).
    r("content_based_security", "injection", INJECTION),
];

const fn r(section: &'static str, key: &'static str, why: &'static str) -> Retired {
    Retired { section, key, why }
}

/// A key this start found and ignored: its dotted name and why it is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignored {
    pub name: String,
    pub why: &'static str,
}

/// Take every retired key out of `doc`, and say which were there, in the
/// table's order (each profile's by its name).
pub fn strip(doc: &mut toml::Table) -> Vec<Ignored> {
    let mut out = Vec::new();
    for k in RETIRED {
        let (head, each) = match k.section.rsplit_once('.') {
            Some((head, EACH)) => (head, true),
            _ => (k.section, false),
        };
        let Some(section) = table_at(doc, head) else {
            continue;
        };
        if !each {
            if section.remove(k.key).is_some() {
                out.push(ignored(k.section, k.key, k.why));
            }
            continue;
        }
        for (name, t) in section.iter_mut() {
            let Some(t) = t.as_table_mut() else { continue };
            if t.remove(k.key).is_some() {
                out.push(ignored(&format!("{head}.{name}"), k.key, k.why));
            }
        }
    }
    unlist(doc, &mut out);
    out
}

/// Take the names of tools that are gone out of each profile's own list of tools too, where one that is no tool is an error.
fn unlist(doc: &mut toml::Table, out: &mut Vec<Ignored>) {
    let Some(profiles) = table_at(doc, "profiles") else {
        return;
    };
    for (name, p) in profiles.iter_mut() {
        let Some(tools) = p.get_mut("tools").and_then(toml::Value::as_array_mut) else {
            continue;
        };
        for k in RETIRED.iter().filter(|k| k.section == "policy.tools") {
            let all = tools.len();
            tools.retain(|t| t.as_str() != Some(k.key));
            if tools.len() < all {
                out.push(ignored(&format!("profiles.{name}.tools"), k.key, k.why));
            }
        }
    }
}

/// The table at the dotted `path` of `doc` (`policy.tools`), when each step is one; `doc` itself for an empty
/// path.
fn table_at<'a>(doc: &'a mut toml::Table, path: &str) -> Option<&'a mut toml::Table> {
    path.split('.')
        .filter(|step| !step.is_empty())
        .try_fold(doc, |t, step| t.get_mut(step)?.as_table_mut())
}

fn ignored(section: &str, key: &str, why: &'static str) -> Ignored {
    let name = match section {
        "" => key.to_string(),
        s => format!("{s}.{key}"),
    };
    Ignored { name, why }
}

/// The start's warning for one: what it was, that it does nothing now, why.
pub fn warning(i: &Ignored) -> String {
    format!(
        "{} is retired: {}. It is read and ignored; remove it",
        i.name, i.why
    )
}

/// The start's warnings for every key it ignored, in order, then for every old word it read as another.
pub fn warnings(cfg: &super::Config) -> Vec<String> {
    let mut said: Vec<String> = cfg.ignored_keys.iter().map(warning).collect();
    said.extend(cfg.reworded.iter().cloned());
    said
}

#[cfg(test)]
#[path = "tests_retired_keys.rs"]
mod tests;
