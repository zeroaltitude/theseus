# The notify channel and the DM: which owner note goes where (issue 100)

The owner's rule, 2026-12-11 08:36: *"let's keep the actual channel to the conversation -- it's tricky because
sometimes things come in that are relevant to the conversation, so as much as possible, the distinction should be
'async, timed, scheduled' vs conversational"*. His rule of 2026-11-12 still holds beside it: *"urgency = main dm"*.

- **To the announcement place** (`theseus-notify`, bound by `notify = true` in the bindings file or by `notify here`):
  a note that is async, timed or scheduled, made by the system, and asks nothing. Examples: the self watch's note,
  a background rule's stop (D18, a past turn's replay), the digests, a self build's news, a restart, the disk
  running low or coming back, an MCP change, the AWS month warning.
- **To the DM**: a note that is part of a conversation (an FYI born of his turn or his press, the answer to what he
  asked), or anything that asks something of him, carries a button he must press, or can stop work. A note that is
  both async and urgent goes to the DM.
- With no announcement place bound, everything goes to the DM, as it always did.

## What a task says of itself (the owner's words of 2026-12-29 and 2026-12-30)

*"I want DMs and channels to typically read more like conversations."* These leave his DM and his private channels for the
announcement place:

- **the report of a task that succeeded and needs nothing from him**;
- **a note that only tells him of a task**, which its producer marks `"beside": "exe_…"` (`outbox::BESIDE_KEY`): that it
  started, a guest's comment on it, a pursuit's opening, items, going on and good end, a long turn's count of steps, a
  job it waits for, and a call of the task's that he is told of (an address it read, a key it used);
- **what was changed of his tasks** (`plan_told`, `"beside": "ses_…"`). Undo counts in his DM alone, so his DM keeps one
  silent line with the button, "I changed your tasks:" and the link of the message in the announcement place that has the
  words. Both are brought up to date when it is changed again or taken back.

**What stays:** failures and stops, budgets, approvals, questions, a pursuit that waits, a change that asks him something,
the note of an act with its own Undo (`told`), a routine's report, everything of his own turns, all of it in a shared
place, and what stands in the task home or a task's own thread. A budget's notice goes where it went before.

**Each is plain.** A line that had Pause and Stop has them in his DM alone, when it falls back there; `/tasks` and the
task's own thread have them always. No press or reaction in the announcement place acts on a task through what was moved.

- **The core decides which report** (`crates/theseus-core/src/task/informs.rs`), in the frame that ends the run, and marks the report
  `"announce": true`. That the run ended well is not enough. The report stays when the task the run was opened for is not
  done by the run's own word (it named what only he can give, or said nothing), when a record above or below it waits for
  him, when it left him a task of his own, or when it or what it started has a question open. It stays too when its words
  may ask him something or tell of work that failed: a question anywhere in them (one inside an address is none, one after it
  is), a word that speaks to him or of what is left to do or decide (`ASKING`), a failure ("Deployment failed", but not "0
  failed"), or a sentence that begins as a request does ("Sign in again"). The lists are wide and never whole: a plain
  report that says "you" stays, and a request in words they do not hold moves. What cannot be read stays.
- **Only where he alone reads** (`crates/theseus-discord/src/courier/aside.rs`): a plain text channel, bound private, that a
  read of Discord shows only the owners and the bot can view. With a role that sees everything, that takes the bot's
  Server Members intent. **One read stands for one transmission**: Discord's client repeats a request that met a busy
  Discord, and may hold one back for its rate limit, so a repeat, and a request that waited 2 s, has the channel read
  again first. Anything else, and the post is in its own place, with all it had. What is there can be read later by someone who is let in
  later: the read says who can view the channel as the message is written.
- **Only where his reply is heard**: a channel this daemon hears him in, by the gate his message meets: each owner is among
  its `users`. The channel made for the notices is heard by his
  DM's place, so with no DM bound nothing moves there.
- **Never lost:** refused there, it goes to its own place, also when an earlier send may have landed, so an outage can leave
  a second copy. A Discord that is only away or busy is waited for. A message of it that stands in the place it does not go
  to now is left as it is, and never written over from here.
  What was changed of his tasks is not waited for: with Discord away it is told whole in his DM.
- **To be read, and nothing else:** it has no button, and a reaction on it does nothing, which one line says.
- **His reply** to it (`runtime/task_moved.rs`), also one he wrote while the daemon was down, reaches the task while it goes
  on and answers him alone. Once it is over, it reaches the first conversation above it, whatever tasks stand between; about
  a change of his tasks, the conversation it was changed in. **Never a place that others read**: where that conversation answers in a
  shared place, or has none any more, the conversation of the post's own place takes it, or his DM's, and his DM
  says why. That he alone reads a place is asked of Discord as his reply comes, a thread by its channel: a place bound
  private that others see, a task's channel with a guest in it, and one whose readers cannot be read take nothing. One that
  could not be passed on is told there too. His DM is an owner's: with none bound it is said in the announcement place, while
  that is his alone, and else only that there is something to say. Anyone else's is an ordinary message of that channel.
- **Left open:** a daemon killed in the moment after Discord took a post and before that was recorded does not know the
  message, and sends a second one. His reply to the first is then an ordinary message of the channel, which answers with
  its own line.

## One message a piece of work (build 325)

A day of 2026-12-30/31 put 366 messages in his DM, 220 with a ping. Now:

- **What only tells him of a task** (`beside`, and a report that informs) is one message for the whole piece of work, the top
  task with all under it: written over by the next word, with a line of how the whole stands, and no ping
  (`courier/work_note.rs`, key `work:<top task>`). What fails or asks is a message of its own, as ever.
- **A turn that no message of his began** (a wake's, a report's) streams no words into his DM. Its fold shows its steps, and its
  reply's post says what it has to say, once (`runtime/show.rs`). Folds and footers never ping.
- **The builds of one self item** are one message. Disk room that came back is written over the warning.
- **A question that stopped mattering goes by itself**: one whether a wake may be set, once that wake's own time has passed
  (`wake::moot_at`).
- **A count leads to what it counts**: "what needs me" or `/needs` brings each waiting question's card to the bottom of his DM,
  once, with its buttons, and the copy far up points there (`Outbox::bring_card`, `runtime/needs_me.rs`).

## What a note says (issue 163)

The owner pasted seven notices and asked "Can you explain these?" A notice that needs explaining has failed at its one job. The
shape is one module's, `crates/theseus-core/src/owner_note.rs`, and every producer uses it:

1. **What happened**, on the first line, by the thing's own name: "Chart the reef stopped before it started".
2. **What it means and what he can do**, if anything. Money that was never spent is said as what a call could have cost
   (`could_cost`), never as a sum "against a limit".
3. **What only a reader of the settings or the log wants**, last and small, on one line (`detailed`): the rule's number, the
   setting, an id, a command that names one.

`owner_note::jargon` finds a rule's number, a setting or an id in the wrong place, and `tests_notice_book` asks it of every
notice there is; `THESEUS_NOTICE_BOOK=<file>` has that test write them all out.

**One event, one notice.** A task that hits its limit is told by its report, a failed turn by its own notice, and rule A4 speaks
only where neither reaches him. A background job that stops for the day says so itself, once, and its rule does not as well
(`sweep_notice`). A routine whose month is spent says it where it reports, or its rule does. A task started to tell nobody
(`--report-to board`) says nothing at its start and its end, and is told of if it fails (`task::failed_unheard`).

**A failed task's report has two buttons**: Try again (with more money, where its budget is what stopped it: `one_call::more_for`)
and Let it go. A budget too small for one call of the model is refused where it is typed (`one_call`), with the least that would
do. How many of each kind reached him in the last day is a line of the digest (`rpc/digest_told.rs`).

## Which place gets them (issue 122)

One place gets the announcements, chosen in this order (`Shared::announcement_place`,
`crates/theseus-discord/src/runtime/notify_channel.rs`):

1. The place the owner chose with `notify here`, while this daemon binds it. A place said from chat that the daemon
   does not bind now (a server move left it behind, or its thread ended) is passed over and never written to.
2. `notify off`: the DM.
3. The bindings file's `notify = true` channel.
4. The channel made for them: `[discord] notify_channel` (`theseus-notify` by default; a name or an id; `""` is
   off), found or made in the one trusted guild at the start, at each gateway READY and when the bindings file
   changes, as the task home is. It is looked for only while 1 to 3 choose nothing, so a bound or chosen place never
   gets a twin. Its record (META `discord.notify_channel`) holds the guild and the name it was resolved from: after a
   server move the old guild's record is never used, and the new guild's channel is found or made.
5. The DM.

The made channel is private (`@everyone` denied View Channel, each owner and the bot let in). Its presses and messages
are the owner's DM place's, as the task home's are: a card's press there is judged as a private place's, `notify
here|off|where` work there, and anything else said there starts nothing and gets one quiet line. A refusal (403) or
an id that is no text channel turns it off for the run with one quiet line to the owner. A channel of that name found
whose own overwrites let in anyone but the owners and the bot (or do not hide it from `@everyone`), or that the
bindings file binds as a shared place, is said once (a quiet line and health) and nothing is posted there.

Delivery: an announcement whose write to the chosen place Discord refuses for good goes to the DM once, as an FYI's
always did; one that meets an absent or busy Discord waits aside while the DM's posts go on.

## How a post says where it goes

The Discord binding decides on the operator lane (`crates/theseus-discord/src/courier/notices.rs`, `Lane::informed`),
in this order:

1. `"announce": false` on the body (`outbox::conversational`): the DM, whatever the kind or the head says.
2. `"announce": true`, or a kind on `outbox::ANNOUNCEMENT_KINDS`: the announcement place.
3. A kind on `notices::INFORMING` whose text's head is `owner_note::Kind::Fyi`: the announcement place.
4. Anything else: the DM.

So a producer moves a note by its head (an Alert that asks nothing becomes an FYI, the words kept) when its kind
informs, by `"announce": true` when its kind does not, and keeps a turn's FYI in the DM with `"announce": false`.
`courier/notices.rs::ROUTES` (a test) classifies every operator kind once, with why.

## Where each kind went at issue 100

Moved to the announcement place:

- the self watch's note;
- the rule notices of background work: D1 to D10, D14, D15 and D18 (`rule_notice::Rule::background`);
- the hourly AWS hands line;
- the disk running low;
- the ledger-gap rule;
- the loop's revert of its own change;
- a scheduled routine's dropped call (the run goes on);
- the self build's quiet notices;
- "Theseus is back, running the change it joined".

Kept in the DM as conversational:

- a call held, or a vault key used, in his turn;
- a fetch told in his turn;
- Approve-and-clear's left flag;
- the loop's pause said in his turn;
- a told note with its Undo;
- his veto, done.

Unchanged, in the DM:

- A4 (a session's hard stop), D11 (his own replay), D12 (an audit he may start), D16 (the card job, which also runs
  for his own `card.propose`) and F1 (the AWS month's stop);
- a routine's run stopped for an ungranted tool asked twice (it asks him to change the grant);
- the day ceiling, both its stop and its warning;
- runaway mode;
- the disk below its floor;
- DEFCON;
- an install that did not take;
- the narrow red;
- the persona compile alerts;
- the admission waits;
- every card and question.

The borderline cases, with the reading applied, are listed on issue 100. The owner corrects any of them with one
line: the kind's head, or the post's `announce` key.

## A question that waits (build 306)

The reminder that a question waits for the owner's answer (`rpc/question_waits.rs`), a self build's included, says
`"announce": true`: his notify place, and his DM where he has none. The card he answers stays where it is, and the
reminder links to it. It says who waits, how long, and for what in a few words, never the call's whole text.

- **When:** at one life of a question (`[kernel] confirm_ttl_secs`, 15 minutes), at two, and then once an hour.
- **One message a question.** Each reminder writes over the one before it: the courier knows it by its key
  (`waits:<question>`), and after a restart by the post before, which the body names (`waits`). When the question is
  over the same message says so.

## Jev's flagged call, and a task's budget (issue 105, build 304)

A flagged-call notice (`jev_notice`) says `"announce": true` whatever ran the call. Issue 105 moved those of a task and the
self loop; the owner's word of 2026-12-27 moved the rest, so that none stands between the messages of a conversation. It
is an FYI, and asks nothing.

So does the notice that a pursuit has spent its budget and goes on ([tasking.md](tasking.md), "The budget"). What a
pursuit waits for is a question, and stays in the conversation.

Both hold words of his conversations and carry buttons that count from a private place alone, so an announcement place
that others see gets neither: they go to the DM (`Lane::announced`).

The right / wrong / noise buttons work in either place: a press counts from the owner, in a private one.
Most of the `concealed` notices the owner labelled wrong were background calls.
