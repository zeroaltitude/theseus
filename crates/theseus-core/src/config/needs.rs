//! Which of the four things Theseus needs ([`theseus_protocol::setup::NEEDS`]) the settings lack (issue 177). A Theseus that
//! lacks one starts, so that nothing strands it, and answers nothing but what it lacks and the command that mends it
//! ([`Config::lacks`]); a scratch one works with what it has. A change of the settings that would take one away is refused.
//!
//! **It reads the settings and nothing else**: never a key, a file, a variable or the network. A key that does not resolve, or that
//! its maker refuses today, is lacking nothing: Theseus starts, goes on without that part, and says so.

use std::collections::BTreeMap;

use theseus_protocol::setup::{Maker, Need, NEEDS};

use crate::Config;

/// One of the four that the settings lack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lack {
    pub need: &'static Need,
    pub why: String,
}

/// Whether `[secrets]` names a place for the secret `name`: not where the template's own words for one still stand.
pub fn named(secrets: &BTreeMap<String, String>, name: &str) -> bool {
    secrets.get(name).is_some_and(|r| !placeholder(r))
}

/// Whether `reference` is still the template's `op://<your vault>/...`.
pub fn placeholder(reference: &str) -> bool {
    reference.is_empty() || reference.contains(['<', '>'])
}

/// The `[secrets]` entry `need`'s key is under.
pub fn secret<'c>(cfg: &'c Config, need: &Need) -> &'c str {
    match need.maker {
        Maker::Anthropic => &cfg.all_providers()["anthropic"].api_key_secret,
        Maker::Brave => &cfg.tools.web.search_key_secret,
        Maker::TypeSafe => &cfg.judge.key_secret,
        Maker::Discord => &cfg.discord.token_secret,
    }
}

/// The setting that turns `need` off, where it does.
pub fn turned_off(cfg: &Config, need: &Need) -> Option<&'static str> {
    match need.maker {
        Maker::TypeSafe if !cfg.judge.wanted => Some("judge"),
        Maker::Discord if !cfg.discord.enabled => Some("discord"),
        _ => None,
    }
}

/// What the settings lack of the four, in their order.
pub fn lacking(cfg: &Config) -> Vec<Lack> {
    let why = |need: &Need| match (turned_off(cfg, need), secret(cfg, need)) {
        // An older Theseus's `max_mode` reads as `enabled = false` (`on_or_off.rs`), and the file may not say that.
        (Some("judge"), _) => {
            Some("[judge] turns it off (enabled = false, or an old max_mode)".into())
        }
        (Some(table), _) => Some(format!("[{table}] enabled = false turns it off")),
        (_, name) if named(&cfg.secrets, name) => None,
        (_, name) if cfg.secrets.contains_key(name) => {
            Some(format!("{name} under [secrets] is still a placeholder"))
        }
        (_, name) => Some(format!("there is no {name} under [secrets]")),
    };
    (NEEDS.iter())
        .filter_map(|need| why(need).map(|why| Lack { need, why }))
        .collect()
}

/// `lacks`, a line each, for a person.
pub fn words(lacks: &[Lack]) -> String {
    let line = |l: &Lack| format!("\n  {}, {}: {}", l.need.name, l.need.is, l.why);
    lacks.iter().map(line).collect()
}

/// What a Theseus with the settings `cfg`, from `source`, says instead of an answer, `mend` with it: how it is mended. Nothing where
/// it has all four.
pub fn refusal(cfg: &Config, source: &str, mend: &str) -> Option<String> {
    let lacks = lacking(cfg);
    (!lacks.is_empty()).then(|| {
        format!(
            "Theseus is not set up: it needs {} things from you, and its settings ({source}) lack {}.{}\n{mend}\nThen start it again: \
             systemctl --user restart theseusd",
            NEEDS.len(),
            lacks.len(),
            words(&lacks)
        )
    })
}

/// Why `next` may not take the place of `now`: it lacks what those have.
pub fn taken_away(now: &Config, next: &Config) -> Option<String> {
    let had = lacking(now);
    let gone: Vec<Lack> = (lacking(next).into_iter())
        .filter(|l| !had.iter().any(|h| h.need == l.need))
        .collect();
    (!gone.is_empty()).then(|| {
        format!(
            "Theseus needs what that takes away, and would answer nothing without it:{}",
            words(&gone)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\nbrave_api_key = \"file:/no/such/file\"\n\
                       jev_api_key = \"env:NOT_SET_ANYWHERE\"\ndiscord_bot_token = \"op://v/b/f\"\n";

    fn of(text: &str) -> Vec<(&'static str, String)> {
        let (cfg, _) = Config::parse(text).unwrap();
        (lacking(&cfg).into_iter())
            .map(|l| (l.need.name, l.why))
            .collect()
    }

    /// Only the settings' own words count: a file that is gone and a variable that is not set lack nothing.
    #[test]
    fn a_need_is_lacking_by_the_settings_alone() {
        assert_eq!(of(ALL), []);
        let none = of("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n");
        let names: Vec<_> = none.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["Web search", "Jev", "Discord"]);
        assert_eq!(none[1].1, "there is no jev_api_key under [secrets]");
        let still = ALL.replace(
            "env:NOT_SET_ANYWHERE",
            "op://<your vault>/<Jev API key item>/f",
        );
        assert_eq!(
            of(&still),
            [(
                "Jev",
                "jev_api_key under [secrets] is still a placeholder".into()
            )]
        );
        let off = format!("[discord]\nenabled = false\n\n[judge]\nenabled = false\n\n{ALL}");
        assert_eq!(
            of(&off),
            [
                (
                    "Jev",
                    "[judge] turns it off (enabled = false, or an old max_mode)".into()
                ),
                ("Discord", "[discord] enabled = false turns it off".into())
            ]
        );
        // A key under a name of the person's own.
        let own =
            "[judge]\nkey_secret = \"mine\"\n\n".to_string() + &ALL.replace("jev_api_key", "mine");
        assert_eq!(of(&own), []);
    }

    /// A change is held to what it takes away: one that lacks what the settings lacked already is not refused for it.
    #[test]
    fn a_change_may_not_take_one_away() {
        let cfg = |t: &str| Config::parse(t).unwrap().0;
        let all = cfg(ALL);
        let off = cfg(&format!("[judge]\nenabled = false\n\n{ALL}"));
        let why = taken_away(&all, &off).unwrap();
        assert!(why.contains("[judge] enabled = false"), "{why}");
        assert_eq!(taken_away(&off, &off), None);
        assert_eq!(taken_away(&off, &all), None);
    }
}
