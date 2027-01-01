# A task's places: known as long as they exist, and never without an answer

As built in build 306 (2026-12-27). The binding's own part of `docs/design/tasking.md`.

- **A channel per task** (theseus-bh3t.1; the owner, 2026-10-17; `runtime/task_channels.rs`, `tests_task_channels.rs`, the fake's
  `fake_discord/channels.rs`). A task whose place is private (the DM, or a channel bound private) gets a private text channel
  under the bot's `⚙️ Theseus tasks` category in the one guild the bindings file trusts (`private = true`; none or several:
  nothing changes) when `qualifies` says so: a plan of two steps or more, `expect = long` (`task.create`'s and the new-task
  modal's "Expected"; a META key `task.expect.<session>`, no store format), or still working `task_channel_after_minutes`
  after it began (one `sleep` a task from `Place::promote_later`, which sends the place its next sync and marks the task due; no
  periodic timer). A task in a shared channel keeps its public thread, because its guests are there. The channel is a row of
  `TaskThreads` like a thread (`Made.kind` is `Channel`; `Made.thread` holds the channel's id), so `task_message`, `join_task`
  and the board's links work unchanged: the owner's message there steers the task. The parent gets one quiet line
  (`📺 <#channel> · title`), the Follow mirror `-# in <#channel>`; a task that had a thread is moved (the thread says `moved
  to`, is archived and its place goes after `GRACE`, the session's posts rebound to the channel). At the end one PATCH moves it
  under `⚙️ Theseus tasks · done`, names it `✅`/`❌` and replaces the whole
  overwrite set (theseus-oejh3; the owner: access is removed for everyone but the operator): every overwrite but
  `@everyone`'s View Channel deny, the operator's read (no Send Messages) and the bot's goes, a war-room guest's and
  a hand-added role's included, the guest list is cleared and a later `share:` refused. A member with Administrator,
  and the guild's owner, see every channel whatever the overwrites say: Discord allows nothing narrower;
  the report is said in the channel after that, and where it had guests and the PATCH failed, it goes to the owner's DM
  and not there; a sweep at the start and once a day deletes channels that ended `task_channel_keep_days` ago (a full done
  category loses its oldest). A 403 turns channels off until the next start (the owner's DM gets one line naming Manage
  Channels and Manage Roles, with the invite link of `INVITE_PERMISSIONS`); the cap and any other failure leave the task as it
  was. Tests: `tests_task_channels.rs`, `runtime/task_channels.rs`'s timer test on the paused clock.
- **A place made for a task is known for as long as it exists** (build 306; `runtime/made_places.rs`). META
  `discord.made.<channel>`, written when a thread, a post or a channel is made. The lane and the routes go when the task moves
  or ends, and a start brings back only the open ones, so the place rule called the rest shared and refused the owner's own
  press there. Now a press, a reaction or a message from one asks what it is (`know_made_place`): private while its guild is
  trusted, its conversation is private and nobody else can view it, shared where that cannot be read. An open question's card
  goes with a task that moves (`Outbox::move_card`; at a start too, for one left behind), and a refused press says what to do in
  one tap (`not_counted`). `places.rs` is as it was: `class` reads what this binding binds. Tests:
  `runtime/tests_made_places.rs`, and the whole story in `tests_task_channels.rs`.
- **His words in a task's place always get an answer there** (build 306; `runtime/task_words.rs`, called by `join_task`). The
  task's model answers them. Where none will, the place does, at once: a task that is over by the kernel's word, whatever the
  board told (how it ended, and which conversation takes the message, said before that conversation begins; a place still
  standing as a running task's is closed too), and a turn that ended with no text after his message, at a budget or a hold.
  **`close this`** as the whole message, from the owner and in a place that is private now, stops the task and closes its
  place; the first line of a channel says so, and the index post in the forum takes the word too (`index_words`). That line is
  written once, so it repeats nothing that changes later. Tests: the end of `tests_task_channels.rs`.
