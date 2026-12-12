# The notify channel and the DM: which owner note goes where (issue 100)

The owner's rule, 2026-12-11 08:36: *"let's keep the actual channel to the conversation -- it's tricky because
sometimes things come in that are relevant to the conversation, so as much as possible, the distinction should be
'async, timed, scheduled' vs conversational"*. His rule of 2026-11-12 still holds beside it: *"urgency = main dm"*.

- **To the announcement place** (`theseus-notify`, bound by `notify = true` in the bindings file or by `notify here`):
  a note that is async, timed or scheduled, made by the system, and asks nothing. Examples: the self watch's note,
  a background rule's stop (D18, the route-bench replay), the digests, a self build's news, a restart, the disk
  running low or coming back, an MCP change, the AWS month warning.
- **To the DM**: a note that is part of a conversation (an FYI born of his turn or his press, the answer to what he
  asked), or anything that asks something of him, carries a button he must press, or can stop work. A note that is
  both async and urgent goes to the DM.
- With no announcement place bound, everything goes to the DM, as it always did.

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
- Jev's flagged call of his own conversation (since issue 105 a background task's or the self loop's goes to the
  announcement place, below);
- an install that did not take;
- the narrow red;
- the persona compile alerts;
- the admission waits;
- every card and question.

The borderline cases, with the reading applied, are listed on issue 100. The owner corrects any of them with one
line: the kind's head, or the post's `announce` key.

## Since issue 105: Jev's flagged call of background work

A flagged-call notice (`jev_notice`, "Theseus flagged a call that already ran") of a task's call or the self loop's
(its execution's principal is `self`) says `"announce": true` and has an FYI head: it goes to the announcement place
when one is bound. One of a call in the owner's own conversation says `"announce": false` and stays an Alert in his
DM. The right / wrong / noise buttons work in both: a press counts from the owner in a private place, and the
announcement place is private. Most of the `concealed` notices the owner labelled wrong were background calls.
