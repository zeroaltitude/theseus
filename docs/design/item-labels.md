# Labels on items (build 316)

Every item that comes into a conversation (a message, a tool's result, a page, a task's brief or report) and every reply
is asked four questions by the content pack: does it seem to steer the assistant (`injection`), does it show a
credential's value (`secret`), an organisation's non-public matter (`confidential`), or something about a person that
should not be public (`personal`). What is found is a label **on that item** and nowhere else.

## Why not on the conversation

Until this build the label also stood on the conversation, and tasks, forks, retries and routines took it over. A
conversation only ever gathers labels: over a long one something is always found, so the label said nothing about what was
in front of the model, and each effect that read it was on most of the time. On the one install that was measured, 26 of
the newest 50 conversations carried `injection`, and 22 of the 26 labels behind that were Theseus's own words or his
looks at the machine. One such false alarm kept changed instruction files of a trusted repository from being read in every
conversation.

## What there is now

- **The record.** `labels.<node>` (`item_labels.rs`): what was asked, what was answered, each label raised, and the
  owner's clearings. An ask that failed is `failed`, never clean.
- **One warning an item.** When something that came in seems to steer, the owner is told once, as an FYI in his notices
  place (`Core::stage_steering`), and the model is told at its next loop boundary (`turn/steering_step.rs`), by the tool and
  the host alone, never by a word of the item. The label, the owner's note and what the model is still owed
  (`steering.<session>.<node>`) are one frame, so a crash or a full disk leaves all of them or none. Nothing is held, asked or refused for it.
- **Theseus's own words are not asked whether they steer him** (`content::own_words`): the result of a tool of his own
  that carries no mark of outside text and no words of a tool server (`tools.describe` says in its meta when it does),
  and `proc.list` and `host.info`. A list of tools tells an assistant what to do by
  nature. The lines of `tools.find` that a tool server wrote of its own tools are asked, as is everything read, run or
  fetched. The other three questions are asked of all.
- **Recall and history.** An item labelled `injection` is not recalled and not shown again by the history tool. History
  searches filter by label (`label:<flag>` touches).
- **A card that goes to the owner anyway** (a settings change, a restart, a vault item, a tool server, an instruction
  file) says when an item in the context of that very request seems to steer (`config_change::care_of`). The label brings
  no card of its own. `item_labels::context::standing_at(store, session, call, flag)` is that list, for any notice that
  should name the item, read from what the request was built of: the turn's own items up to the answer that made the call (which may run later, behind other steps or after his yes, and
  names no more for that), its brief, the window and the
  exchanges laid as text, each in the form it was laid in, what a fold was made of, and what was recalled. A result that
  stands there as its one-line receipt is not among them. An error is not "none", and a card says that instead.
- **Clearing.** `content.clear {node, flag}`: `theseus content clear NODE FLAG`, Clear beside the item in the web UI, or `/trust` for
  every `injection` of a Discord place's conversation.
  The owner's act alone; it holds for every reader, a fork's too, and teaches the pack that it was wrong.
- **Listing.** `content.list {session_id}`: the labelled items of one conversation (`theseus content SESSION`, the web
  UI's session page). `node.reach`, `view.show` and the history show an item's labels as before.

## What went

| It was | Now |
|---|---|
| The label on the conversation, its copy to forks, tasks, retries, routines and to whoever `look.work` gave words to | Gone. A fork holds the same items, with their labels |
| `injection = "refuse"` and the refusal of a labelled conversation's calls | A retired key, said once at the start |
| No grouped approvals and no GitHub grant in a labelled conversation | Gone |
| Asking first before one of Theseus's vault keys is used, or a vault item written, because of the label | Gone: the note of a key's use names the item. `http.request` still asks after outside text and in a turn the owner did not begin, and the settings' cards stand; one run's loan asks only in a turn that is not his doing (`vault-use.md`) |
| Asking first before a look, a settings read or a profile call because of the label | Gone; outside text still does, at `outside = "ask"` |
| The hold on changed instruction files of trusted repositories | Gone. Holds left in a store end at the first start, told once (`project_context/let_go.rs`) |
| A Rex act's card in place of its notice because of the label | Gone; outside text never judged whole still brings the card |
| The card for a task narrowed in the owner's own words | Gone, but for a turn that itself took in outside text |
| The data mark (`open`, `private`, `sensitive`) on sessions and work, and the redacted graph's hidden titles | Gone. Redact mode still hides a sensitive calendar's events |
| DEFCON's `injection` and `injection_then_host` signals | Never fire: nothing writes `content.labelled` any more. Old rows still read |
| A label left standing a week taught the pack that it was right | Gone: nobody is shown most labels, so silence says nothing |
| The ⚑ messages and their Remove button, the reply's footer | Gone. An old button says so |
| `/trust` | Clears `injection` from each item of the place's conversation, one `content.clear` an item |

## Older stores

`SessionRecord.data` is read and never written. A label from before items kept their own names its item there, and that
item still counts as labelled; a removal made there still covers the items that had come in by then
(`item_labels::of_item`, `ItemLabels::removal`). No store format changed.
