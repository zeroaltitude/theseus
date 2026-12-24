//! The paths the gate guards and no L1 view shows: the workspace's roots and
//! the floor (Theseus's own state, the vault's token). Moved out of
//! `toolrun.rs` (theseus-pw1q.5, for the sealed holdout sets' line, which went
//! with the sets in issue 124). While `[self]` builds (theseus-pw1q.8), the self trees
//! join the roots, so a self session's file tools edit its tree
//! (`crate::rsi::pr::trees_root`).
//!
//! **The floor holds two kinds of thing, and every entry says which** ([`Class`],
//! issue 146; the owner, Discord message 1584770428889473141, 2026-12-21 20:11
//! MST): SECRETS (Theseus's MCP server key, the owner-proof secret and its
//! temporary file, the work hosts' directory, the 1Password CLI's sign-in, the
//! token file, the crash files), where a read is the harm, so every read and
//! every write waits for approval; and Theseus's OWN TEXT (the stores, spools
//! and indexes, the config and its copies and candidates, the bindings file, the
//! owner's instruction file, the prompt files and the persona homes), where a
//! write is the harm, so a write waits for approval and a read follows the
//! tool's posture and is never silent (`policy.rs`). A copy beside a floor path
//! takes its original's class. What a job's view hides is every path of both.
//!
//! **The state dir the floor is over is resolved here, once, by
//! [`state_dir_in_use`], and neither [`guarded_paths`] nor [`sandbox_for`]
//! takes one.** A caller that could pass a directory could hand the floor a
//! directory no daemon serves out of, which is the whole of theseus-0h9f3's
//! harm; with the parameter gone that is unrepresentable rather than merely
//! tested for (the owner's word, Discord DM 2026-11-11 11:34).
//!
//! The approve list was a third return here until 1.0.4 (the owner,
//! 2026-11-03 09:01). It is gone, and with it the hiding it bought an L1 view
//! beyond the floor's: `~/.aws` stays hidden, because `sandbox::CREDENTIALS`
//! names it in every view whatever any list said, but `~/.ssh` and `~/.gnupg`
//! are no longer hidden from an L1 job by this path.

use std::path::PathBuf;

use crate::sandbox::Sandbox;

/// The state dir in use, and **the one place the floor resolves it**: the
/// config's own `[server].state_dir`, expanded (`Config::state_dir`) and then
/// canonicalized.
///
/// `theseusd` folds `--state-dir`/`THESEUS_STATE_DIR` into that field before
/// it opens the store (its own `state_dir_in_use`, theseus-3i6d1, the floor
/// review's F2): that function *writes* the field, this one *reads* it, so
/// the floor is over the directory the store, the spool and the bindings file
/// are actually in.
///
/// This was a `state: &Path` parameter on [`guarded_paths`] and
/// [`sandbox_for`], and every caller resolved it for itself. Three callers
/// resolved it three ways -- the runtime canonicalized `cfg.state_dir()`,
/// `theseusd check` passed the uncanonicalized value, and two tests passed a
/// directory of their own that the config knew nothing about -- so the floor
/// could be built over a directory no daemon was serving out of. The
/// parameter is gone on the owner's word (Discord DM 2026-11-11 11:34), which
/// makes that drift unrepresentable rather than merely tested for: a caller
/// has nowhere to put a second directory.
pub(crate) fn state_dir_in_use(cfg: &crate::Config) -> PathBuf {
    theseus_tools::paths::canonical_best_effort(&cfg.state_dir())
}

/// The files that go into every prompt, as the config and the state layout
/// name them (issue 23): what `[context] files` names, and the two homes a
/// persona's soul has by default (`personas/soul.rs: soul_home`, and
/// `persona/`, the older singular one), each as a whole directory so that a
/// soul, the `.bak` copies a write keeps beside it and the temporary file it
/// leaves are all in it. A soul the ontology puts anywhere else is not known
/// from the config alone: [`prompt_souls`] names those from the book.
pub(crate) struct PromptPaths {
    /// The files `[context] files` names, canonical.
    pub files: Vec<PathBuf>,
    /// The default homes of a soul, canonical.
    pub homes: Vec<PathBuf>,
}

/// [`PromptPaths`] for `cfg` over `state`.
pub(crate) fn prompt_static(cfg: &crate::Config, state: &std::path::Path) -> PromptPaths {
    let canon = |p: PathBuf| theseus_tools::paths::canonical_best_effort(&p);
    PromptPaths {
        files: cfg
            .context
            .files
            .iter()
            .map(|f| canon(crate::config::expand(f.path())))
            .collect(),
        homes: ["personas", "persona"]
            .iter()
            .map(|d| canon(state.join(d)))
            .collect(),
    }
}

/// Every file a live persona's soul can be, wherever the ontology puts it:
/// each path [`crate::Config::context_paths`] returns for the book with every
/// persona engaged, canonical. The book changes while Theseus runs, so the
/// caller asks again whenever it has changed (`prompt_floor.rs`).
pub(crate) fn prompt_souls(cfg: &crate::Config, book: &crate::personas::Book) -> Vec<PathBuf> {
    cfg.context_paths(book, None, true)
        .into_iter()
        .map(|p| theseus_tools::paths::canonical_best_effort(&crate::config::expand(&p.path)))
        .collect()
}

/// Whether `p` is a copy kept or left beside one of `files`: a file of the same
/// directory named as one of them with a dot and more after it (`soul.md.1.bak`,
/// the temporary `soul.md.new`).
pub(crate) fn beside(p: &std::path::Path, files: &[PathBuf]) -> bool {
    let (Some(dir), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) else {
        return false;
    };
    files.iter().any(|f| {
        f.parent() == Some(dir)
            && f.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                name.len() > n.len() + 1 && name.starts_with(n) && name[n.len()..].starts_with('.')
            })
    })
}

/// Whether `p` is a copy kept beside one of the floor's own paths, or inside
/// one: an entry of the same directory named as a floor path with a `.` and
/// more after it (a backup or a temporary file, as a hand's
/// `bindings.toml.bak-<when>` beside `bindings.toml` is, and as the prompt
/// files' copies are, [`beside`]), or a store's cold copy, named as the store
/// with `-cold-` and more after it (an install's
/// `store-cold-<when>-format<n>` beside `store`). A copy holds what its
/// original holds, so the floor holds it too (Tabitha's ruling of 2026-12-05
/// 13:35 on the floor's gaps, issue 72). It reads the name, not a list made at
/// the start, so a copy made since is held as well. A name that only begins
/// the same way is not a copy (`crashes-old` beside `crashes`,
/// `tests_floor_crash`).
pub(crate) fn in_a_copy(p: &std::path::Path, floor: &[PathBuf]) -> bool {
    p.ancestors().any(|a| copy_beside(a, floor))
}

/// `p` as it would lie in the original of each copy it lies in (`store-cold-X/mcp-oauth/a.json` is
/// `store/mcp-oauth/a.json`), for each of `floor`'s paths it is a copy of; none when it lies in no copy. A copy holds
/// what its original holds, so a secret inside the original is one inside the copy too (review r1 of build 270).
pub(crate) fn in_originals(p: &std::path::Path, floor: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for a in p.ancestors() {
        let (Some(dir), Some(name)) = (a.parent(), a.file_name().and_then(|n| n.to_str())) else {
            continue;
        };
        for f in floor {
            let original = f.parent() == Some(dir)
                && f.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| named_after(name, n));
            // The rest of the path is worked out only for a copy's own ancestor (review r2, N3).
            if let (true, Ok(rest)) = (original, p.strip_prefix(a)) {
                out.push(f.join(rest));
            }
        }
    }
    out
}

/// Whether `a` itself is named as a copy of one of `floor`, in its directory.
fn copy_beside(a: &std::path::Path, floor: &[PathBuf]) -> bool {
    let (Some(dir), Some(name)) = (a.parent(), a.file_name().and_then(|n| n.to_str())) else {
        return false;
    };
    floor.iter().any(|f| {
        f.parent() == Some(dir)
            && f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| named_after(name, n))
    })
}

/// `name` is `original` with a `.` and something more after it, or, when
/// `original` is a store's name, the store's with `-cold-` and something more.
fn named_after(name: &str, original: &str) -> bool {
    let Some(rest) = name.strip_prefix(original) else {
        return false;
    };
    let more = |sep: &str| rest.len() > sep.len() && rest.starts_with(sep);
    more(".") || (crate::rpc::STORE_DIR_NAMES.contains(&original) && more("-cold-"))
}

/// The copies beside `floor`'s paths that are there now ([`in_a_copy`]), each
/// once and none of `floor` itself: what an L1 view and the light mask, which
/// cover only what exists, cover beside the floor.
pub(crate) fn copies_beside(floor: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<&std::path::Path> = Vec::new();
    for d in floor.iter().filter_map(|f| f.parent()) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for p in entries.flatten().map(|e| dir.join(e.file_name())) {
            if !floor.contains(&p) && !out.contains(&p) && copy_beside(&p, floor) {
                out.push(p);
            }
        }
    }
    out
}

/// The file the key of Theseus's own MCP server is kept in, in the state dir
/// (Tabitha's ruling of 2026-12-05 13:35: one of the floor's gaps).
const MCP_SERVER_KEY: &str = "mcp-server-key";

/// Which of the floor's two kinds a path is (issue 146; the owner, Discord
/// message 1584770428889473141, 2026-12-21 20:11 MST).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    /// A secret, where a READ is the harm: every read and every write of it
    /// waits for the owner's approval at every posture.
    Secret,
    /// Text that governs Theseus, where a WRITE is the harm: a write waits for
    /// approval at every posture, and a read follows the tool's posture, an
    /// `open` one raised to `notify`, so it is never silent.
    OwnText,
}

/// One path on the floor, its class, and why it is there. The floor's list
/// is made of these and of nothing else, so no path is on it without both.
#[derive(Debug, Clone)]
pub(crate) struct Floored {
    pub path: PathBuf,
    pub class: Class,
    pub why: &'static str,
}

/// The workspace's roots and the floor's paths from `cfg` alone, over the
/// state dir in use ([`state_dir_in_use`]): what the gate guards, and what no
/// L1 view shows (M4 17b). The prompt files are on it (issue 23). Every path
/// of both classes is here: what an L1 view, the light mask and a tool's walk
/// hide is unchanged by the classes (issue 146 changes what the gate asks, not
/// what a job sees).
pub(super) fn guarded_paths(cfg: &crate::Config) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (roots, floor) = classed(cfg);
    (roots, floor.into_iter().map(|f| f.path).collect())
}

/// The floor's own-text paths ([`Class::OwnText`]), the prompt files and the
/// copies kept beside any of them that are there now included: what the gate
/// reads as text that governs Theseus (`ToolPolicy::own_text`). Every other
/// floor path is a secret.
pub(super) fn own_text_paths(cfg: &crate::Config) -> Vec<PathBuf> {
    classed(cfg)
        .1
        .into_iter()
        .filter(|f| f.class == Class::OwnText)
        .map(|f| f.path)
        .collect()
}

/// Each floor path with the reason it is there, as `policy.explain` names it beside the path (issue 146).
pub(crate) fn reasons(cfg: &crate::Config) -> Vec<(PathBuf, &'static str)> {
    classed(cfg)
        .1
        .into_iter()
        .map(|f| (f.path, f.why))
        .collect()
}

/// [`guarded_paths`] with each floor path's class and reason.
pub(crate) fn classed(cfg: &crate::Config) -> (Vec<PathBuf>, Vec<Floored>) {
    let (roots, mut floor) = base_paths(cfg);
    let prompt = prompt_static(cfg, &state_dir_in_use(cfg));
    for path in prompt.files.into_iter().chain(prompt.homes) {
        floor.push(Floored {
            path,
            class: Class::OwnText,
            why:
                "prompt text: a file of `[context] files` or a persona's home, its soul and memory",
        });
    }
    (roots, floor)
}

/// The floor without the prompt files: what a prompt file may never be
/// (`config_change::prompt_file`), since a file the settings name as prompt
/// text is on the floor itself and must not make every such file forbidden.
pub(crate) fn floor_without_prompt_files(cfg: &crate::Config) -> Vec<PathBuf> {
    base_paths(cfg).1.into_iter().map(|f| f.path).collect()
}

/// [`guarded_paths`] before the prompt files.
fn base_paths(cfg: &crate::Config) -> (Vec<PathBuf>, Vec<Floored>) {
    let state = state_dir_in_use(cfg);
    let t = &cfg.tools;
    let canon = |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
    // The workspace is what the config names: projects_dir first, then any
    // more roots. Nothing is assumed about where an operator keeps projects.
    let roots: Vec<PathBuf> = t
        .projects_dir
        .iter()
        .chain(t.roots.iter())
        .map(|r| canon(r))
        .chain(crate::rsi::pr::trees_root(cfg, &state))
        .collect();
    let mut floor = floor_list(cfg, &state);
    with_copies(&mut floor);
    (roots, floor)
}

/// The floor's own entries over `state`, each with its class and reason.
fn floor_list(cfg: &crate::Config, state: &std::path::Path) -> Vec<Floored> {
    use Class::{OwnText, Secret};
    let canon = |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
    // The floor: Theseus's own state (EVERY store a mode can serve and the
    // spool beside each, and the bindings file, in the state dir actually in
    // use) and the 1Password CLI's credentials. Since theseus-3i6d1 the
    // owner's own instruction file in that same state dir is there too, and so
    // is the config file the daemon serves from. This sentence said "its
    // store, spool, and bindings file" until theseus-rq78r -- a singular pair,
    // which stopped being true when the floor started naming every store
    // (theseus-0h9f3 L21, the floor review's F3); the comment below is the
    // precise one.
    //
    // Since issue 146 every entry says which of two kinds it is
    // ([`Class`]): a SECRET, whose read is the harm (it asks for every read
    // and every write), or Theseus's OWN TEXT, whose write is the harm (a
    // write asks; a read is told). The owner's reasons, in the issue: a
    // persona's memory is already recalled into its own prompts, and the
    // history is his own.
    let canon_path = |p: PathBuf| theseus_tools::paths::canonical_best_effort(&p);
    let mut floor: Vec<Floored> = Vec::new();
    let mut put = |path: PathBuf, class: Class, why: &'static str| {
        floor.push(Floored {
            path: canon_path(path),
            class,
            why,
        });
    };
    // Every store a daemon can serve and the spool beside each, out of the
    // one list the daemon picks its own name from (`rpc::STORE_DIR_NAMES`)
    // and through the same `rpc::spool_dir` it resolves its own spool with.
    // These two lines were the bare literals `state.join("store")` and
    // `state.join("spool")`, which are the SOCKET daemon's pair: a `--stdio`
    // daemon serves `store-stdio` and `spool-stdio`, so in that mode the
    // floor named a pair that was not in use and missed the pair that was --
    // a tool call naming the owner's own `--stdio` session history was never
    // held for his approval, and an L1 job's view showed it (theseus-0h9f3
    // L21; the owner's word of 2026-11-11 08:26 is on the commit that
    // changed this file). Both pairs are floored in both modes: whichever is
    // in use is held, and holding the other costs nothing, since it is
    // Theseus's own state whether a daemon is serving out of it or not. One
    // list with two readers, or the next mode's store name diverges them
    // again -- which is the ruling this project already made one level up,
    // for the state dir itself (theseus-3i6d1, the floor review's F2).
    // The index beside each store (`index`, `index-stdio`: the tender's
    // index of the whole history, and its socket) is the store's own text in
    // another shape, so it is floored with it (2026-12-05).
    for name in crate::rpc::STORE_DIR_NAMES {
        let store = state.join(name);
        let spool = crate::rpc::spool_dir(&store);
        let index = crate::tender::index_dir(&store);
        let sign_ins = crate::mcp::oauth::dir(&store);
        put(
            store,
            OwnText,
            "the history: a store, whose rollback and record are trusted",
        );
        put(spool, OwnText, "the history: the spool beside a store");
        put(
            index,
            OwnText,
            "the history: the index of a store, its text in another shape",
        );
        // Each MCP server's kept sign-in, inside the store (issue 55): its access and refresh tokens and its
        // client secret. A secret in the history's own directory: the gate classes a secret first, and a read of
        // the store as a whole, which reads this too, asks (review r1 of build 270, finding 1).
        put(
            sign_ins,
            Secret,
            "an MCP server's kept sign-in: its tokens and its client secret",
        );
    }
    // The directory a config change keeps its candidates, the copies
    // before it and the restart's marker in (issue 22). It is inside the
    // store above, and is named anyway: the rollback at a start trusts
    // what it finds there, so a turn that could write one file there
    // could have the config replaced with no card and no yes, and the
    // floor must not depend on where the directory sits.
    put(
        crate::config_change::write::dir(state),
        OwnText,
        "the settings: a config change's candidates and copies, which a start's rollback trusts",
    );
    put(
        cfg.discord.bindings_path(state),
        OwnText,
        "the bindings file: which places Theseus speaks in, and how",
    );
    // The user-level instruction file (theseus-wadu §1, theseus-3i6d1):
    // read live into the system block on every request, with the standing
    // of `[context] files` and no grant between it and the prompt. A
    // tool's `fs.write` to this one fixed, auto-discovered path would put
    // chosen text into every prompt, permanently, and block 3 is not a
    // `ContentItem`, so no injection label can ever be raised on it.
    put(
        state.join(crate::project_context::USER_FILE),
        OwnText,
        "the owner's instruction file, read into every prompt",
    );
    // The crash file each daemon's panic hook writes, and the directory
    // a start keeps every one in (`crash.rs`): a panic's message can
    // quote any text the daemon held.
    let crash = "a crash file: a panic's message can quote anything the daemon held, a secret too";
    put(crate::crash::file(state, "socket"), Secret, crash);
    put(crate::crash::file(state, "stdio"), Secret, crash);
    put(state.join(crate::crash::DIR), Secret, crash);
    // The key file of Theseus's own MCP server: whoever reads it is a
    // client of that server (2026-12-05).
    put(
        state.join(MCP_SERVER_KEY),
        Secret,
        "the key of Theseus's own MCP server: whoever reads it is its client",
    );
    // The work hosts' directory (issue 87): the daemon's private ssh-agent's socket, which
    // holds the hosts' keys, and the files that pin each host's key. No job reaches it.
    put(
        crate::hosts::dir(state),
        Secret,
        "the work hosts' directory: the ssh agent's socket and the pinned host keys",
    );
    put(
        canon("~/.config/op"),
        Secret,
        "the 1Password CLI's own sign-in",
    );
    // The token file the daemon was given, by flag or by environment, the
    // config note's last-known-good copy (theseus-2fo), and the config file
    // itself when the config is a file (theseus-3i6d1). The copy was floored
    // and its original was not, so `fs.write` reached `theseus.toml` at the
    // tool's own posture: everything the file governs -- every posture in
    // `[policy]`, the roots, `[sandbox] egress`, where each secret is read
    // from -- was defended only by the file's ownership, and a turn that can
    // be induced to write a value into it is governed by the value it wrote
    // at the next start. All three are named by the daemon, never by the
    // TOML, so a config cannot move itself off the floor. The token file is a
    // secret; a key Theseus was given is told rather than asked
    // (`policy::keys`, issue 116), and that is unchanged.
    if let Some(f) = &cfg.op_token_file {
        put(
            f.clone(),
            Secret,
            "the 1Password service-account token the daemon was given",
        );
    }
    for f in cfg.config_copy.iter().chain(&cfg.config_file) {
        put(
            f.clone(),
            OwnText,
            "the settings: the config file or its last-known-good copy",
        );
    }
    // The owner's second proof (issue 22): the authenticator's secret, in a
    // file of its own in the state dir, and the file it is written beside
    // before the rename. Nothing a tool does may read or write either; the
    // daemon alone does, and a code from the owner's app is typed into a
    // card's own form, never a turn.
    for p in crate::owner_proof::floor_paths(state) {
        put(
            p,
            Secret,
            "the owner-proof secret: the authenticator's key, or the file it is written to first",
        );
    }
    floor
}

/// The copies kept beside any of `floor`'s paths that are there now, by name
/// (`store-cold-*`, `bindings.toml.bak-*`), added to it: no L1 view shows them
/// either. The gate holds one made later by its name ([`in_a_copy`]). A copy
/// holds what its original holds, so it takes its original's class; a copy
/// named after a secret is a secret whatever else it is named after.
fn with_copies(floor: &mut Vec<Floored>) {
    for class in [Class::Secret, Class::OwnText] {
        let of: Vec<PathBuf> = floor
            .iter()
            .filter(|f| f.class == class)
            .map(|f| f.path.clone())
            .collect();
        for path in copies_beside(&of) {
            if !floor.iter().any(|f| f.path == path) {
                floor.push(Floored {
                    path,
                    class,
                    why: "a copy kept beside a floor path: it holds what its original holds",
                });
            }
        }
    }
}

/// L1's state for `cfg`, over the state dir in use ([`state_dir_in_use`]), as
/// the runtime builds it: `theseusd check` runs the self-test over the view a
/// job gets (theseus-gyin). It takes no directory, so that claim is true by
/// construction and not by the caller's care.
pub fn sandbox_for(cfg: &crate::Config) -> Sandbox {
    let (roots, mut floor) = guarded_paths(cfg);
    floor.extend(crate::lsp::own::floor(&state_dir_in_use(cfg)));
    Sandbox::new(&cfg.sandbox, &roots, &floor)
}

#[cfg(test)]
mod tests {
    use theseus_protocol::rsi::SelfMode;

    use super::{guarded_paths, state_dir_in_use};

    /// A config whose state dir is `state`. This is the **only** way a test
    /// can put the floor over a directory of its choosing now that neither
    /// floor function takes one: the floor reads `[server].state_dir` and
    /// nothing else (theseus-0h9f3, the owner's word of 2026-11-11 11:34).
    fn cfg_over(state: &std::path::Path) -> crate::Config {
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = state.to_string_lossy().into_owned();
        cfg
    }

    /// The self trees are a root only while `[self]` builds: mode act and a
    /// repo (theseus-pw1q.8), so a self session's file tools reach its tree.
    #[test]
    fn the_self_trees_are_a_root_only_while_self_builds() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/state");
        let trees = state.join("self").join("trees");
        let mut cfg = cfg_over(state);
        assert!(!guarded_paths(&cfg).0.contains(&trees), "mode off");
        cfg.self_improve.mode = SelfMode::Act;
        assert!(!guarded_paths(&cfg).0.contains(&trees), "no repo");
        cfg.self_improve.repo = Some("/nonexistent/theseus-guarded/repo".into());
        let roots = guarded_paths(&cfg).0;
        assert!(roots.contains(&trees), "act and a repo: {roots:?}");
    }

    /// Every store a daemon can serve is on the floor with the spool beside
    /// it, resolved the way the daemon resolves its own (theseus-0h9f3 L21).
    /// The literal names are asserted as words on purpose: this is the row's
    /// negative, so re-introducing the bare `state.join("store")` /
    /// `state.join("spool")` pair reds here as well as at the Core level
    /// (`tests_floor_stdio`).
    #[test]
    fn every_store_a_mode_serves_is_floored_with_its_spool() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/state");
        let cfg = cfg_over(state);
        let floor = guarded_paths(&cfg).1;
        for stdio in [false, true] {
            let store = crate::rpc::store_dir(state, stdio);
            let spool = crate::rpc::spool_dir(&store);
            assert!(floor.contains(&store), "stdio={stdio}: {store:?} {floor:?}");
            assert!(floor.contains(&spool), "stdio={stdio}: {spool:?} {floor:?}");
        }
        // The pair a `--stdio` daemon serves, by name. The floor named only
        // the socket pair before this row, so these two are the assertion
        // that was missing.
        //
        // ⚠ WRITTEN AS WORDS ON PURPOSE, AND LOAD-BEARING: THIS IS THE ONLY
        // PLACE THAT SAYS SO (theseus-rq78r, from the floor review's F2).
        // `rpc::STORE_DIR_NAMES` -- the list the floor above reads -- lives in
        // `rpc/mod.rs`, which is NOT in `scripts/keel-guard.py`'s
        // `KEEL_FILES`. So the floor's CONTENT is set in a file the keel does
        // not watch, while the assertions over it are in this file, which the
        // keel does. Which assertion carries which hazard was measured both
        // ways on 2026-11-11 against this tree, not reasoned about:
        //
        //   * NARROW the list (`[STORE_DIR, STORE_DIR_STDIO]` ->
        //     `[STORE_DIR]`): 5 red, 2 of them outside this file. Here the
        //     loop ABOVE reds first, at its `floor.contains(&store)`, because
        //     `rpc::store_dir` builds the stdio name from `STORE_DIR_STDIO`
        //     and NEVER from the list, so a narrowing desynchronises the two
        //     readers. THESE loops do not even execute -- the test is already
        //     over. (`the_floor_is_over_the_configs_state_dir_and_nothing_else`
        //     does catch it, by its own name list.)
        //   * RENAME the stdio store consistently, so both readers move
        //     together: 6 red, and now the loop above PASSES. THIS loop is
        //     what reds, with the `assert_eq!` in
        //     `the_daemons_store_name_is_one_the_floor_knows`.
        //
        // So the literal words are not a second way of catching a narrowing;
        // they are what pins the NAME, and in this file only the assertions
        // written as words do that. Deleting them to "stop repeating the
        // constant" would leave the store's name unpinned in the keel while
        // the list that holds it sits outside the keel. That is the `--stdio`
        // hole's own shape. Keep them, and keep them written as words.
        for name in ["store-stdio", "spool-stdio"] {
            assert!(
                floor.contains(&state.join(name)),
                "{name} is not floored: {floor:?}"
            );
        }
        // And the socket pair is still there: half a fix swaps one for the
        // other.
        for name in ["store", "spool"] {
            assert!(
                floor.contains(&state.join(name)),
                "{name} is not floored: {floor:?}"
            );
        }
    }

    /// The directory a config change keeps its copies and its restart's
    /// marker in is on the floor by its own name, not only as part of the
    /// store (issue 22): a rollback trusts what is in it.
    #[test]
    fn the_config_changes_directory_is_floored() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/state");
        let floor = guarded_paths(&cfg_over(state)).1;
        let dir = crate::config_change::write::dir(state);
        assert_eq!(dir, state.join("store").join("config-changes"));
        assert!(floor.contains(&dir), "{dir:?} {floor:?}");
    }

    /// The daemon cannot pick a store name the floor does not know: it
    /// resolves through `rpc::store_dir`, which joins a name out of
    /// `STORE_DIR_NAMES`, and the floor floors every name in that list. One
    /// list with two readers (theseus-0h9f3 L21).
    ///
    /// Its `assert_eq!`s name the two store directories as words, and that is
    /// load-bearing for the same measured reason as the literal loops in the
    /// test above -- see the ⚠ note there (theseus-rq78r). The
    /// `STORE_DIR_NAMES.contains` loop below is the half that catches a
    /// narrowing of the list; the `assert_eq!`s are the half that catches a
    /// rename.
    #[test]
    fn the_daemons_store_name_is_one_the_floor_knows() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/state");
        assert_eq!(crate::rpc::store_dir(state, false), state.join("store"));
        assert_eq!(
            crate::rpc::store_dir(state, true),
            state.join("store-stdio")
        );
        for stdio in [false, true] {
            let name = crate::rpc::store_dir(state, stdio);
            let name = name.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                crate::rpc::STORE_DIR_NAMES.contains(&name.as_str()),
                "stdio={stdio}: {name} is outside STORE_DIR_NAMES"
            );
        }
    }

    /// **The row's negative.** The floor is over `[server].state_dir` and
    /// over nothing else: two configs naming two directories floor their own
    /// and neither floors the other's. Neither floor function takes a
    /// directory any more, so there is no second channel for one to arrive
    /// by -- plant the `state: &Path` parameter back and this test cannot be
    /// written at all, which is the red the owner's word bought
    /// (2026-11-11 11:34; theseus-0h9f3).
    #[test]
    fn the_floor_is_over_the_configs_state_dir_and_nothing_else() {
        let a = std::path::Path::new("/nonexistent/theseus-guarded/a");
        let b = std::path::Path::new("/nonexistent/theseus-guarded/b");
        let floor_a = guarded_paths(&cfg_over(a)).1;
        let floor_b = guarded_paths(&cfg_over(b)).1;
        for name in [
            "store",
            "spool",
            "store-stdio",
            "spool-stdio",
            "bindings.toml",
            crate::project_context::USER_FILE,
        ] {
            assert!(floor_a.contains(&a.join(name)), "a: {name}: {floor_a:?}");
            assert!(floor_b.contains(&b.join(name)), "b: {name}: {floor_b:?}");
            // And nothing of the other directory is on either floor: a floor
            // over two state dirs at once is how the drift showed itself.
            assert!(!floor_a.contains(&b.join(name)), "a holds b's {name}");
            assert!(!floor_b.contains(&a.join(name)), "b holds a's {name}");
        }
    }

    /// The state dir the floor uses is the one the runtime resolves:
    /// `Config::state_dir()` **canonicalized**. Through a symlinked state dir
    /// the floor and the self-trees root are under the link's target.
    ///
    /// This is the drift that was representable before the parameter went:
    /// `toolrun::build_runtime` canonicalized before it called, and
    /// `theseusd check` passed `state_dir_in_use`'s uncanonicalized value, so
    /// the self-test's view and a job's view disagreed about this path --
    /// where `guarded.rs`'s own doc claims they are the same view.
    #[test]
    fn the_state_dir_the_floor_uses_is_the_one_the_runtime_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let canon = std::fs::canonicalize(&real).unwrap();
        let mut cfg = cfg_over(&link);
        cfg.self_improve.mode = SelfMode::Act;
        cfg.self_improve.repo = Some(dir.path().join("repo").to_string_lossy().into_owned());
        assert_eq!(state_dir_in_use(&cfg), canon, "the one resolution");
        let (roots, floor) = guarded_paths(&cfg);
        let trees = |d: &std::path::Path| d.join("self").join("trees");
        assert!(roots.contains(&trees(&canon)), "canonical: {roots:?}");
        assert!(
            !roots.contains(&trees(&link)),
            "the link's own path: {roots:?}"
        );
        assert!(floor.contains(&canon.join("store")), "floor: {floor:?}");
    }

    /// `sandbox_for` -- the public entry point `theseusd check` and the
    /// self-build tests call -- hides the floor of the config it is handed,
    /// and takes no directory of its own. Before this row those three callers
    /// each passed one, and two of them passed a directory the config knew
    /// nothing about.
    #[test]
    fn sandbox_for_hides_the_floor_of_the_config_it_is_given() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/sandbox-for");
        let hidden = super::sandbox_for(&cfg_over(state)).job_view().hidden;
        for name in crate::rpc::STORE_DIR_NAMES {
            let store = state.join(name);
            let spool = crate::rpc::spool_dir(&store);
            assert!(hidden.contains(&store), "{store:?} not hidden: {hidden:?}");
            assert!(hidden.contains(&spool), "{spool:?} not hidden: {hidden:?}");
        }
    }

    /// The owner's authenticator file is on the floor beside the token file
    /// and the config file, in both of its names (the file and the one it is
    /// written to before the rename), and no L1 view shows either. Its own
    /// name is written as a word on purpose: a rename of the file that moved
    /// it off the floor reds here.
    #[test]
    fn the_owners_authenticator_file_is_floored_and_hidden() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/proof");
        let cfg = cfg_over(state);
        let floor = guarded_paths(&cfg).1;
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        for name in ["owner-proof.json", "owner-proof.json.new"] {
            let path = state.join(name);
            assert!(floor.contains(&path), "{name} is not floored: {floor:?}");
            assert!(hidden.contains(&path), "{name} is not hidden: {hidden:?}");
        }
        assert_eq!(crate::owner_proof::FILE, "owner-proof.json");
    }

    /// Both daemons' crash files and the directory a start keeps them in
    /// are on the floor and hidden from every L1 view, each by its own name,
    /// written as words on purpose: a rename that moved one off the floor
    /// reds here.
    #[test]
    fn the_crash_files_are_floored_and_hidden() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/crash");
        let cfg = cfg_over(state);
        let floor = guarded_paths(&cfg).1;
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        for name in ["crash-socket.json", "crash-stdio.json", "crashes"] {
            let path = state.join(name);
            assert!(floor.contains(&path), "{name} is not floored: {floor:?}");
            assert!(hidden.contains(&path), "{name} is not hidden: {hidden:?}");
        }
    }

    /// The files that go into every prompt are on the floor and hidden from
    /// every L1 view (issue 23): the files `[context] files` names and both
    /// homes a soul has by default, each by its own name, written as words on
    /// purpose: a rename that moved a home off the floor reds here. The floor
    /// that a prompt file is judged against (`floor_without_prompt_files`)
    /// has none of them, or no prompt file could be changed by its card.
    #[test]
    fn the_prompt_files_are_floored_and_hidden() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/prompt");
        let mut cfg = cfg_over(state);
        cfg.context.files = vec!["/nonexistent/theseus-guarded/ctx/CONTEXT.md"
            .to_string()
            .into()];
        let floor = guarded_paths(&cfg).1;
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        let named = [
            std::path::PathBuf::from("/nonexistent/theseus-guarded/ctx/CONTEXT.md"),
            state.join("personas"),
            state.join("persona"),
        ];
        let without = super::floor_without_prompt_files(&cfg);
        for path in &named {
            assert!(floor.contains(path), "{path:?} is not floored: {floor:?}");
            assert!(hidden.contains(path), "{path:?} is not hidden: {hidden:?}");
            assert!(
                !without.contains(path),
                "{path:?} is in the floor a prompt file is judged by"
            );
        }
        assert!(
            without.contains(&state.join("store")),
            "the rest of the floor is"
        );
    }

    /// The floor's gaps of 2026-12-05 (Tabitha's ruling of 13:35): the MCP
    /// server's key file and the index beside each store are floored and
    /// hidden from every L1 view, each by its own name, written as words on
    /// purpose: a rename that moved one off the floor reds here.
    #[test]
    fn the_mcp_servers_key_and_the_index_are_floored_and_hidden() {
        let state = std::path::Path::new("/nonexistent/theseus-guarded/gaps");
        let cfg = cfg_over(state);
        let floor = guarded_paths(&cfg).1;
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        for name in ["mcp-server-key", "index", "index-stdio"] {
            let path = state.join(name);
            assert!(floor.contains(&path), "{name} is not floored: {floor:?}");
            assert!(hidden.contains(&path), "{name} is not hidden: {hidden:?}");
        }
    }

    /// A copy kept beside a floor path is the floor's too: a cold copy of a
    /// store, a bindings file's backups. Those there when the floor is made
    /// are on its list (and so hidden from every L1 view); the gate holds one
    /// made later by its name. A name that only begins the same way, or the
    /// same name in another directory, is not a copy.
    #[test]
    fn a_copy_kept_beside_a_floor_path_is_floored() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().canonicalize().unwrap();
        for d in [
            "store",
            "store-cold-20261112-2355-format58",
            "storefront",
            "x",
        ] {
            std::fs::create_dir_all(state.join(d)).unwrap();
        }
        for f in [
            "bindings.toml",
            "bindings.toml.bak-20261115-2322-notify",
            "bindings.toml.pre-voice",
            "bindings.tomlx",
            "x/store-cold-1",
        ] {
            std::fs::write(state.join(f), "").unwrap();
        }
        let cfg = cfg_over(&state);
        let floor = guarded_paths(&cfg).1;
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        for name in [
            "store-cold-20261112-2355-format58",
            "bindings.toml.bak-20261115-2322-notify",
            "bindings.toml.pre-voice",
        ] {
            let path = state.join(name);
            assert!(floor.contains(&path), "{name} is not floored: {floor:?}");
            assert!(hidden.contains(&path), "{name} is not hidden: {hidden:?}");
        }
        for name in ["storefront", "bindings.tomlx", "x", "x/store-cold-1"] {
            assert!(!floor.contains(&state.join(name)), "{name}: {floor:?}");
        }
        // By name, for a copy made after the floor was: inside one too.
        let held = |p: &str| super::in_a_copy(&state.join(p), &floor);
        for yes in [
            "store-cold-20261201-0101-format60/wal/0001",
            "store-stdio-cold-1",
            "store.bak",
            "spool.old/x",
            "bindings.toml.bak-2",
            "mcp-server-key.old",
            "index.copy/sock",
        ] {
            assert!(held(yes), "{yes}");
        }
        // A name that only begins the same way is not a copy: the crash
        // files' own control (`tests_floor_crash`) reads `crashes-old` as
        // before, and only a store's cold copy is named with a dash.
        for no in [
            "storefront/x",
            "store",
            "store.",
            "store-cold-",
            "store-old",
            "spool-cold-1",
            "crashes-old/crash-1000-42.json",
            "bindings.tomlx",
            "x/store-cold-1",
            "notes.txt",
        ] {
            assert!(!held(no), "{no}");
        }
    }

    /// A copy beside a prompt file is a file of its directory named as the file
    /// with a dot and more after it, and nothing else is.
    #[test]
    fn a_copy_beside_a_prompt_file_is_one_named_after_it() {
        let files = [std::path::PathBuf::from("/d/soul.md")];
        let beside = |p: &str| super::beside(std::path::Path::new(p), &files);
        for yes in [
            "/d/soul.md.1794074842741.bak",
            "/d/soul.md.new",
            "/d/soul.md.x",
        ] {
            assert!(beside(yes), "{yes}");
        }
        for no in [
            "/d/soul.md",
            "/d/soul.mdx",
            "/d/soul.m",
            "/e/soul.md.bak",
            "/d/sub/soul.md.bak",
            "/d/other.md.bak",
        ] {
            assert!(!beside(no), "{no}");
        }
    }

    /// Every floor path says which of the two kinds it is (issue 146), each by
    /// its own name, written as words on purpose: a secret moved to the own
    /// text, where a read is only told, reds here. The secrets are the key of
    /// Theseus's MCP server, the owner-proof secret and its temporary file, the
    /// work hosts' directory, the 1Password CLI's sign-in, the token file and the
    /// crash files; the own text is the history, the settings, the bindings
    /// file, the instruction file and the prompt files. No path is on the floor
    /// without a class and a reason.
    #[test]
    fn every_floor_path_is_a_secret_or_own_text_by_name() {
        use super::Class::{OwnText, Secret};
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().canonicalize().unwrap();
        let mut cfg = cfg_over(&state);
        cfg.op_token_file = Some(state.join("op-token"));
        cfg.config_file = Some(state.join("theseus.toml"));
        cfg.config_copy = Some(state.join("theseus.toml.lkg"));
        cfg.context.files = vec![state
            .join("CONTEXT.md")
            .to_string_lossy()
            .into_owned()
            .into()];
        let (_, floor) = super::classed(&cfg);
        let class = |name: &str| {
            let p = state.join(name);
            floor
                .iter()
                .find(|f| f.path == p)
                .map(|f| f.class)
                .unwrap_or_else(|| panic!("{name} is not on the floor: {floor:?}"))
        };
        for name in [
            "mcp-server-key",
            "owner-proof.json",
            "owner-proof.json.new",
            "store/mcp-oauth",
            "store-stdio/mcp-oauth",
            "hosts",
            "op-token",
            "crash-socket.json",
            "crash-stdio.json",
            "crashes",
        ] {
            assert_eq!(class(name), Secret, "{name}");
        }
        for name in [
            "store",
            "spool",
            "index",
            "store-stdio",
            "spool-stdio",
            "index-stdio",
            "store/config-changes",
            "bindings.toml",
            "AGENTS.md",
            "theseus.toml",
            "theseus.toml.lkg",
            "CONTEXT.md",
            "personas",
            "persona",
        ] {
            assert_eq!(class(name), OwnText, "{name}");
        }
        assert_eq!(crate::hosts::dir(&state), state.join("hosts"));
        let op =
            theseus_tools::paths::canonical_best_effort(&crate::config::expand("~/.config/op"));
        assert!(
            floor.iter().any(|f| f.path == op && f.class == Secret),
            "{op:?}: {floor:?}"
        );
        assert!(floor.iter().all(|f| !f.why.is_empty()), "{floor:?}");
        // The own-text list the gate reads is exactly the own-text class, and
        // every path of both classes is still what a job's view hides.
        let text = super::own_text_paths(&cfg);
        let all = guarded_paths(&cfg).1;
        for f in &floor {
            assert_eq!(text.contains(&f.path), f.class == OwnText, "{f:?}");
            assert!(all.contains(&f.path), "{f:?}");
        }
    }

    /// A copy kept beside a floor path takes its original's class (issue
    /// 146): a store's cold copy and a bindings file's backup are own text, a
    /// crash file's or the MCP key's copy is a secret, and the copies of both
    /// stay hidden from every L1 view.
    #[test]
    fn a_copy_takes_its_originals_class() {
        use super::Class::{OwnText, Secret};
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().canonicalize().unwrap();
        for d in ["store-cold-20261221-format60", "crashes.old"] {
            std::fs::create_dir_all(state.join(d)).unwrap();
        }
        for f in ["bindings.toml.bak-1", "mcp-server-key.bak", "AGENTS.md.new"] {
            std::fs::write(state.join(f), "").unwrap();
        }
        let cfg = cfg_over(&state);
        let (_, floor) = super::classed(&cfg);
        let hidden = super::sandbox_for(&cfg).job_view().hidden;
        for (name, want) in [
            ("store-cold-20261221-format60", OwnText),
            ("bindings.toml.bak-1", OwnText),
            ("AGENTS.md.new", OwnText),
            ("crashes.old", Secret),
            ("mcp-server-key.bak", Secret),
        ] {
            let p = state.join(name);
            let f = floor.iter().find(|f| f.path == p);
            assert_eq!(f.map(|f| f.class), Some(want), "{name}: {floor:?}");
            assert!(hidden.contains(&p), "{name} is not hidden: {hidden:?}");
        }
    }
}
