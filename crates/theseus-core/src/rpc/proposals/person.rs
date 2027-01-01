//! Jev's open proposals about ONE person, with the evidence lines Jev kept, for `look.theseus person`
//! (issue 85, line 2). The listing (`ontology.proposals`) never gives a handle, a session's title or the role line;
//! this read does, for the owner's own private turn, so it is one reader behind one wall (`look`), and it
//! reads the same scan the listing does ([`Core::proposals_listed`]), so what the owner has answered, rejected or
//! been told never to propose stays out of it, and so do the owner's and his agents' names (`held_excluded`).
//!
//! **The evidence is other people's words.** A `people.v1` judgment kept the lines of the session that name the
//! candidate (`PersonCandidate::evidence`, `author: text`). They come back as they were kept, unmarked here: the
//! caller quotes them as text from outside and marks its result so. A `people_seen.v1` proposal (the people gate's)
//! keeps none, and says so.

use std::collections::HashMap;

use anyhow::Result;
use theseus_ontology::CategoryId;

use super::{held_excluded, new_person_held, Proposed};
use crate::judge::people::{self, Whom};
use crate::rpc::Core;

/// One open proposal about a person.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PersonProposal {
    /// The judgment's id (a gate's: `<judgment>/<person>`), which an answer names.
    pub judgment: String,
    pub session: String,
    pub title: Option<String>,
    pub confidence: f64,
    pub band: String,
    pub at_ms: u64,
    /// The role line Jev kept, unless it judged the person.
    pub role_line: Option<String>,
    /// The lines of the session that name them, as `author: text`, oldest first.
    pub evidence: Vec<String>,
    /// The message each of those lines is, by id.
    pub nodes: Vec<String>,
    /// The people gate's (`people_seen.v1`), which keeps no evidence.
    pub gate: bool,
}

/// What the read found: the proposals, newest first, and whether the person is one the exclusions hide.
#[derive(Debug, Default)]
pub(crate) struct PersonProposals {
    pub items: Vec<PersonProposal>,
    /// The person is the owner or one of his agents (or a house name): their proposals are never listed.
    pub excluded: bool,
}

/// What [`Core::people_waiting`] found.
pub(crate) struct Waiting {
    pub people: Vec<theseus_protocol::OntologyPersonProposals>,
    pub kept: HashMap<String, PersonProposal>,
    pub hidden: u32,
}

impl Core {
    /// Every person who waits, as `ontology.proposals` groups them, with what Jev kept of each of their proposals
    /// (by judgment), and how many proposals the exclusions hide: the owner's cards (`proposal_cards`).
    pub(crate) fn people_waiting(&self, min: f64) -> Result<Waiting> {
        let o = self.runner.ontology.snapshot(&self.store)?;
        let not = self.not_people(&[], &o);
        let (listed, hidden) = self.proposals_listed(&o, &not, None)?;
        let mut kept = HashMap::new();
        let mut rows = Vec::new();
        for (l, pr) in listed {
            kept.insert(l.judgment.clone(), of(&pr, l.session_title.clone()));
            rows.push(l);
        }
        Ok(Waiting {
            people: crate::rpc::proposal_groups::group(&o, &not, rows, min),
            kept,
            hidden,
        })
    }

    /// The open proposals that name the held person `id`, newest first.
    pub(crate) fn person_proposals(&self, id: &CategoryId) -> Result<PersonProposals> {
        let o = self.runner.ontology.snapshot(&self.store)?;
        let not = self.not_people(&[], &o);
        if held_excluded(&o, &not, id.local()) {
            return Ok(PersonProposals {
                items: Vec::new(),
                excluded: true,
            });
        }
        let (listed, _) = self.proposals_listed(&o, &not, None)?;
        let items = listed
            .into_iter()
            .filter(|(_, pr)| {
                pr.category(&o).or_else(|| new_person_held(&o, pr)).as_ref() == Some(id)
            })
            .map(|(_, pr)| of(&pr, self.session_title(&pr.session)))
            .collect();
        Ok(PersonProposals {
            items,
            excluded: false,
        })
    }

    /// The open proposals of a person no one holds yet, by the name Jev found them under (folded).
    pub(crate) fn proposed_person(&self, name: &str) -> Result<Vec<PersonProposal>> {
        let o = self.runner.ontology.snapshot(&self.store)?;
        let not = self.not_people(&[], &o);
        let want = people::fold(name);
        if want.is_empty() {
            return Ok(Vec::new());
        }
        let (listed, _) = self.proposals_listed(&o, &not, None)?;
        Ok(listed
            .into_iter()
            .filter(|(_, pr)| {
                pr.person.whom == Whom::New
                    && people::fold(&pr.person.candidate.name) == want
                    && new_person_held(&o, pr).is_none()
            })
            .map(|(_, pr)| of(&pr, self.session_title(&pr.session)))
            .collect())
    }
}

fn of(pr: &Proposed, title: Option<String>) -> PersonProposal {
    let d = &pr.person;
    PersonProposal {
        judgment: pr.id(),
        session: pr.session.clone(),
        title,
        confidence: pr.confidence,
        band: pr.band.clone(),
        at_ms: pr.at_ms,
        role_line: (d.role_line.clone()).filter(|r| !r.trim().is_empty()),
        evidence: d.candidate.evidence.clone(),
        nodes: serde_json::from_value(pr.judgment.context["evidence_nodes"].clone())
            .unwrap_or_default(),
        gate: pr.asked.is_some(),
    }
}
