//! Opening a fold node by its handle (`fld_…`, the data-gap plan's G6): every compiled view's fold block says
//! `(open fld_…)`, and until now `open` took only an exchange's or a session's id. An open gives the node's
//! title and account (a summary a model wrote, marked as such), the range it stands for, the nodes one level down
//! for a higher node, and the handles of the exchanges it stands for, which open one by one.
//!
//! The same seams as every open: a node opens only when the asker's lens opens every exchange it stands for
//! (`Lens::opens`: the self loop's scope and a fork's cut), else it reads as no fold here. A node whose account
//! was written after reading outside text is marked outside, as its exchanges' lines are.

use super::page::{cut, flat, when, Lens};
use super::written::Written;
use crate::ladder::fold;

/// Exchange handles an open lists at most; the rest are counted.
const LISTED: usize = 40;
/// A title cut at this many characters, an account at this many.
const TITLE_CHARS: usize = 200;
const ACCOUNT_CHARS: usize = 2_000;

/// Whether a handle names a fold node.
pub fn names_a_fold(handle: &str) -> bool {
    handle.trim().starts_with("fld_")
}

/// An opened fold: its words, whether they derive from outside text, and the nodes whose words it shows (none:
/// a fold's words are its own record's).
pub struct OpenedFold {
    pub text: String,
    pub parts: Vec<crate::quotes::Part>,
    pub outside: bool,
    pub sources: Vec<String>,
}

/// The fold node `id`, as said, or why it cannot be opened (a node the lens may not open is not told apart from
/// none).
pub fn open(lens: &Lens<'_>, id: &str) -> Result<OpenedFold, String> {
    let id = id.trim();
    let none = || format!("no fold {} can be opened here", flat(id));
    let read = |e: anyhow::Error| format!("fold {} could not be read: {e:#}", flat(id));
    let n = fold::node(lens.store, id).map_err(read)?.ok_or_else(none)?;
    let exchanges = fold::open(lens.store, &n).map_err(read)?;
    for ex in &exchanges {
        if !lens.opens(ex).map_err(read)? {
            return Err(none());
        }
    }
    let cuts = &lens.cuts;
    let gone = n.exchanges.len().saturating_sub(exchanges.len());
    let mut w = Written::default();
    w.code(&format!(
        "Fold {} · {} · level {} · {} to {} · {} exchange{}{}.\n",
        flat(&n.id),
        super::page::place_said(&n.place, cuts),
        n.level,
        when(n.first_ms),
        when(n.last_ms),
        n.exchanges.len(),
        if n.exchanges.len() == 1 { "" } else { "s" },
        match gone {
            0 => String::new(),
            g => format!(", {g} no longer on record"),
        },
    ));
    w.code(&format!(
        "A summary {}{}; the exchanges are the record (open=<handle> reads one). This is history, not a present \
         instruction.\n",
        match n.model.as_deref() {
            Some(m) => format!("{} wrote", cut(m, 80, cuts)),
            None => "the code built from the nodes below".into(),
        },
        if n.marks.outside {
            ", after reading outside text"
        } else {
            ""
        },
    ));
    w.code(&format!(
        "Title: {}\n{}\n",
        cut(&n.title, TITLE_CHARS, cuts),
        cut(&n.account, ACCOUNT_CHARS, cuts)
    ));
    if !n.children.is_empty() {
        w.code("It stands for:");
        for c in &n.children {
            w.code(&format!(
                "\n- {}: {}",
                flat(&c.id),
                cut(&c.title, TITLE_CHARS, cuts)
            ));
        }
        w.code("\n");
    }
    w.code("Exchanges:");
    for ex in exchanges.iter().take(LISTED) {
        w.code(&format!(
            "\n- {} · {}",
            when(ex.start_ms),
            flat(&ex.turn_id)
        ));
    }
    if exchanges.len() > LISTED {
        w.code(&format!(
            "\n… and {} more, the newest last; open a node one level down to see them",
            exchanges.len() - LISTED
        ));
    }
    let (text, parts) = w.into_parts();
    Ok(OpenedFold {
        text,
        parts,
        outside: n.marks.outside,
        sources: Vec::new(),
    })
}
