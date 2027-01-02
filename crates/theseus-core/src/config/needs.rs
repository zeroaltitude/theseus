//! What a Theseus is set up with, read off its settings (issue 177, build 376). Two things it needs
//! ([`theseus_protocol::setup::NEEDS`]): one that lacks either starts, so that nothing strands it, and answers nothing but what it
//! lacks and the command that mends it ([`Config::lacks`]); a scratch one works with what it has. A change of the settings that
//! would take one away is refused.
//!
//! **Everything else is an addition** ([`theseus_protocol::setup::ADDITIONS`]: web search, Discord). One that the settings do not
//! have, or turn off, is not there, and that is no fault: [`settle`] says so to the rest of the program once, at the start, so that no
//! tool is offered, nothing is waited for and nothing is said of it but a word in health.
//!
//! **It reads the settings and nothing else**: never a key, a file, a variable or the network. A key that does not resolve, or that
//! its maker refuses today, is lacking nothing: Theseus starts, goes on without that part, and says so.

use std::collections::BTreeMap;

use theseus_protocol::setup::{Maker, Need, ADDITIONS, NEEDS};

use crate::Config;

/// One of them that the settings lack.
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

/// Why the settings `cfg` do not have `need`; None where they name its key and nothing turns it off.
pub fn why_not(cfg: &Config, need: &Need) -> Option<String> {
    let name = secret(cfg, need);
    match turned_off(cfg, need) {
        // An older Theseus's `max_mode` reads as `enabled = false` (`on_or_off.rs`), and the file may not say that.
        Some("judge") => Some("[judge] turns it off (enabled = false, or an old max_mode)".into()),
        Some(table) => Some(format!("[{table}] enabled = false turns it off")),
        None if named(&cfg.secrets, name) => None,
        None if cfg.secrets.contains_key(name) => {
            Some(format!("{name} under [secrets] is still a placeholder"))
        }
        None => Some(format!("there is no {name} under [secrets]")),
    }
}

/// What the settings lack of what Theseus needs.
pub fn lacking(cfg: &Config) -> Vec<Lack> {
    (NEEDS.iter())
        .filter_map(|need| why_not(cfg, need).map(|why| Lack { need, why }))
        .collect()
}

/// The additions that are not set up, by name.
pub fn not_added(cfg: &Config) -> Vec<&'static str> {
    let out = ADDITIONS.iter().filter(|a| why_not(cfg, a).is_some());
    out.map(|a| a.name).collect()
}

/// At the start, once: an addition that is not set up is off for the whole program. Discord is set up once its bot knows its person
/// too (`bound`: there is a bindings file).
pub fn settle(cfg: &mut Config, bound: bool) {
    let there = |cfg: &Config, maker| {
        let of = ADDITIONS.iter().find(|a| a.maker == maker);
        of.is_some_and(|a| why_not(cfg, a).is_none())
    };
    cfg.tools.web.search = there(cfg, Maker::Brave);
    cfg.discord.enabled = there(cfg, Maker::Discord) && bound;
    // A secret's form is Discord's: without it no card names it.
    cfg.vault.keep_by_discord &= cfg.discord.enabled;
}

/// `lacks`, a line each, for a person.
pub fn words(lacks: &[Lack]) -> String {
    let line = |l: &Lack| format!("\n  {}, {}: {}", l.need.name, l.need.is, l.why);
    lacks.iter().map(line).collect()
}

/// What a Theseus with the settings `cfg`, from `source`, says instead of an answer, `mend` with it: how it is mended. Nothing where
/// it lacks nothing.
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

    const TWO: &str =
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\njev_api_key = \"env:NOT_SET_ANYWHERE\"\n";
    const ALL: &str = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\nbrave_api_key = \"file:/no/such/file\"\n\
                       jev_api_key = \"env:NOT_SET_ANYWHERE\"\ndiscord_bot_token = \"op://v/b/f\"\n";

    fn cfg(text: &str) -> Config {
        Config::parse(text).unwrap().0
    }

    fn of(text: &str) -> Vec<(&'static str, String)> {
        (lacking(&cfg(text)).into_iter())
            .map(|l| (l.need.name, l.why))
            .collect()
    }

    /// Only the settings' own words count: a file that is gone and a variable that is not set lack nothing.
    #[test]
    fn a_need_is_lacking_by_the_settings_alone() {
        assert_eq!(of(ALL), []);
        assert_eq!(of(TWO), [], "two are enough");
        let none = of("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n");
        let why = "there is no jev_api_key under [secrets]".to_string();
        assert_eq!(none, [("Jev", why)]);
        let still = ALL.replace(
            "env:NOT_SET_ANYWHERE",
            "op://<your vault>/<Jev API key item>/f",
        );
        let why = "jev_api_key under [secrets] is still a placeholder".to_string();
        assert_eq!(of(&still), [("Jev", why)]);
        let off = format!("[discord]\nenabled = false\n\n[judge]\nenabled = false\n\n{ALL}");
        let why = "[judge] turns it off (enabled = false, or an old max_mode)".to_string();
        assert_eq!(of(&off), [("Jev", why)]);
        // A key under a name of the person's own.
        let own =
            "[judge]\nkey_secret = \"mine\"\n\n".to_string() + &ALL.replace("jev_api_key", "mine");
        assert_eq!(of(&own), []);
    }

    /// An addition is there or it is not, said or unsaid, and the whole program hears it once.
    #[test]
    fn an_addition_that_is_not_set_up_is_off_and_no_fault() {
        let settled = |text: &str, bound: bool| {
            let mut c = cfg(text);
            settle(&mut c, bound);
            (c.tools.web.search, c.discord.enabled, not_added(&c))
        };
        assert_eq!(settled(ALL, true), (true, true, vec![]));
        let neither = (false, false, vec!["Web search", "Discord"]);
        assert_eq!(settled(TWO, true), neither);
        let off = format!("[discord]\nenabled = false\n\n{ALL}");
        assert_eq!(settled(&off, true), (true, false, vec!["Discord"]));
        // A bot that does not know its person yet.
        assert_eq!(settled(ALL, false), (true, false, vec!["Discord"]));
    }

    /// A change is held to what it takes away of the two, and to nothing else.
    #[test]
    fn a_change_may_not_take_a_need_away_and_may_take_an_addition() {
        let all = cfg(ALL);
        let off = cfg(&format!("[judge]\nenabled = false\n\n{ALL}"));
        let why = taken_away(&all, &off).unwrap();
        assert!(why.contains("[judge] turns it off"), "{why}");
        assert_eq!(taken_away(&off, &off), None);
        assert_eq!(taken_away(&off, &all), None);
        assert_eq!(taken_away(&all, &cfg(TWO)), None);
    }
}
