//! The announcement place, bound from chat (theseus-nuqut; the owner's standing
//! principle S17-D7: what he binds, he binds by talking). A child of `guilds`,
//! which holds the places' bits.
//!
//! - `notify here` in a private place makes it the announcement place: the
//!   operator lane writes the announcements (`theseus_core::outbox::announces`)
//!   there instead of to his DM, and everything that needs him keeps the DM.
//! - `notify off` gives the announcements back to the DM.
//! - `notify where` says where they go and nothing else.
//!
//! What it writes is one META key, `discord.notify_place`, holding the
//! channel: the binding's own state, as `discord.task_home` and
//! `discord.bound.<place>` are, so a restart binds the same place again and no
//! session, turn or ledger row is involved. It takes precedence over the
//! bindings file's `notify = true`, because it is the later word.
//!
//! **Who may say it** is `self_word`'s gate exactly: the place rule must call
//! this place private, and the message's author must be one the bindings file
//! lets drive it (`Routes::resolve`, before `control` is ever reached). It
//! never names a place the file does not bind, and it moves announcements
//! alone: nothing that waits on the owner can land anywhere but his DM,
//! whatever is bound here. A place said here that the daemon no longer binds
//! (a server move left it behind) is passed over, never written to, and the
//! next choice takes the announcements (`Shared::announcement_place`, issue
//! 122): the file's `notify = true`, then the channel made for them.

use theseus_protocol::PlaceClass;

use super::super::{Control, Place, Shared};

/// The META key: the channel the owner bound from chat, as a string, or
/// empty for "the DM, as before".
pub(super) const KEY: &str = "discord.notify_place";

/// What the owner said about the announcement place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Said {
    /// `notify here`: this place takes the announcements.
    Here,
    /// `notify off`: the owner's DM takes them again.
    Off,
    /// `notify where`: say where they go.
    Where,
}

/// The answer in a place the place rule does not call private.
const PRIVATE: &str = "Where the announcements go is yours alone.";

/// Which word `text` is: exactly `notify here`, `notify off` or
/// `notify where`, any case. Anything else is an ordinary message, so a
/// sentence that merely begins with the word runs as a turn, as before.
pub(crate) fn words(text: &str) -> Option<Control> {
    let mut w = text.split_whitespace();
    let (a, b) = (w.next()?, w.next()?);
    if w.next().is_some() || !a.eq_ignore_ascii_case("notify") {
        return None;
    }
    let said = match b.to_ascii_lowercase().as_str() {
        "here" => Said::Here,
        "off" => Said::Off,
        "where" => Said::Where,
        _ => return None,
    };
    Some(Control::NotifyPlace(said))
}

impl Shared {
    /// The announcement place the owner bound from chat, by its channel: the
    /// META key, when it holds a channel. None gives the bindings file's
    /// `notify = true` channel its say, and with neither the announcements
    /// keep the owner's DM, which is what a daemon that has bound none
    /// writes.
    pub(crate) fn notify_said(&self) -> Option<u64> {
        self.core
            .store
            .get_meta::<String>(KEY)
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
    }

    /// A persisted empty string is an explicit DM choice, not an unset override.
    pub(crate) fn notify_dm(&self) -> bool {
        self.core
            .store
            .get_meta::<String>(KEY)
            .ok()
            .flatten()
            .is_some_and(|s| s.is_empty())
    }

    /// Write the owner's word: the channel, or empty for the DM.
    fn say_notify(&self, channel: Option<u64>) -> anyhow::Result<()> {
        let v = channel.map(|c| c.to_string()).unwrap_or_default();
        self.core.store.put_meta(KEY, &v)?;
        Ok(())
    }
}

impl Place {
    /// `notify here`, `notify off`, `notify where`: the answer, said in the
    /// place. A read and at most one META write; no turn, no frame of any
    /// session's, no model call.
    pub(in crate::runtime) fn notify_place(&self, said: Said, by: &str) -> String {
        let here = self.target.strip_prefix("discord:channel:").and_then(|c| {
            let id: u64 = c.parse().ok()?;
            Some(id)
        });
        self.notify_place_at(said, by, here)
    }

    /// The same, said in the channel `here` this place hears: its own, or the
    /// announcement channel the owner's DM place hears (issue 122).
    pub(in crate::runtime) fn notify_place_at(
        &self,
        said: Said,
        by: &str,
        here: Option<u64>,
    ) -> String {
        let core = &self.shared.core;
        let class = core
            .runner
            .place_rule
            .class(&core.cfg, Some(self.target.as_str()));
        if class != PlaceClass::Private {
            return PRIVATE.into();
        }
        match said {
            Said::Where => self.notify_where(),
            Said::Off => match self.shared.say_notify(None) {
                Ok(()) => {
                    "The announcements go to your DM again. `notify here` moves them back.".into()
                }
                Err(e) => format!("⚠️ Could not write where the announcements go: {e:#}."),
            },
            Said::Here => {
                let Some(channel) = here else {
                    return "The announcements already reach you here. Say `notify here` in the \
                            channel or thread that should carry them instead."
                        .into();
                };
                // In the channel made for them: the word said from chat is cleared, and the
                // made channel, the default, takes them (issue 122), validated at each start.
                let made = self.shared.task_posts.notify.is_it(channel);
                let wrote = match made {
                    true => self.shared.core.store.delete_meta(KEY),
                    false => self.shared.say_notify(Some(channel)),
                };
                match wrote {
                    Ok(()) => format!(
                        "🔔 The announcements come here now (bound by {by}): the morning note, \
                         the digests, the self-improvement notices, the AWS month warning, \
                         the Google upkeep note and every async FYI note. A note born of your own \
                         turn, and anything that needs you — an approval, a question, a card, a \
                         retraction, the day's ceiling — still goes to your DM. `notify off` gives \
                         them back."
                    ),
                    Err(e) => format!("⚠️ Could not write where the announcements go: {e:#}."),
                }
            }
        }
    }

    /// Where the announcements go, in one line (`Shared::announcement_place`):
    /// the owner's own word while this daemon binds its place, else the
    /// bindings file's, else the channel made for them, else his DM. A place
    /// said from chat that is not bound now is named as passed over.
    fn notify_where(&self) -> String {
        let s = &self.shared;
        let mut passed = String::new();
        if let Some(c) = s.notify_said() {
            if s.binds(&format!("discord:channel:{c}")) {
                return format!("The announcements go to <#{c}>, which you bound here. `notify off` gives them back to your DM.");
            }
            passed = format!(
                "<#{c}>, which you bound with `notify here`, is no place this daemon binds now, \
                 so it is passed over. "
            );
        } else if s.notify_dm() {
            return "The announcements go to your DM. `notify here` moves them to a channel."
                .into();
        }
        let rest = match (s.place_bits.notify_place(), s.task_posts.notify.channel()) {
            (Some((c, label)), _) => format!(
                "The announcements go to <#{c}> ({label}), which the bindings file marks \
                 `notify = true`. `notify here` moves them to the place you say it in."
            ),
            (None, Some(c)) => format!(
                "The announcements go to <#{c}>, the channel made for them \
                 (`[discord] notify_channel`). `notify here` moves them to the place you say it \
                 in; `notify off` keeps them in your DM."
            ),
            (None, None) => "The announcements go to your DM. `notify here`, said in a channel \
                             or thread of yours, moves them there."
                .into(),
        };
        format!("{passed}{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_exactly_three_and_nothing_else_is_one() {
        let said = |t: &str| match words(t) {
            Some(Control::NotifyPlace(s)) => Some(s),
            _ => None,
        };
        assert_eq!(said("notify here"), Some(Said::Here));
        assert_eq!(said("Notify HERE"), Some(Said::Here));
        assert_eq!(said("notify off"), Some(Said::Off));
        assert_eq!(said("notify where"), Some(Said::Where));
        // Not a word: a third word, a sentence that opens with it, another
        // second word, and the bare word.
        for t in [
            "notify here please",
            "notify the team",
            "notify",
            "please notify here",
            "",
            "notifyhere",
        ] {
            assert!(words(t).is_none(), "{t:?}");
        }
    }
}
