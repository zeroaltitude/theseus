//! A judgment is on or off (issue 176). A settings file from before could put one in a third place, where it was asked and
//! nobody listened: `shadow`, a `canary` as a ceiling, or a share of its events (`sample`). Such a file loads. It is read
//! here into what each word means now, before the strict parse, and each is told at the start: what was asked and not
//! heard is not asked any more. The judge's day budget carried the same old word in its name, and its amount is taken
//! along whole.

use toml::{Table, Value};

/// The day budget's name before, and now.
const LIMIT_WAS: &str = "shadow_limit_usd_per_day";
const LIMIT: &str = "limit_usd_per_day";

/// The packs that were asked for a share of their events (`sample`).
const SHARED: [&str; 9] = [
    "classify",
    "route",
    "effort",
    "work",
    "split",
    "directive",
    "onto",
    "security",
    "rerank",
];

/// Reads the old words in `doc` as what they mean now; what the start says of each.
pub fn read(doc: &mut Table) -> Vec<String> {
    let mut told = Vec::new();
    if let Some(judge) = doc.get_mut("judge").and_then(Value::as_table_mut) {
        limit(judge, &mut told);
        ceiling(judge, &mut told);
        if let Some(packs) = judge.get_mut("packs").and_then(Value::as_table_mut) {
            for (name, line) in packs.iter_mut() {
                if let Some(line) = line.as_table_mut() {
                    pack(name, line, &mut told);
                }
            }
        }
    }
    let threads = doc.get_mut("threads").and_then(Value::as_table_mut);
    if let Some(e) = threads.and_then(|t| t.get_mut("persona_engage")) {
        if e.as_str() == Some("shadow") {
            *e = "off".into();
            told.push(
                "threads.persona_engage = \"shadow\" reads as \"off\" now: which persona you mean is not asked, and \
                 naming one still works. \"act\" lets Jev choose; write one of the two"
                    .into(),
            );
        }
    }
    told
}

fn limit(judge: &mut Table, told: &mut Vec<String>) {
    let Some(was) = judge.remove(LIMIT_WAS) else {
        return;
    };
    let both = judge.contains_key(LIMIT);
    told.push(match both {
        true => format!(
            "judge.{LIMIT_WAS} is the old name of judge.{LIMIT}, which is set too and stands: remove the old one"
        ),
        false => format!(
            "judge.{LIMIT_WAS} is called judge.{LIMIT} now: it is the judge's whole budget for a day. The amount \
             stands; write the new name"
        ),
    });
    judge.entry(LIMIT).or_insert(was);
}

/// `max_mode` was a ceiling on every judgment. Any but `live` left none that counted.
fn ceiling(judge: &mut Table, told: &mut Vec<String>) {
    let Some(was) = judge.remove("max_mode") else {
        return;
    };
    if was.as_str() == Some("live") {
        told.push(
            "judge.max_mode is retired: a judgment is on or off. \"live\" changed nothing; remove it"
                .into(),
        );
        return;
    }
    judge.insert("enabled".into(), false.into());
    told.push(format!(
        "judge.max_mode = {was} reads as judge.enabled = false now: no judgment counted under it, so none is asked. \
         Theseus needs them: remove max_mode. Only a scratch one may do without, and says enabled = false"
    ));
}

fn pack(name: &str, line: &mut Table, told: &mut Vec<String>) {
    let rung = line.get("rung").and_then(Value::as_str);
    if let Some(was @ ("shadow" | "canary")) = rung {
        told.push(format!(
            "judge.packs.{name:?}.rung = {was:?} reads as \"off\" now: a judgment is on or off, and this one is not \
             asked any more. Write \"off\", or remove the line to have it on"
        ));
        line.insert("rung".into(), "off".into());
    }
    let Some(share) = line.remove("sample") else {
        return;
    };
    // None of its events: never asked, where the share was read. The other packs were asked whatever it said.
    let none = share.as_float() == Some(0.0) || share.as_integer() == Some(0);
    let off = none && SHARED.contains(&name.split('.').next().unwrap_or(name));
    if off {
        line.insert("rung".into(), "off".into());
    }
    told.push(format!(
        "judge.packs.{name:?}.sample is retired: {}",
        match off {
            true => "0 reads as rung = \"off\" now. Write that, and remove it",
            false => "a judgment that is on is asked every time, not for a share of its events. Remove it",
        }
    ));
}

/// What became of the setting `path`, for a reader who asks for it by the old name; none for any other.
pub fn became(path: &[String]) -> Option<String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    match path[..] {
        ["judge", LIMIT_WAS] => Some(format!(
            "is called `[judge] {LIMIT}` now, and the amount stands"
        )),
        ["judge", "max_mode"] => Some(
            "is retired: a judgment is on or off (`[judge] enabled`, or a pack's `rung`)".into(),
        ),
        ["judge", "packs", _, "sample"] => {
            Some("is retired: a judgment that is on is asked every time".into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{PackMode, PersonaEngage};
    use crate::Config;

    const BASE: &str =
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\njev_api_key = \"env:PATH\"\n\n";

    fn load(text: &str) -> (Config, Vec<String>) {
        Config::parse(&format!("{BASE}{text}")).unwrap()
    }

    /// The old name of the day budget: the file loads, the amount is the same, and the start says the new name once.
    #[test]
    fn the_day_budgets_old_name_loads_with_its_amount() {
        let (cfg, told) = load("[judge]\nshadow_limit_usd_per_day = 20.0\n");
        assert_eq!(cfg.judge.limit_usd_per_day, 20.0);
        let said: Vec<_> = told.iter().filter(|w| w.contains("limit_usd")).collect();
        assert_eq!(said.len(), 1, "{told:?}");
        assert!(
            said[0].contains("judge.limit_usd_per_day") && said[0].contains("The amount stands")
        );
        // The new name says nothing, and wins where both are there.
        let (cfg, told) = load("[judge]\nlimit_usd_per_day = 3\nshadow_limit_usd_per_day = 20.0\n");
        assert_eq!(cfg.judge.limit_usd_per_day, 3.0);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(load("[judge]\nlimit_usd_per_day = 3\n").1.is_empty());
    }

    /// Each word that meant "ask, and do not listen" reads as off, and is told; on stays on.
    #[test]
    fn what_was_asked_and_not_heard_is_off() {
        let pack = crate::judge::LOOP_PACK;
        for (text, says) in [
            ("[judge]\nmax_mode = \"shadow\"\n", "judge.enabled = false"),
            ("[judge]\nmax_mode = \"off\"\n", "judge.enabled = false"),
        ] {
            let (cfg, told) = load(text);
            assert!(!cfg.judge.enabled, "{text}");
            assert!(told.len() == 1 && told[0].contains(says), "{told:?}");
        }
        for line in ["rung = \"shadow\"", "rung = \"canary\""] {
            let (cfg, told) = load(&format!("[judge.packs.{pack:?}]\n{line}\n"));
            assert_eq!(
                cfg.judge.mode_of(pack, PackMode::Live),
                PackMode::Off,
                "{line}"
            );
            assert_eq!(told.len(), 1, "{line}: {told:?}");
            assert!(
                told[0].contains(pack) && told[0].contains("off"),
                "{told:?}"
            );
        }
        for (share, on) in [
            ("0", PackMode::Off),
            ("0.0", PackMode::Off),
            ("0.1", PackMode::Live),
        ] {
            let classify = crate::judge::inbound::CLASSIFY_PACK;
            let (cfg, told) = load(&format!("[judge.packs.{classify:?}]\nsample = {share}\n"));
            assert_eq!(cfg.judge.mode_of(classify, PackMode::Live), on, "{share}");
            assert!(
                told.len() == 1 && told[0].contains("sample is retired"),
                "{told:?}"
            );
        }
        for on in [
            "[judge]\nmax_mode = \"live\"\n".to_string(),
            format!("[judge.packs.{pack:?}]\nsample = 0.5\n"),
            format!("[judge.packs.{pack:?}]\nsample = 0\n"),
            format!("[judge.packs.{pack:?}]\nrung = \"live\"\n"),
        ] {
            let (cfg, _) = load(&on);
            assert_eq!(
                cfg.judge.mode_of(pack, PackMode::Live),
                PackMode::Live,
                "{on}"
            );
        }
        // The undo guard was asked whatever a share said, so it stays on.
        let undo = crate::config::UNDO_PACK;
        let (cfg, _) = load(&format!("[judge.packs.{undo:?}]\nsample = 0\n"));
        assert_eq!(cfg.judge.mode_of(undo, PackMode::Live), PackMode::Live);
        let (cfg, told) = load("[threads]\npersona_engage = \"shadow\"\n");
        assert_eq!(cfg.threads.persona_engage, PersonaEngage::Off);
        assert!(
            told.len() == 1 && told[0].contains("persona_engage"),
            "{told:?}"
        );
    }

    /// No setting names a third position, and none is written back.
    #[test]
    fn no_setting_writes_the_old_words() {
        let (cfg, _) = load(
            "[judge]\nmax_mode = \"live\"\nshadow_limit_usd_per_day = 2.0\n[judge.packs.\"loop.v3\"]\nrung = \"shadow\"\n",
        );
        let written = toml::to_string(&cfg).unwrap();
        for gone in ["shadow", "canary", "max_mode", "sample"] {
            assert!(!written.contains(gone), "{gone}: {written}");
        }
        assert!(Config::parse(Config::EXAMPLE_TOML).unwrap().1.is_empty());
    }
}
