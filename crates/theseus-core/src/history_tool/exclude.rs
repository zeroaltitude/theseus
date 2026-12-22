//! Label filters of the history tool (issue 86, the data-gap plan's lane 5): `exclude` on any read, and `include`
//! with `source` on the search of imported conversations (`imports`).
//!
//! - **The names.** Jev's four content labels (`personal`, `secret`, `confidential`, `injection`); an imported
//!   conversation's labels as the import recorded them (`import.sessions`): its sensitivity (`personal`,
//!   `company-confidential`, `partner-confidential`, `public`), its partner (`partner` for any, `partner:<name>`
//!   for one codename) and `credential-redacted`. Names are read in any case, separated by commas or spaces,
//!   given as one string or a list. `personal` is both a content label and a sensitivity, and names both.
//! - **An exclude only narrows.** What it names is taken out of what the call would have read, never added to
//!   it: exchanges and imported messages carrying a named content label (raised on any item of the exchange; a
//!   removal by the owner does not bring one back), imported conversations holding a named import label. A name
//!   the tool does not know is refused, never skipped (a skipped name would read as a filter that held). A read
//!   that cannot tell (a record that fails to read) leaves the item out.
//! - **An include only narrows too**, and only for an import search: the conversations that hold at least one
//!   of the names, and, when a name is also excluded, not that one.
//! - **No default.** With neither, nothing is left out: history reads search every partition (the owner's D4,
//!   2026-12-08). The partner label is how a call keeps one partner's conversations in or out.

use crate::content::Flag;
use crate::exchange::{self, Exchange, Root};
use crate::import::catalog::LabelTerm;
use crate::session::SessionRecord;
use crate::store::Store;

/// The names a call may give, as the tool's refusal lists them.
pub(crate) const NAMES: &str = "personal, secret, confidential, injection, company-confidential, \
     partner-confidential, public, partner, partner:<name>, credential-redacted";

/// The sensitivities an import records.
const SENSITIVITIES: [&str; 4] = [
    "personal",
    "company-confidential",
    "partner-confidential",
    "public",
];

/// The names of one `include` or `exclude`, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Terms {
    /// Content labels named.
    pub flags: Vec<Flag>,
    /// Import labels named.
    pub labels: Vec<LabelTerm>,
    said: Vec<String>,
}

impl Terms {
    /// The names in `of`; none given, or an empty string, is no names. A name that is not one of [`NAMES`] is
    /// an error that lists them.
    pub fn parse(of: Option<&str>) -> Result<Terms, String> {
        let mut t = Terms::default();
        let words = of
            .unwrap_or_default()
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|w| !w.is_empty());
        for word in words {
            let w = word.to_ascii_lowercase();
            let mut known = false;
            if let Some(f) = Flag::parse(&w) {
                t.flags.push(f);
                known = true;
            }
            if SENSITIVITIES.contains(&w.as_str()) {
                t.labels.push(LabelTerm::Sensitivity(w.clone()));
                known = true;
            }
            match w.as_str() {
                "partner" => {
                    t.labels.push(LabelTerm::Partner(None));
                    known = true;
                }
                "credential-redacted" => {
                    t.labels.push(LabelTerm::CredentialRedacted);
                    known = true;
                }
                _ => {}
            }
            if let Some(name) = w
                .strip_prefix("partner:")
                .or_else(|| w.strip_prefix("partner-candidate:"))
            {
                if name.is_empty() {
                    return Err(format!(
                        "\"{}\" names no partner: give partner:<name>, or partner for any",
                        crate::history_tool::page::flat(word)
                    ));
                }
                t.labels.push(LabelTerm::Partner(Some(name.to_string())));
                known = true;
            }
            if !known {
                return Err(format!(
                    "\"{}\" is not a label this filter knows: use {NAMES}",
                    crate::history_tool::page::flat(word)
                ));
            }
            t.said.push(w);
        }
        Ok(t)
    }

    pub fn is_empty(&self) -> bool {
        self.flags.is_empty() && self.labels.is_empty()
    }

    /// The names as the page says them.
    pub fn said(&self) -> String {
        self.said.join(", ")
    }
}

/// What a read leaves out: its [`Terms`], tested against the records a read shows, and a check's blind sessions
/// (issue 148, `check::Blind`): the checked task's and those under it, which read as no session. Empty leaves
/// nothing out.
#[derive(Debug, Clone, Default)]
pub(crate) struct Exclude(Terms, std::sync::Arc<std::collections::HashSet<String>>);

impl Exclude {
    pub fn new(terms: Terms) -> Self {
        Self(terms, Default::default())
    }

    /// This exclude, blind to `sessions` as well.
    pub fn blind(mut self, sessions: std::collections::HashSet<String>) -> Self {
        self.1 = std::sync::Arc::new(sessions);
        self
    }

    /// Whether session `id` is one a check is blind to.
    pub fn blinds(&self, id: &str) -> bool {
        self.1.contains(id)
    }

    pub fn terms(&self) -> &Terms {
        &self.0
    }

    /// Whether `ex` carries a named content label: on the label's touch of its turn (any item of the exchange,
    /// at either time it may be keyed under), or on a record of its messages or its reply. A read that fails
    /// counts as carrying it.
    pub fn exchange(&self, store: &Store, ex: &Exchange) -> bool {
        if self.blinds(&ex.session_id) {
            return true;
        }
        if self.0.flags.is_empty() {
            return false;
        }
        let times = [crate::item_labels::at(&ex.turn_id), Some(ex.start_ms)];
        for f in &self.0.flags {
            let root = crate::item_labels::touch_root(*f);
            for at in times.iter().flatten() {
                match exchange::touched(store, Root::Thing(&root), *at, &ex.turn_id) {
                    Ok(false) => {}
                    Ok(true) | Err(_) => return true,
                }
            }
        }
        (ex.messages.iter())
            .chain(ex.reply.iter())
            .any(|n| self.node(store, n))
    }

    /// Whether the item `node` carries a named content label, raised on its record. A read that fails counts as
    /// carrying it.
    pub fn node(&self, store: &Store, node: &str) -> bool {
        if self.0.flags.is_empty() {
            return false;
        }
        match crate::item_labels::read(store, node) {
            Ok(Some(i)) => i.raised.iter().any(|l| self.0.flags.contains(&l.flag)),
            Ok(None) => false,
            Err(_) => true,
        }
    }

    /// Whether session `id` is an imported one that holds a named import label. A record that cannot be read
    /// counts as holding one; a session that is not imported holds none.
    pub fn session(&self, store: &Store, id: &str) -> bool {
        if self.blinds(id) {
            return true;
        }
        if self.0.labels.is_empty() {
            return false;
        }
        match store.get_session::<SessionRecord>(id) {
            Ok(Some(r)) => r
                .imported
                .as_deref()
                .is_some_and(|i| holds(&self.0.labels, i)),
            Ok(None) => crate::import::is_imported(id),
            Err(_) => true,
        }
    }
}

/// Whether session `id` is an imported one whose tag was erased: none of it is listed, whatever else holds it.
/// A record that cannot be read counts as erased.
pub(crate) fn erased(store: &Store, id: &str) -> bool {
    match store.get_session::<SessionRecord>(id) {
        Ok(Some(r)) => r.imported.as_deref().is_some_and(|i| i.erased.is_some()),
        Ok(None) => false,
        Err(_) => true,
    }
}

/// Whether an imported session's labels hold any of `terms`.
pub(crate) fn holds(terms: &[LabelTerm], i: &crate::import::ImportedFrom) -> bool {
    let l = &i.labels;
    terms
        .iter()
        .any(|t| t.holds(&l.sensitivity, l.partner.as_deref(), l.credential_redacted))
}

/// Whether an imported session's labels pass an include and an exclude: some `include` name held (when any
/// is given), and no `exclude` name.
pub(crate) fn passes(
    include: &[LabelTerm],
    exclude: &[LabelTerm],
    i: &crate::import::ImportedFrom,
) -> bool {
    (include.is_empty() || holds(include, i)) && !holds(exclude, i)
}
