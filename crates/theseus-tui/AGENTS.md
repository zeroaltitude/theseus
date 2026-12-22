# theseus-tui

`theseus-tui`, the terminal UI (design `stage2` §2.9; theseus-7yx, steps 10b to 10f): every session of a running
`theseusd` in one sidebar, with its task trees; the queue of what needs you, answered inline; and the session in
focus, with its history and its input line. A client like the CLI, over the same socket: it links theseus-protocol
and the CLI's library (`theseus_client`), never the core. An installed binary of its own (`tool` in its manifest),
which `theseus tui` execs.

Key modules: `run.rs` (the loop), `app.rs` (no I/O), `board.rs`, `ui.rs`, and `chat/` (the inline conversation). Read by: `theseus tui` and `theseus chat` (and bare `theseus` on a terminal), which exec it.

## What's here

- `src/main.rs`: the arguments (`--socket`, `--notify`), raw mode and the alternate screen, the signals that end
  the loop as a quit does (`ending_signals`: SIGTERM, SIGHUP, SIGINT and SIGQUIT), and the loop's start.
- The daemon's own work (theseus-jn17m): at each connect the TUI asks `work.watch` for `system` alone
  (`Purpose::System`), keeps the `Theseus` root's views by the position rule from `work.changed`, and the header says the
  root closed (`⚙ importing 41/120`, else `⚙ Theseus · 2 done, 1 failed`: `work_system::collapsed`). A system job's
  failure or long end (an Inform) is a line in the footer, never a ring.
- `src/term.rs`: the TUI's own terminal modes, focus events and bracketed paste: on when the loop starts, off on
  every way out (a quit, an error, a signal, and a panic's hook) (theseus-8hcg).
- `src/run.rs`: the loop. One connection, read in one `select!` with the terminal's events (read on a thread of
  their own) and one deadline; reconnecting with backoff; the frame clock.
- `src/app.rs`: the state and every change to it (keys, the daemon's messages, answers). It does no I/O: it returns
  the requests to send.
- `src/horizon.rs` (theseus-nuhsz): the Horizon section under the task tree (`ui::sidebar` gives it up to a third of the sidebar's
  height, none while nothing is ahead). The TUI sends `work.watch {limit: 0}` at each connect (and after `events.lost` names the
  `work` stream), keeps the future views by the position rule from `work.changed`, and draws `theseus_client::render::horizon`'s
  compact rows. `H` gives the section the keys (`Mode::Horizon`): `j`/`k` move, `z` snoozes a reminder (`wake.snooze`), `p` pauses
  or resumes a reminder or a routine, `r` runs a routine now, `x` cancels a reminder, a watch or a deferred task (a routine says
  to pause it or `theseus routine rm`), enter opens a routine's conversation, esc/`H`/tab leave; a key that does not fit the row
  says so and sends nothing. No timer of its own: the local midnight moves a reminder from This week to Today at the next draw.
  Tests: `src/tests_horizon.rs`.
- `src/clear.rs` (issue 139, `docs/design/list-clear.md`): `x` clears the row under the cursor (`list.clear`; a done task by its
  execution, a quiet session by its id; any other row refused in words first), `X` the bulk prompt (`Mode::Bulk`: the count, N days
  typed, one confirm), `C` the cleared rows (`Only::Cleared`), `u` there brings one back (`list.unclear`). `Board::hidden` leaves out
  a view with `cleared_at_ms` and the rows under it, but a row that needs you or works shows with its ancestors; `tally` and `queue`
  skip them. Tests: `src/tests_clear.rs`.
- `src/new_task.rs` (theseus-7oq0w): `N` opens a one-line prompt for a brief; enter sends one `task.start` under the
  conversation the cursor is on (Home when it is on a task or on nothing), with no model turn, and esc starts nothing.
  `Mode::NewTask`, `App::brief`, `Purpose::NewTask`. Tests: `src/tests_new_task.rs`.
- `src/one_turn.rs`, `src/glyph.rs` (theseus-ikw4p): top-level conversations that are idle (ready or idle), have one turn or none, no tasks and no
  question, and were last active over an hour ago fold into one row at the foot of the sidebar, `▸ 4 one-turn conversations`; enter on it
  opens it (`▾`) and again closes it (`App::one_turn_open`; the whole tree only, a filter or a level key shows what matches). `N`'s prompt says
  where the task goes (`new task under Home: …`, `… under <title>: …`), and a `/` filter puts the cursor on its first matching row. A failed
  task the owner dismissed reads `✗ … · dismissed` (`Row.dismissed`), never done. `glyph::tidy` is the one function outside text
  (titles, names, labels, a pane's lines) passes through before it is drawn: it drops U+FE0E, U+FE0F and U+200D, because the TUI counts `⚙️`
  two cells and tmux one, and every cell after it on the row lands one off. Tests: `src/tests_board_edges.rs`.
- `src/board.rs`: the board. Views applied by the position rule, titles, the questions, the rows and trees, and the
  queue.
- `src/work.rs` (theseus-k2vca): what `work.watch` says of each session (the position rule, the jobs under them) and
  the words of a sidebar row: `job 2:14 of usual 2:40 · said`, `model 0:31`, `asks: …`, `failed 15:13: why`, `paused`
  and the plan's `step 3 of 5` first, the spend against the usual (`$0.40 of ~$1`) and the time left last (theseus-ypnxt.2, theseus-31pgz); the title is cut before the doing. `executions.watch` stays the board's feed (the questions, reminders
  and `confirm.resolved` ride it, not `work.watch`); this is the overlay that words the rows, and a daemon without
  `work.watch` leaves `live` false so rows say their labels as before. A row's words are used only when the work view's
  level equals the board's. A finished task's first report line shows under its row (`◆` until seen). The header
  counts `● needs you · ◐ working · ✗ failed · ✓ done`; the window title counts needs-you alone (`theseus ●1`; a
  failure is counted apart). Elapsed times repaint on the wall minute (one deadline in `App::deadline`), never each second.
- `src/ui.rs`: drawing into a ratatui buffer. Nothing here changes the app.
- `src/styled.rs` (theseus-rn7s): the pane's rows. A run of `Reply` lines is one reply, drawn whole with the CLI's
  markdown renderer (`theseus_client::render::md`) at the pane's width and turned into ratatui spans here; every
  other line wraps as before. A history reply is a header line (`[time] model:`, `Plain`) and its text as `Reply`
  lines. The reply streams in raw lines and is redrawn at each frame, so a half-typed `**` shows as typed until it
  closes. Test: `src/tests_markdown.rs`.
- `src/follow.rs` (theseus-e1hu4): the follow pane. `l` on the session under the cursor finds its running job
  (`action.list {execution_id, unsettled}`), peeks it (`work.peek`) and follows from the peek's end (`action.output`);
  chunks and the end arrive as notifications and `esc` sends `action.unfollow`. `Follow` is the pane's pure state
  (a bounded tail of lines, an open line, the next byte expected, a gap said as `-- N bytes skipped --`); `events.lost`
  naming the job's stream, and a reconnect, peek and follow again. Its header says `job 0:05 of usual 0:31`. The
  sidebar's own row words are `tui-rows`'. Tests: `src/tests_follow.rs`.
- `src/detail.rs` (the focused session's history and events, as the CLI's `render` lines; its newest 200 nodes first, then, when a scroll reaches the first line held, the next older page by `session.history { before }`, `Purpose::Older`, one read out at a time, within the pane's 5,000 lines: theseus-kym3; tests `tests_older.rs`), `src/card.rs` (a
  question's card), `src/notice.rs` (a re-export: the notices, their delivery and the toast are
  `theseus_client::notify`, shared with `theseus status --watch`; the TUI keeps the viewer in `app.rs`). `--notify`
  is `auto` (default: a Windows toast under WSL, OSC 9 where known, else the bell), `toast`, `bell`, `osc9`, `osc777`
  or `off`; without the flag the daemon's `[tui] notify` (read from `health`) says (theseus-f0bi9). Done until seen is `theseus_client::seen`, shared with the CLI.
- `src/selfview.rs` (theseus-pw1q.19): the self view, `L` (`l` is the follow pane's): a pane over the whole body with the switch's state in the CLI's
  words (`render::self_state_line`), "Self-improvement is off. Nothing has run." while `[self] mode` is off, the day's
  and the newest branch's spend (`SelfLogResult.budget`, wide screens only), and the last 20 `self.log` rows, newest
  first, one line each (time, kind, what, cost, undo); enter shows the picked row whole, esc goes back, then closes. A
  screen under 100 columns folds to the state and the newest five. It reads `self.log` when it opens and again on an
  event it already hears (an execution that changed state, a task, a question), one read at a time and a second wanted
  meanwhile made when the first lands: no timer. The switch's move from any surface is `self.changed`; a row with no execution
  beside it (a night's exam pass) shows at the next such event or when the pane is opened again. Tests: `src/tests_self.rs`.
- A reply's citations (theseus-ejdk): `Detail::history` draws a page's cited replies with numbered marks and the
  footnote block under them (`session.history`'s `cites`, the CLI's `render::cite`), and `Detail::cited` does the same
  for a turn this TUI sent, from its `turn.submit` answer's `cites`; a reply another surface's turn streams in stays
  raw until the history is read again. Tests: `src/tests_cite.rs`.
- The owner's standing records (theseus-slvl.4; `src/standing.rs`): a `📌 N` pill in the header, the live records that hold
  in the focused session on this surface (`standing.list {session_id, surface: "terminal"}`: asked when a session is
  focused, after a turn of this TUI's, at a reconnect and when `p` opens the list), and `p`, a box over the body with a
  line a record (id, kind, scope, text) that any key closes. Nothing polls; an older daemon's refusal says nothing.
  Tests: `src/tests_standing.rs`.

- `src/task_return.rs` (theseus-mu0e6): inspect, join and return for a task's pane. A task's header is a breadcrumb (`task a1b2c3 of
  <parent> · p parent · I inspector`); `p` or Backspace focuses the parent conversation (in a conversation `p` is still the standing
  records' key); `I` asks `turn.inspect` for the pane's newest turn (`Detail::turn`) and prints the link; the input line's prompt says
  `task a1b2c3 reads it at its next step>` and a sent line adds `↪ the task reads this at its next step`. A message for a task that has
  reported (`ended_task`, by `theseus_protocol::work::joinable`), or one the daemon refuses because the task ended as it left
  (`Purpose::SubmitTask`), goes to the parent with `task_redirect_line`, and the pane follows it. Tests: `src/tests_task_return.rs`.

## The chat (theseus-cyha)

`theseus-tui chat [SESSION]` is a second mode of this binary: an inline conversation in the current directory, which
bare `theseus` on a terminal and `theseus chat [SID]` exec (the CLI's `chat_cmd.rs`; a pipe or any argument keeps the
usage text and exit 2). It is **inline and append-only**: a finished line is written once into the terminal's own
scrollback (so search, copy and scroll work as always, in tmux too), and only the dock at the bottom is ever redrawn.
It uses no ratatui `Terminal`: `chat/screen.rs` writes the bytes (cursor up to the dock's first row, erase down, the
new lines, the dock again, in synchronized-output mode 2026).

- `chat/state.rs`, `events.rs`: the state and every change to it, no I/O (as `app.rs`). A key, a paste, a daemon message
  or the clock goes in; requests come out as `Effect`s and finished lines in `Chat::out`. A turn's events (the session's
  alone, whoever sent the turn) become dock rows while they run and one scrollback line when they end; a turn is ended
  once however it is told (`turn.ended` or `turn.submit`'s answer).
- `chat/keys.rs`: the one key map (`Action`). `chat/commands.rs`: the one command registry (`COMMANDS`; `/help`,
  `/quit`; a debug build also has `/panic`, the test that proves the panic hook). A later row adds an entry and its
  handler in a module of its own. `/` lists them, filtered as you type.
- `chat/planning.rs` (issue 153): a loop that calls tools prints its words on one dim row, `/planning` prints the last turn's whole,
  and what the turn's result does not call planning is printed as the reply. The full screen folds them in its pane (`Tag::Planning`,
  `detail.rs`, `styled.rs`; `v`).
- A turn's end prints `  inspect <url>` under its line when the result carries a link (theseus-x9swu), and `/inspect` says the
  last one again (`Chat::last_inspect`).
- `chat/dock.rs`: the dock's rows, from provider functions (`ABOVE_INPUT`: the live line, calls in flight, a question,
  a notice) a later row adds to (cli-tasks puts its task rows there), the input, the command list, and the status line
  as a list of `Segment`s (mode · directory · model · cost; the lowest `keep` goes first when it is too wide).
- `chat/rewind.rs` (theseus-23rk): Esc Esc on an empty line while no turn runs (`Chat::rewind_escape`; a single Esc during a
  turn is chat-ask's stop and is not bound) asks `files.changes` and opens the picker in the dock (`rewind::rows`, a
  provider in `ABOVE_INPUT`): each of your messages with its time and `tides.py +1 −1` or `no file changes`; Enter, then
  `f` (`files.restore`, then `session.fork` at `fork_at`), `c` (fork only) or `o` (restore only), Esc never mind. After
  a fork the chat goes on in it: the screen is cleared (`screen::CLEAR`, a finished line written raw), the fork's
  history is read and shown, and the message is back in the input. The first message has no node before it, so `f` and
  `c` refuse it. Tests: `chat/tests_rewind.rs`.
- Program status (issue 78; `docs/program-status.md`): the chat tells a terminal that reads OSC 7501 what its conversation is doing.
  `Runner::reporter` (`theseus_client::program_status`) is off in a test and in the binary where colour is and stdout is a terminal
  (`Cfg.color`, `stdout().is_terminal()`); the runner feeds it each daemon message of the conversation's own session
  (`Chat::main_session`, so a task shown in a view is not the conversation), a `turn.submit` answer, the conversation's
  `session.history` answers (`Runner::seen`, `report_seen`: an open as it is, a recovery only once the chat accepted it, as
  `reconcile.rs` decides), the owner's stop (`Purpose::Stop`: idle at once; a `turn.failed` of class `stopped` that follows is no
  error), the board's views after every message (a record for each running task and job), and `finish` clears it. It writes the
  bytes with `Runner::write`, beside the frames. Not the board (`theseus tui`). Tests: `chat/tests_program_status.rs`, the rig's
  `Rig::with_all`.
- A Rex act told on the owner's own `notify` line (issue 138, `docs/rex.md`): a `policy.notified` of the
  conversation's own session with `by: rex` prints `! rex.type runs without asking, as your ... says:`, every line
  of its summary (the card's words) whole through `hard_wrap`, and `should have asked: theseus policy tighten ...`
  (`events.rs::told`). Any other `policy.notified` prints nothing in the chat, as before. Test:
  `chat/tests.rs::a_told_rex_act_shows_its_cards_words_whole`.
- `chat/render_seam.rs`: the one place a reply and a tool call are worded: `reply_lines` is term-render's markdown
  renderer, `tool_line` tool-words' `summarize`; nothing else renders text.
- `chat/editor.rs`: the multi-line input (Ctrl-J, Alt/Shift-Enter, `\` then Enter), this directory's history
  (a file of its own under `$XDG_STATE_HOME/theseus/history/`, named for the directory's last component and an FNV-1a
  hash of its path, `chat/env.rs`; a directory with no file yet reads the one file of before, `chat-history.json`, and
  never changes it), and the folded paste: more than 5 lines is one chip
  (a private-use character in the buffer, written back whole by `take`), so the whole message is one `turn.submit`.
- `chat/run.rs`: the loop, as `run.rs`: quiet by construction (a deadline only while something runs: the dock's clock
  at 10 Hz, the banner's 250 ms wait, a notice), at most 30 frames a second. `chat/guard.rs`: raw mode and bracketed
  paste on, put back on every way out; on a panic the hook alone does it (`Drop` skips it, as a release build's abort
  would).
- It does one `session.open` ({dir}) and one `session.watch` at start (and `session.list {n: 100}` for the banner's last
  conversation here); `theseus chat SID` reads `session.list` to find the session, then `session.history` once.
  A message typed before the session opens is held and sent once it does. `session.typing` goes once per idle spell.
- chat-ask (theseus-wy6v.1): `chat/ask.rs` shows a question in the input's place (the call in words, the hunk through
  `chat/diff.rs`, who asks, the expiry, the keys of `keys::ASK_KEYS`, one table: y n v t a e) and answers with
  `action.confirm`, author `theseus chat`; the keys work only with the line empty and the focus on the question (Esc
  goes back to typing, Tab back to it). `chat/stop.rs`: Esc during a turn sends `execution.stop` with `keep_jobs`
  (jobs that went to the background run on) and the transcript says what was verified. `chat/queue.rs`: a message
  typed while a turn runs waits in the dock, ↑ pulls it back, Ctrl-Enter stops and sends; it goes when the turn ends
  (steer-queued will deliver it into the turn: only `release_queue` changes). Tests: `chat/tests_ask.rs`.
- **Coming back** (theseus-6yka). `theseus -c` (`theseus-tui chat -c`) asks `session.list {dir, n: 50}` and continues
  the directory's most recently active conversation (`chat/reopen.rs`: `last_here`: a conversation, with a turn, not
  retired, `started_on` not `discord`, so never a task's, a DM's or a shared place's); with none it says so and opens
  a new one. `theseus -r` (`chat -r`) asks `session.list {dir, n: 200, with_text}` once and shows the picker
  (`chat/picker.rs`, in the dock in place of the input): typing filters the list in memory (every word of the query in
  the title, labels, directory, or the words of the first and last message and of the newest prompts; no request, no
  model), up/down choose, Enter continues it, Tab reads and shows every directory's (`session.list {n: 1000,
  with_text}`, once), Esc clears the query and then opens a new conversation, Ctrl-D leaves. The chosen conversation's
  `session.history {n: 500}` is replayed through the transcript's own lines (`events.rs::history`): the last 30 turns
  (`reopen::window`; a message over 6 lines is shown folded, its last lines kept), older turns one line, `N earlier
  turns · /history shows them`, which `/history` answers a page back (`before` the first replayed node). Leaving
  prints `theseus -c` and `theseus chat END`. Tests: `chat/tests_reopen.rs`, `picker.rs`'s own.
- **Tasks** (theseus-mnd9g; `chat/tasks.rs`, `chat/footer.rs`; the questions join chat-ask's `chat/ask.rs`): one `work.watch
  {roots: [session], interactive: true}` at open and at each reconnect. The chat keeps the conversation's views by the position
  rule; a task that starts, asks, reports or fails prints one titled line in the words of the CLI's
  `render::task_tree::event_line`, and a snapshot prints none for what already runs. The **footer** is a dock provider above the
  question: a summary line, then a row for each task that works or asks (5 at most, then `+N more · ctrl-t`), with minute clocks
  (`task_tree::footer`, `coarse`), so it changes only on a push or the minute a clock turns over (`Board::repaint_at` is the
  chat's one deadline for it; the expiry of the question that has the keys ticks each second while it shows). **One question model**
  (`ask.rs`, `Asked`): the conversation's own (a `ConfirmRequest`, answered by `action.confirm`) or a task's (`tasks::TaskQ` from the
  board's views, answered by `work.answer`, author `theseus chat`, refused inside a job); the dock draws either with the same rows
  (a task's title says who asks), and the same keys (`keys::ASK_KEYS`) answer either: `y`, `n` then an optional note, `t`, `v`, and
  `1`..`6` an `ask` question's choices (text for any other question). The conversation's own comes first, then the tasks',
  oldest asked first; Tab with the line empty gives the keys back after Esc, else moves them to the next question
  (`AskState::focus`). Esc is chat-ask's: back to typing. `/tasks` draws the tree in place (ctrl-t is the picker, below), `/cancel ID` is
  `task.cancel`, `/stop [--tasks]` is Esc's stop (`keep_jobs`) and with `--tasks` (or `all`) also cancels the conversation's tasks
  (refused in a job). An Interrupt notice (`work.notice` through `notices::deliver`) rings the bell once (`Effect::Bell`); the
  status line's `◐ N tasks` is the board's count once it is live. Tests: `chat/tests_tasks.rs`, `chat/tests_ask.rs`.
  Gaps closed (theseus-xock5): a footer row and a tree row end with the task's progress line (`paused · step 3 of 5 · $1.20 of ~$3 (limit $5) · ~6 min left`,
  `theseus_protocol::work::progress_line`, theseus-ypnxt.2), and the task view's header carries it too; `/tasks` lists a routine, a watch and a project as rows (`routine · next Fri 09:00`,
  `watch · …`, `project · …`) that count as no task; and the chat reads the machine's seen file (`Cfg::seen_path`, `chat/welcome.rs`):
  a chat that opens, or whose connection comes back after a minute or more, asks `work.digest {since_look}` (the store's look,
  issue 46; before the store has one, the time an older build kept in the file, kept there until the store has taken a look) and tells one line under the
  banner when that look was a minute or more ago (`◆ 2 reported since 14:02 · theseus digest`; nothing on a first start); the
  store's look moves (`work.look`) when the digest lands, at most once a minute while the board moves, and on leaving. A notice's
  `Viewer` takes `seen` from the file's displayed position of the work (a question shown by another client does not ring here)
  and `away_ms` from the quiet of this terminal and of the store's look as this chat last heard it. The chat never writes a displayed mark itself: its own told line would silence its own
  bell. Tests: `chat/tests_welcome.rs`.

- **Inspect, join, return** (theseus-rrkb7; `chat/task_view.rs`, `chat/task_picker.rs`): ctrl-t opens the task picker in the
  dock (↑↓, Enter inspects, `j` joins, `c` twice cancels, `a` gives the keys to the task's question, Esc closes; `/tasks` still
  prints the tree), `/task [ID]`, `/join ID`, `/back`, `/inspect [ID]`, `/follow`. A shown task is a view, never stored: `Chat::session` becomes the
  task's (so its history, turns and calls come through the conversation's code, `session.history` then `session.watch`), the
  conversation's own state waits in the view's `Stash` and its events are only counted (`Away`), and the shared viewer's `focused` is the
  task's session. **Inspect** is read-only (`j` join, `i` the inspector's link, `f` `task.retry` once it has ended, on an empty line);
  **join** sends each line as `turn.submit {session_id: <task's>}` at once, never queued (the daemon steers it), the prompt reads `1abc1f ›`.
  Esc on an empty line, or `/back`, restores the stash, reads the conversation again and says `── back in main · 1abc1f still running · main: 1 reply
  while you were away ──`; in a task's view Esc never stops anything and `/stop` cancels the task after asking once. A task that ends while
  shown is told once (`🏁`), the prompt becomes `main ›`, and a line typed goes to the conversation behind `task_redirect_line` (the one
  line every surface says); a line the daemon refuses as `execution_*` or not found (it ended after the view last heard) is redirected the
  same way, never lost. `theseus chat --task ID [--inspect]` (`Cfg::task`) lists the sessions, finds the task and its `parent_session_id`
  (the conversation to go back to), and opens the view without replaying the conversation first. Header clocks are `coarse` minutes
  (`view_repaint_at` is the one deadline). Tests: `chat/tests_task_view.rs` (golden `tests/golden/chat_task_view_100.txt`).

- **Start, pause, search** (theseus-ypnxt.4; `chat/task_new.rs`, `chat/task_picker.rs`, `new_task.rs`): `/task new BRIEF` and the typed
  words `make that a task` (the whole message, case blind; with `/task new` alone) send `task.start` with `home` = the conversation, no
  model turn, the brief the owner's last message (`Chat::last_said`, never the model's reply), and print `◐ started <title> (<short>) ·
  /task <id> to look, /join <id> to talk to it`; `/pause [ID]` and `/resume [ID]` send `task.pause`/`task.resume` (no id: the task shown,
  else the only one they could change, else they list the candidates and send nothing). In the TUI `P` holds the task under the cursor or
  lets it go on. The ctrl-t picker reads `task.list {session_id}` once as it opens (its rows: the board's, then the ended ones the board
  lacks) and typing searches title and report line; `j`/`c`/`a` stay commands until a query starts (`/` starts one). Tests:
  `chat/tests_task_new.rs`, `tests_new_task.rs`.

- **The slash menu and `@` files** (theseus-vjzt, phase 1; `chat/atfile.rs`, `chat/dock.rs`'s `menu_window`): `/` lists six commands at a
  time and the window follows the chosen row (a line says `N more`); Esc closes the list and the next edit opens it. `@` in the
  line opens a picker over the files under the conversation's directory: the first `@` asks `tool.list` for the workspace roots
  (`Purpose::AtRoots`), then `Effect::ListFiles` runs `atfile::walk` off the loop (nothing is listed unless the directory is inside a
  root; no symlink is followed; `.git`, `node_modules` and `target` are skipped; at most 20,000 files, 12 deep), and a keystroke
  only filters that list in memory. Tab or Enter writes `@path`; **a message that names `@path` carries the path, never the bytes (an image is the exception, below)**
  (a footer line with the absolute path and "read them with fs_read", the name the model is offered), so the read is the ordinary gated `fs.read`. Tab goes to the picker first, ahead of the question's focus: harmless, since `focus_question` acts only on an empty line and the picker is open only for a half-typed `@word`. A name not in the
  list makes Enter read the list once more (`at_reread`, "not in the list; reading it again"), once per missing name (`AtFiles::reread` remembers them; every later Enter on the same still-missing names is refused and walks nothing), then is refused, said in the dock, the line kept; `@@x` sends a literal `@x`; a FOLDED paste (more than 5 lines) is never checked, but a shorter one is typed text, so a pasted `@reboot` or `@scope/pkg` in it is refused like a typed one (an owner question: should a short pasted `@word` block a message?). Tests:
  `chat/tests_commands.rs`, `chat/tests_atfile.rs`.

- **Images by path** (theseus-vjzt, phase 2): an `@path` the picker lists with the extension png, jpg, jpeg, gif or webp goes as a
  protocol `Attachment` (name, media type, size, base64 `data`, built by `theseus_client::attach::attachment_labeled`, the CLI's
  `--attach` builder and its 32 MiB cap) in `turn.submit`'s `attachments`, and not in the path footer; any other `@path` is unchanged. The extension picks the route (`is_image`) but the content picks text or bytes (`attachment_labeled`): a text file named `.webp` goes inline as `text/plain`, with no footer, no `fs.read` and no client-side `[tools] max_read_bytes` cap (the daemon re-caps it).
  Chosen over a `/image PATH` command because `@` already finds the file and refuses a missing one. The file is read off the loop: `submit`
  returns `Effect::ReadImages` (no `turn.submit`), the runner reads on a blocking thread (`atfile::read_images`, at most 32 MiB)
  and hands the result to `Chat::images_read`, which sends through `send_resolved` (the send half of `submit`, `submit_call` still
  the one place the params are built). A second Enter while it is out says "still reading the image" and starts nothing; a line
  edited meanwhile is kept and not sent (the next Enter reads afresh); a task view refuses before any read. A missing,
  unreadable or over-cap image is refused in the dock naming the file and why, the line kept and nothing sent. `Taken.attachments`
  carries them through the queue (`release_queue`) and `Chat::unsent`; `submit_call` is the one place that builds the params.
  The transcript says what went by reference under the echo (`↪ paths sent: … · images attached: …`, `Taken.note`), since the footer's absolute paths are not echoed. `unqueue` restores the text only, so the next Enter reads the file again. In a task's view an image is refused (a task takes text).
- **`/why [TURN]`** (theseus-vjzt, phase 2; `chat/why.rs`): the lines `theseus why` prints, dim for the backtick lines: with no
  argument for the newest compiled turn, with one for the turn it names (a whole id, or a unique start or end of at least four
  characters, `resolve::pick_turn`). A named turn costs one read first, `ledger.tail` for `turn.started` (`WhyPart::Turns`),
  to list the session's turns; an argument too short to name one is refused before anything is read.
  Then four reads go at once (`context.explain`, `policy.explain`, `ledger.tail` `route.decided`, `node.list` `tool_call`; each a
  `Purpose::Why(WhyPart)`) and the words come when all four have answered; a second `/why` meanwhile says "still reading it". A side
  read that fails or does not decode leaves its section out; only `context.explain` failing is told (`could not read it: …`).
  `why` is the last entry of `COMMANDS` before the debug-only `panic`: the menu's first six rows are asserted by tests. Tests: `chat/tests_why.rs`.

- **Modes** (theseus-lyxy): Shift+Tab asks the daemon for the conversation's next mode (`session.mode`, ask → edits →
  plan → auto); in the chat it is the key map's `CycleMode`, in the board it works at the input line only (`i`), since in
  the list Shift+Tab is still the walk back through the queue. The mode and the plan are read once when a conversation is
  opened or focused (`session.mode` without a mode) and kept by the `session.mode` notification; the status line says
  `edits (shift+tab)` and `plan 2/5` (the board's pane header too), the checklist goes into the transcript each time it
  moves (a notification whose plan changed, never one that only repeats it), and a plan's question shows its numbered steps and takes `e` for the edits-mode yes: chat-ask's one key table (`keys::ASK_KEYS`) has `e` as `Ask::Grant`, and the plan's grant offer is the question's own. The plan is the daemon's plan items (`session.mode`'s `plan`), the same the work board counts.
  Tests: `src/tests_mode.rs`, `chat/tests_mode.rs`.

Tests: `chat/tests.rs` (a scripted daemon through `Conn::over`, its bytes read back as a screen by `vt100`, a dev-dependency
only; the paused clock and the chat's wall clock move together; goldens `tests/golden/chat_80.txt`, `chat_120.txt`,
rewritten by `THESEUS_GOLDEN=write`), and `tests/chat_pty.rs` (the real binary on a pseudo-terminal against a fake daemon
on a Unix socket: the first screen, a bracketed paste of 60 lines as one message, and the terminal put back after SIGTERM,
SIGHUP, a panic and Ctrl-C twice). vt100 can read back only one screen of scrollback: keep a test's transcript within it.

- A question's card shows the call in words and the daemon's `preview` (`card::preview`, at most 12 rows of
  `diffview::preview_lines`); the pane shows tool lines in words, a failed command's last lines and a finished edit's
  diff (`render::Flight`). The changed words of a diff line are `MARK_ON`/`MARK_OFF` in its text: `ui::put` draws them
  on a background of their own and `ui::wrap` carries a mark over a cut. Tests: `src/tests_diff.rs`.

- Since you last looked (theseus-qkoi3, issue 46): the look is the store's (META `look`, moved by `work.look`), so a
  restore, another store or a copy each tell from their own history. At each connect, and when focus returns after
  `AWAY_MS` (60 s), the app asks `work.digest {since_look}` (before the store has a look, from the time an older build
  kept in the seen file, kept there until the store has taken a look, else from now: a first start is told nothing) and shows the summary as the
  footer's notice line, then sends `work.look` at the digest's end. It sends one again on blur, on quit, and at most once
  a minute (`LOOK_EVERY_MS`) while the terminal has focus and the board moved; never one per view. A connect forgets the
  positions it held (a restarted daemon may serve a restored store). The seen file keeps the store's look as this
  machine last read or wrote it (`store_look`, written by the TUI, the chat and `theseus digest`); a digest that finds
  another (a restore, another store, a copy, or a look taken on another machine) starts the done marks again from the
  board as it stands, as a first start does (`Seen::store_looked`), so a switch and back marks nothing done. A daemon
  that does not know the methods is not complained of. Tests: `src/tests_digest.rs`, the seen file's
  `seen/tests.rs`.

## Invariants

- **The protocol is the only way in.** What needs you is each view's `attention`, which the daemon computes; an
  answer is `action.confirm`, a stop `execution.stop`.
- **Quiet by construction.** No timer runs but the deadlines the app asks for. It redraws on events, at most 30
  frames a second.
- **The position rule.** A view applies only if its position is greater than the last one applied for its session.
  The first snapshot after a connect is the truth for every session no event has updated on the new connection: a
  daemon restarted on another store may have lower positions.
- **What you have seen is the client's**, on this machine, never the server's:
  `$XDG_STATE_HOME/theseus/seen.json`, one file per machine shared with the CLI, whose `history`, `watch`, and
  `confirm` record what they showed (theseus-yus0). A save merges by the greatest position and replaces the file
  atomically; the TUI takes up what the CLI recorded at each save. `tui-seen.json` is read when the new one is absent.
- **`theseus tui` passes its `--socket` first**, and the last `--socket` wins, so one typed after `tui` is kept.

## Tests

- `src/tests.rs`: the TUI over a scripted daemon (a JSON-RPC stream on a duplex, through `Conn::over`), drawn on
  ratatui's `TestBackend`, whose buffer each test reads as text. Run them as
  `cargo nextest run --workspace -E 'package(theseus-tui)'`.
- `src/tests_failure.rs` (theseus-7zgsm): a failed task's card (`[r] retry  [d] dismiss  [o] open`), `r` and `d` on the failed
  row under the cursor sending `task.retry` and `execution.dismiss` (anywhere else they still filter ready and done), a
  refusal said on the card, and the row leaving needs-you when the push says dismissed.
- `src/tests_answer.rs` (theseus-ds5os): the answer keys over `work.answer` (a budget question's `y` sends `reset`; a
  question that says `may_answer: false` sends nothing and says where to answer; a `confirm.resolved` from another
  surface clears the card).
- `src/tests_answer.rs` also holds a question with options (`owner_ask`, theseus-j7cje): its card lists the options (`card.rs`), the keys 1 to 6 send `choice:<i>` through `work.answer`, and `y` and `n` send nothing.
- `src/tests_notice.rs`: the policy's notices on the harbour rig (a question rings once with its words, spend rings
  nothing, a wake on a root rings once, a burst rings once). Push a view, `settle`, then move `NOW`: a view the loop
  takes after the clock moved is due a second later than the test expects.
- `src/tests_names.rs` (theseus-0n1v): a task named by its title in the tree, its notice and the arm prompt; a
  session whose first answer lacked its name asked again as its turns grow; the input line's `profile` and
  `carried`; Enter after a filter. The rig pins the CLI's time zone (`render::time::pin_for_tests`).
- `src/tests_paste.rs`: a paste is one event, never keys: text in the input line, sent on enter; elsewhere it opens
  the input line and answers, quits, stops, and arms nothing; with no session open it is dropped, never sent to a
  later one. Enter at start opens the first row. Bracketed paste is off on every way out, each of the four signals
  sent to the test's own process among them, read from the bytes the loop wrote (theseus-8hcg).
- `src/tests_order.rs`: the app alone, its order forced by hand: another surface's message lands in the place its
  `node.written` marked, above a reply that streamed while it was read (theseus-v6yc); and a fired reminder
  (`wake.noticed`, theseus-8ux6x) rings once with the policy's words (`notices::reminder_notice`), a check-in rings
  nothing, and `--notify off` rings nothing.
- `src/tests_stop_all.rs` (theseus-cdcwr): `S` asks once more (`S` or `y` confirms, any other key keeps the conversation) and sends
  `execution.stop` with `tasks`; `s` is unchanged.
- `src/tests_typing.rs` (theseus-tnky): the input line's first key sends one `session.typing` per idle spell (not
  one a key, none from the filter's keys), and an older daemon's refusal says nothing.
- `src/tests_work.rs` (theseus-k2vca): the regatta (a job, a model, a tool, a question, a failure) at 80 and 120
  columns, the minute tick and the countdown on the paused clock, header and title counts, a report under its row, the
  old daemon's fallback, and `events.lost` on the work stream.
- `src/tests_standing.rs` (theseus-slvl.4): the pill counts the records the daemon says hold in the open session (asked
  for its session and the `terminal` surface), none shows no pill, an older daemon's refusal says nothing, `p` lists them
  by kind and scope, and with no session open it says so.
- `src/tests_sync.rs` (theseus-pjmj7): `health` is read at each connect (`Purpose::Health`) and the OpenClaw sync's `warn`, a
  failed or a missed night, shows in the header; an older daemon's answer or refusal says nothing.
- The CLI's `tests/tui.rs` holds `theseus tui`: the exec, the socket and the arguments passed through, and exit 2
  when `theseus-tui` is found nowhere.

## Traps

- The `start_paused` tests need tokio's `test-util`, which the manifest's dev-dependencies name, so
  `cargo test -p theseus-tui` builds alone too (it once built only through the workspace's feature unification).
- The input line's `turn.submit` carries the session's last profile with `carried: true`, as `watch --interactive`
  does (theseus-0n1v): without it the daemon's live profile takes the turn, another model without a word.
- **A paste is never keys.** `TermEvent::Paste` goes to `App::paste`, never through `key`: a pasted `q` would quit
  and a pasted `y` would answer the card. A new terminal mode goes in `term.rs`'s `enter` and `leave`, both.
- A change to `theseus_client`'s `client` or `render` changes the TUI too.
- `theseus-tui` has no `--spawn`: a TUI over a spawned `--stdio` daemon would show only that daemon's sessions.
- A live check runs it in tmux, at 80×24 and 160×48, over a scratch daemon's socket. Never point it at the
  operator's socket from a test.
