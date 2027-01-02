//! Where he and Theseus talk, each place with the last line either of them wrote there (`place.list`, build 338): his DM,
//! every channel and thread the binding binds, the web and the terminal. Read from the exchanges' touches, the newest
//! first, so a long stream is never walked. A place with no line in `KEPT_MS` is not listed. What a tool, the harness, a
//! model's thinking or another person said is no line of theirs.

use std::collections::HashSet;

use theseus_protocol::{now_unix_ms, PlaceClass, PlaceListResult, PlaceSaid};

use super::{exchange, mark, newest, newest_after_touch, Exchange, Root, Touch, OWNER};
use crate::node::{AttachmentContent, Body};
use crate::rpc::Core;
use crate::store::Store;

/// How long a place stays listed after its last line.
const KEPT_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// The touches read at a time.
const PAGE: usize = 32;

/// Each exchange that touched `root` since `since`, the newest first, until `done` says it has what it wants.
fn back(
    store: &Store,
    root: Root<'_>,
    since: u64,
    mut done: impl FnMut(&Touch) -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    let mut page = newest(store, root, PAGE)?;
    loop {
        for t in &page {
            if t.at_ms < since || done(t)? {
                return Ok(());
            }
        }
        match page.last() {
            Some(last) if page.len() == PAGE => {
                page = newest_after_touch(store, root, last, PAGE)?;
            }
            _ => return Ok(()),
        }
    }
}

impl Core {
    /// `place.list`: the places, the one spoken in last first. `private` is whether who asks reads his private places.
    pub(crate) fn place_list(&self, private: bool) -> anyhow::Result<PlaceListResult> {
        let since = now_unix_ms().saturating_sub(KEPT_MS);
        let mut places = Vec::new();
        for p in self.runner.place_rule.health(&self.cfg).places {
            if p.place.starts_with("discord:") && (private || p.class == PlaceClass::Shared) {
                let said = self.last_said((&p.place, &p.name), (&p.place, None), since, private)?;
                places.extend(said);
            }
        }
        if private {
            self.local_said(since, &mut places)?;
            places.extend(self.notices_said(since)?);
        }
        places.sort_by_key(|p| std::cmp::Reverse(p.at_ms));
        Ok(PlaceListResult { places })
    }

    /// The web and the terminal, which have no binding and a session for every talk: each is the one he wrote in last.
    fn local_said(&self, since: u64, places: &mut Vec<PlaceSaid>) -> anyhow::Result<()> {
        let mut left = vec![("web", "The web"), ("cli", "The terminal")];
        let mut elsewhere = HashSet::new();
        back(&self.store, Root::Person(OWNER), since, |t| {
            if elsewhere.contains(&t.session_id) {
                return Ok(false);
            }
            let Some(ex) = exchange(&self.store, &t.exchange)? else {
                return Ok(false);
            };
            if !ex.place.starts_with("local") {
                elsewhere.insert(t.session_id.clone());
                return Ok(false);
            }
            let asked = ex.ask.as_deref().map(|id| mark(&self.store, id));
            let from = asked.transpose()?.flatten().map(|m| m.surface);
            if let Some(i) = left.iter().position(|(s, _)| from.as_deref() == Some(s)) {
                let said = (ex.place.as_str(), Some(ex.session_id.as_str()));
                places.extend(self.last_said(left.remove(i), said, since, true)?);
            }
            Ok(left.is_empty())
        })
    }

    /// Notices, where there is no Discord (`Core::tell_here`): its last note, which is Theseus's.
    fn notices_said(&self, since: u64) -> anyhow::Result<Option<PlaceSaid>> {
        let last = self
            .store
            .get_meta::<String>(crate::wake_home::LAST_NOTICE)?;
        let Some((_, n)) = last
            .map(|id| self.store.get_node(&id))
            .transpose()?
            .flatten()
        else {
            return Ok(None);
        };
        let Body::UserMessage { text, .. } = &n.body else {
            return Ok(None);
        };
        // Its first line says what it is about; the last may be a command.
        let first = self.exits.text(text).0.lines().next().map(str::to_string);
        let line = first.and_then(|l| crate::needs_you::plain::reason_line(&l));
        Ok(line
            .filter(|_| n.created_at_ms >= since)
            .map(|line| PlaceSaid {
                place: "notices".into(),
                name: "Notices".into(),
                session: n.session_id.clone(),
                yours: false,
                line,
                at_ms: n.created_at_ms,
            }))
    }

    /// The last line in the exchanges of `place` (of one `session` there, when it is given); what was said while the place was
    /// private is for who reads his `private` places.
    fn last_said(
        &self,
        (id, name): (&str, &str),
        (place, session): (&str, Option<&str>),
        since: u64,
        private: bool,
    ) -> anyhow::Result<Option<PlaceSaid>> {
        let mut found = None;
        back(&self.store, Root::Place(place), since, |t| {
            if session.is_some_and(|s| s != t.session_id) {
                return Ok(false);
            }
            let ex = exchange(&self.store, &t.exchange)?;
            if let Some(ex) = ex.filter(|ex| private || !ex.private) {
                found = self.line_of(&ex)?.map(|(yours, line, at_ms)| PlaceSaid {
                    place: id.into(),
                    name: name.into(),
                    session: ex.session_id,
                    yours,
                    line,
                    at_ms,
                });
            }
            Ok(found.is_some())
        })?;
        Ok(found)
    }

    /// An exchange's last line, whether it is his, and when: the reply's, else his own last message's.
    fn line_of(&self, ex: &Exchange) -> anyhow::Result<Option<(bool, String, u64)>> {
        for id in ex.reply.iter().chain(ex.messages.iter().rev()) {
            let Some((_, n)) = self.store.get_node(id)? else {
                continue;
            };
            let (yours, text, file) = match &n.body {
                Body::AssistantMessage { blocks, .. } => {
                    (false, crate::provider::text_of(blocks), None)
                }
                Body::UserMessage {
                    text, attachments, ..
                } if mark(&self.store, id)?.and_then(|m| m.person()).as_deref() == Some(OWNER) => {
                    (true, text.clone(), attachments.first())
                }
                _ => continue,
            };
            // Masked before it is cut, so that no piece of a value is left.
            let line = crate::needs_you::plain::reason_line(&self.exits.text(&text).0);
            let line = line.or_else(|| {
                file.map(|a| match a.content {
                    AttachmentContent::Image { .. } => "a picture".into(),
                    _ => "a file".into(),
                })
            });
            if let Some(line) = line {
                return Ok(Some((yours, line, n.created_at_ms)));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
#[path = "tests_last_said.rs"]
mod tests;
