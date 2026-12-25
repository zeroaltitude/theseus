//! A fresh install's defaults (theseus-is8t): recall on, live on `baseline`,
//! and the judge on.

use super::*;

/// A config of `[secrets]` with the model's key, `extra` lines of its own,
/// then `rest`.
fn text(extra: &str, rest: &str) -> String {
    format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n{extra}\n{rest}\n")
}

fn parse(extra: &str, rest: &str) -> Result<Config> {
    Ok(Config::parse(&text(extra, rest))?.0)
}

/// An `env:` reference whose variable is set in every test process, and one
/// that is set in none.
const SET: &str = "jev_api_key = \"env:PATH\"";
const UNSET: &str = "jev_api_key = \"env:THESEUS_TEST_NO_SUCH_VARIABLE_IS8T\"";

/// A config that says nothing of `[memory]` recalls live on `baseline`, and
/// one that says `mode` keeps its own.
#[test]
fn a_config_with_nothing_in_memory_recalls_live_on_baseline() {
    let cfg = parse("", "").unwrap();
    assert_eq!(cfg.memory.mode, MemoryMode::Live);
    assert_eq!(cfg.memory.arm, memory::MemoryArm::Baseline);
    assert!(cfg.memory.on() && cfg.memory.is_default());
    let a = cfg.memory.assign("ses_any").unwrap();
    assert_eq!((a.arm, a.live), (memory::MemoryArm::Baseline, true));
    for (word, mode) in [
        ("off", MemoryMode::Off),
        ("shadow", MemoryMode::Live),
        ("canary", MemoryMode::Live),
        ("live", MemoryMode::Live),
    ] {
        let cfg = parse("", &format!("[memory]\nmode = \"{word}\"")).unwrap();
        assert_eq!(cfg.memory.mode, mode, "{word}");
    }
    assert!(parse("", "[memory]\nmode = \"off\"")
        .unwrap()
        .memory
        .assign("ses_any")
        .is_none());
}

/// The judge is on where its key is named, whether or not the key resolves (issue 177): one that does not is said by health, and
/// comes back by itself. Off is a scratch Theseus's: without a key, or with `enabled = false`.
#[test]
fn the_judge_is_on_where_its_key_is_named() {
    for named in [
        SET,
        UNSET,
        "jev_api_key = \"op://v/jev/key\"",
        "jev_api_key = \"file:/no/such/file\"",
    ] {
        assert!(parse(named, "").unwrap().judge.enabled, "{named}");
    }
    let still = "jev_api_key = \"op://<your vault>/<Jev API key item>/notesPlain\"";
    for (extra, rest) in [
        ("", ""),
        (still, ""),
        (SET, "[judge]\nenabled = false"),
        ("", "[judge]\nenabled = true"),
    ] {
        assert!(!parse(extra, rest).unwrap().judge.enabled, "{extra} {rest}");
    }
    // A key under another name: the entry `key_secret` names decides.
    let named = parse("other = \"env:PATH\"", "[judge]\nkey_secret = \"other\"")
        .unwrap()
        .judge;
    assert!(named.enabled);
}

/// The packs keep their own modes: with the judge on, routing and
/// rerank act, and a pack with no line of its own is in shadow until the
/// ladder says otherwise; a ceiling lowers all of them.
#[test]
fn an_auto_judge_keeps_each_packs_own_mode() {
    let j = parse(SET, "").unwrap().judge;
    let live = PackMode::Live;
    for pack in ["route.v3", "rerank.v1"] {
        assert_eq!(j.mode_of(pack, live), live, "{pack}");
    }
    assert_eq!(j.mode_of("loop.v3", PackMode::Shadow), PackMode::Shadow);
    let off = parse("", "").unwrap().judge;
    assert_eq!(off.mode_of("route.v3", live), PackMode::Off);
}

/// A config that says nothing stays sparse: the note a fresh install writes
/// holds no `enabled` line and no `[memory]`, and a deliberate `false`
/// stays in the note.
#[test]
fn the_sparse_config_stays_sparse() {
    let note = sparse_note(&text(SET, "")).unwrap();
    assert!(
        !note.contains("[judge]") && !note.contains("[memory]"),
        "{note}"
    );
    let note = sparse_note(&text(SET, "[judge]\nenabled = false")).unwrap();
    assert!(note.contains("enabled = false"), "{note}");
    // `true` is the default, and goes.
    let note = sparse_note(&text(SET, "[judge]\nenabled = true")).unwrap();
    assert!(!note.contains("[judge]"), "{note}");
    // A memory mode of the operator's own is kept, and the default's goes.
    let note = sparse_note(&text("", "[memory]\nmode = \"off\"")).unwrap();
    assert!(note.contains("mode = \"off\""), "{note}");
    let note = sparse_note(&text("", "[memory]\nmode = \"live\"")).unwrap();
    assert!(!note.contains("[memory]"), "{note}");
    // The template cut is sparse in these two tables as well.
    let cut = sparse_note(Config::EXAMPLE_TOML).unwrap();
    assert!(
        !cut.contains("[memory]") && !cut.contains("[judge]"),
        "{cut}"
    );
}
