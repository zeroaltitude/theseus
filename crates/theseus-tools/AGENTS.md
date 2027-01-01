# theseus-tools

Toollets (spec §3.23, §3.24): small, typed, in-process tools behind one contract (`Tool`, in `src/lib.rs`). Read by theseus-core, whose
`toolrun.rs` runs every call as a kernel action, and by theseus-sandbox.

Key modules: `fs.rs` and its parts, `fs_walk.rs`, `grep_files.rs`, `git.rs`, `git_status.rs`, `git_show.rs`, `proc.rs`, `jobs.rs`, `paths.rs`, `net.rs`, `change.rs`, `reads.rs`.

## Rules

- **Native first**: typed input, structured output, no shell parsing, no dependence on `PATH`. `proc.run` is the escape hatch.
- **`plan` names every path and argv a call will touch**: the gate reads nothing else.
- **A path is judged after it resolves** (`paths.rs`): `..` and a symlink never climb out of a root unnoticed. A path goes through no
  other function.
- **The git tools stay under the roots**, in the working tree and in history; a symlink's content is its target's path.
- **A tool reads only regular files, through a cap** (`fs::read_regular`, never `fs::read`): a FIFO waits for a writer and holds a core for ever.
- **Results tell the truth**: a capped one says what it left out, and `rest` how to get it; a listing ends with its scope. Nothing is left out of
  a search unsaid (`grep_files::Missed`).
- **What a search holds is bounded**: never collect the walk, never build a searcher without its limit. One grep once took the machine's memory.
- **A search's rows are masked before they are cut or numbered** (`grep_rows.rs`): a cut secret no longer matches the mask.
- **One walk** (`walk_builder`) for `fs.glob`, `fs.grep` and `fs.list`: a second one ignores other files.
- **`fs.patch` refuses a deletion that doesn't show every line it removes.** An edit is refused on a file that changed since it was read, only where a
  read was noted (`docs/design/stale-edit.md`).
- **`change.rs` makes a question's diff and a result's**, so what he approved is what is written. Its text is not yet scrubbed.
- **Which addresses are not public is `net.rs` alone**: the core's resolver and L1's proxy both read it.
- **A pattern a person or a model wrote goes through `rx.rs`**, with its size limit.

## Tests and traps

- A reader of outside text gets property tests. A fixture that runs git sets `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`.
- A tool's wire name replaces each dot with an underscore (`fs.read` is `fs_read`).
- A new tool takes its line in the config template's `[policy.tools]` and its family in the core's `tools_defer/family.rs`.
