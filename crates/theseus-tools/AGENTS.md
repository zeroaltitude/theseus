# theseus-tools

Toollets (spec §3.23, §3.24): small, typed, in-process tools behind one contract (`Tool`, in `src/lib.rs`). Read by
theseus-core, whose `toolrun.rs` runs every call as a kernel action, and by theseus-sandbox.

Key modules: `fs.rs`, `fs_stat.rs`, `git.rs`, `git_status.rs`, `git_show.rs`, `time_wait.rs`, `proc.rs`, `paths.rs`, `sys.rs`. Read by: core.

- `rx.rs` (theseus-f2r2b): `is_match`, a regular expression match with a size limit, for a pattern a person or a model wrote outside this crate (a watch's `matches`).

## What's here

- `src/lib.rs`: the contract. A toollet parses and checks its input (`plan`), names the paths or argv it will touch
  so the gate can read intent, and runs in process (`run`), or describes a job for the wrapper (`proc.run` only). Its
  output is text for the model plus a structured `meta`. `Backend` says where a call runs.
- `src/fs.rs` (`fs.read`, `write`, `edit`, `patch`, `glob`, `grep`, `list`), with its line-ending helpers in
  `src/fs_lines.rs` (`lf_regions`, `splice_lf_regions`, `is_all_crlf`, `to_crlf`) and its shared walk in
  `src/fs_walk.rs` (`walk_builder`, `walker`, `not_walked`), `src/git.rs` (`git.diff`, `git.log`,
  through gitoxide, no git CLI), `src/text.rs` (`text.diff`), `src/proc.rs` (`proc.run`, the escape hatch), and
  `src/image.rs`.
- `src/fs_stat.rs` (`fs.stat`) and `src/sys.rs` (the owner's amendment to #230, 2026-12-05; `docs/design/safe-tools.md`): what is
  at one or more paths without reading them as text. A file's kind, size, modified time, mode and, for text, its lines, counted through
  `Limits::line_bytes` (16 MiB) and the call's `call_bytes` (64 MiB); a directory's entries and total size by a walk that stops at
  50,000 entries or 3 s; the filesystem's free and total space (`sys::space`, `statvfs`). A cut count says "at least" and which limit;
  a missing path is answered, not refused; a FIFO, socket or device is described and never opened; the floor is never entered and is
  counted as left out. `sys.rs` is the one place that words a size, a count, a moment and its age. It also reads the machine for
  `proc.list` and `host.info` (core's `look/machine.rs`) and this process's own memory for `look.theseus`'s `process` part (`own_rss`
  from `/proc/self/stat`, `own_peak_rss` from `getrusage`): never a process's environment, and a test holds the source to that.
- `src/git_status.rs` (`git.status`; the same amendment): the branch (or the commit a detached head is at), its upstream with
  the commits ahead and behind (counted to 10,000, `branch_remote_tracking_ref_name` maps the config's remote and merge ref
  through the remote's fetch refspecs), a merge, rebase, cherry-pick, revert or bisect in progress, and the staged (index
  against the head's tree), unstaged (working tree against the index: git's stat shortcut, then the bytes to 4 MiB as
  `git_state` reads them; `?` is a changed stat on a file too large to compare), untracked (a walk that honours `.gitignore`
  and `.git/info/exclude`, never the global ignore file; a directory with nothing tracked is `dir/`; a nested repository is
  `dir/`) and conflicted (index stages 1 to 3) files. It reads under the same rules as `git.diff`: the root's part of a larger
  repository, no path on the floor (counted as left out), and it never writes, refreshes the index or runs a hook. A group lists
  `max` files (50, at most 500) and says how many more; a scan that meets its time or entry limit says so. Renames are an
  add and a delete, a mode change is not seen, and a checkout that converts line endings can show a file as changed.
- `src/git_show.rs` (`git.show`; the same amendment): one revision. A commit's hash, parents, author and date (and the committer
  when it is someone else), its message (60 lines, 6,000 characters) and its stat against its first parent (a merge says so; a
  root commit is against the empty tree): the stat covers 300 files and says how many more, `diff` adds the diff to 40,000
  characters (one file's to 8,000), whole files first, with the `git_diff` call that reads the rest; or `file` at the revision as
  `fs.read` gives a file, numbered, in a window (`offset`, `limit` to 2,000 lines, the footer that names the offset to read
  on), over a blob of at most 16 MiB (its size is read first), a binary, a link and a submodule said in words. The floor and the
  root are checked before a blob is read, in history too (`Repo::check`); what it left out is counted.
- `src/time_wait.rs` (`time.wait`; the same amendment): a bounded pause, as the job tools are: its schema and plan are here and the
  core runs it (`toolrun/time_wait.rs`), since it hears a person's message through the turn's session (`Steer`), which ends it at
  once. It waits `secs` and at most `[tools] job_wait_max_secs`, and says when it cut the ask; `why` is the plan's summary. Its
  family is `time`, which `tools_defer::family` puts in `commands`.
- **What a search holds is bounded** (issue 150, `grep_files.rs`): `fs.grep` streams its walk, at most 4,096 files
  listed ahead for borrowed cores, and gives each searcher's buffer a limit of 4 MiB. **No file is skipped for a longer
  line** (issue 151): it is searched again in pieces that overlap by 64 KiB (`grep_long.rs`), and its match is shown cut.
  Never collect the walk, and never build a searcher without `Search::searcher`.
- **Nothing is left out of a search unsaid** (issue 151): the scope line names the `all` switch, a binary file searched
  only to its first NUL byte, a link not followed, a path that could not be read, and lines searched in pieces
  (`grep_files::Missed`, for `fs.grep`, `fs.glob` and `fs.list`).
- **A search's rows are masked before they are cut or numbered** (`grep_rows.rs`), as `fs.read`'s are: a value that spans
  lines, or that a long line's cut would fall through, is masked in a window of the file read again around the row, with
  no way around it: a row that cannot be is withheld.
- **The file tools' walk and line endings.** `fs.glob`, `fs.grep` and `fs.list` share one `all` flag and one walk
  (`walk_builder`): "ignored" is `.gitignore`, `.ignore`, parents and `.git/info/exclude`, the global gitignore is
  never read, hidden files are skipped, and `.git` is never walked, with or without `all`. `fs.edit` matches a quote
  that is not found as given against a file with CRLFs with each quoted newline reading either ending
  (`lf_regions`), and writes each replacement with its region's own endings: its newlines take them in order,
  any beyond take the region's last (`splice_lf_regions`). `fs.patch` converts only an all-CRLF file (`is_all_crlf`).
- **What `fs.read` reads**: text with line numbers; an image as an image (`Media::Image`); a PDF as its pages,
  `pages` (`3`, `3-5`, `21-`), up to 20 a read and the first 20 without one, cut out as a PDF of their own with
  their text (`Media::Pdf`, through theseus-files' capped converter; `pdf_pages` in `src/docs.rs`, which
  `http.fetch` and `file.read` share; theseus-c9l6); a document (Word, Excel, PowerPoint, OpenDocument, EPUB, RTF, a
  notebook) as its text by section, and an archive as its list, `pages` counting sections (`docs::read_doc`). A
  PDF may be 32 MiB, any other file 16, whole. A text file over 16 MiB is read by window when the call gives
  `offset` or `limit` (`src/fs_window.rs`, theseus-ywdd): lines streamed from the start, the scan bounded at 256 MiB
  (`MAX_SCAN_BYTES`, about 0.2 s warm), the window's bytes at `max_read_bytes`, each line kept to 8 KB while it is
  scanned. The scan bound ends a line too, so a file of one huge line costs the bound, not the file. A head with a
  NUL, an image, or a kind `theseus_files::kind::sniff` names (archive, document, notebook, RTF) gets the old
  refusal, worded for whether the call asked for a window. A read returns at most `FS_READ_MAX_CHARS` (100,000,
  `src/fs_read_cap.rs`, theseus-v73m): its window stops at the last whole line that fits, with the footer that names
  the next offset, never a hole; the runtime cuts it at the same cap the same way (`Tool::result_max_chars`). The
  window's scan bound holds at a line's end, not at the reader's buffer's edge. The runtime stores what a tool returns in the blobs (`run_with_media`, and
  `run_async_with_media` for an async tool).
- **The stale edit** (theseus-w2cs; `src/reads.rs`, `src/fs_stale.rs`, the rule in `docs/design/stale-edit.md`): a
  returning `fs.read` notes the state the file was in (its length and mtime, never a hash), and `fs.edit` and
  `fs.patch` refuse a write to a file that changed since — **only where a note exists**; no note is never a refusal,
  and a write moves a note it finds on but creates none. A `ToolCtx` with no `reads` board notes and checks nothing.
- **`proc.run`'s `steps`** (theseus-7gir.3): a batch in place of `argv`, exactly one of the two, at most
  `MAX_STEPS` (16). `Tool::steps` gives each step as the call it would be alone (the gate judges each), and
  `Tool::jobs` each step's job, every directory checked before the first starts; the plan's `steps` holds each argv.
- **A job's handle** (theseus-n8gk): `proc.run`'s `background: true` (one program, never `steps`), and `src/jobs.rs`,
  the schemas and plans of `job.read`, `job.wait` (reads) and `job.stop` (a run). Their plans read the input alone;
  the core finds the job in the calling session, makes `job.stop`'s plan the job's own run, and runs all three.
- `src/change.rs` (theseus-z6au): what a file tool changed, as a diff. `fs.edit`, `fs.write` and `fs.patch` put
  `meta["diff"]` (a `ToolDiff`: relative path, counts over the whole diff, 16 KB cap) beside their text, and `preview`
  makes the same diff for a question from the file as it is when the call is planned (`edit_after` is the edit's
  replacement, so the two cannot drift). The text is not yet scrubbed: the runtime scrubs it (core's `tool_words`).
- `src/recount.rs`: `fs.patch` rewrites each hunk header's lengths from its body before diffy parses it
  (theseus-inw), keeping its starts, so diffy still checks the context; an empty line inside a hunk is blank context,
  and the empty lines that end it are its end unless its header counts them.
- `src/paths.rs`: path resolution the gate can trust: lexical normalization first, then the symlinks of the longest
  prefix that exists. `src/net.rs`: which addresses are not public (the one classification: the core's resolver
  and L1's proxy both read it, since 18c), and an egress list's entry, `Allow` (`host:port`, a glob on the host).

## Invariants

- **Native first** (§2, NATIVE FIRST). A new capability is a toollet: typed input, structured output, no shell
  parsing, no `PATH` dependence. `proc.run` is the escape hatch, and the ledger counts it as one.
- **The gate judges a path after it resolves**: `..` and symlinks never climb out of a root unnoticed.
- **The git tools stay under the roots** (Item 22). A root inside a larger repository reads only its own part;
  a `core.worktree` outside the roots is refused; every path a diff reads is checked, in the working tree and in
  history. A symlink's content is its target's path, never what it points at (Item 13).
- **Results tell the truth** (Item 21; §3.24). A capped result says what it left out, and `rest` gives the tool's
  own way to get it: a range where the tool takes one, else a narrower call. A listing (`fs.glob`, `fs.grep`,
  `fs.list`) ends with its scope and what it left out.
- **`fs.patch` refuses a deletion that doesn't show every line it removes.**
- **A tool reads only regular files, through a cap** (review 2's R9): `fs::read_regular`, never `fs::read`. A FIFO,
  a socket, or a device is refused by name, since a read of one waits for a writer and holds a pool core and a
  thread for as long as it waits. It is opened without blocking and checked again once open.

## Tests

- Each module's tests. A new reader of outside text also gets property tests, as core's readers have
  (`tests_outside_text.rs`, Item 13).
- A fixture that runs the git CLI sets `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`, so it never
  inherits the operator's config: a global `commit.gpgsign` once failed the gate with a locked agent (Item 7).

## Traps

- A tool's wire name replaces each dot with an underscore (`fs.read` is `fs_read`), by the provider's tool-name rule.
- A new tool also takes its line in the config template's `[policy.tools]`, and its posture shows on every surface.
