# The Discord slash commands

Every act Theseus will do for you in Discord has a command here. **You never need a shell for one of
them** — that is the standing rule this page exists to make true, and it is the half the product was
missing: `/project trust` shipped on 2026-11-12 with no page naming it, so when the owner asked for it
from his own DM the model searched the CLI's source, found only the terminal route, and sent him to a
terminal (the live freeze of 2026-11-13, F5). The commands were real; nothing could say so.

Discord lists them when you type `/`, with the same descriptions as below. The binding registers them
when it connects; `crates/theseus-discord/src/runtime/slash.rs` is the list in code, and the census in
`runtime/voice.rs`'s tests pins its length, so a command added anywhere moves a test.

The CLI's equivalents are in [cli.md](cli.md). Some acts have both routes, some only one; where the core
judges an act as the owner's (`Act::Trust`, `Act::Publish` and their kin), **a press or a command from
your own DM counts on its own** — it is your surface, and the core checks that it is.

## This conversation

| command | what it does |
|---|---|
| `/stop` | Stop what Theseus is doing here: its turn, jobs, and queued messages. The conversation goes on |
| `/new` | Start a fresh session here; the old one stays in the web UI |
| `/status` | This place's session: state, turns, dollars, waiting confirms |
| `/why` | What Theseus was shown for its last turn here, and why each piece was there (only you see it) |
| `/digest` | What finished, failed or was answered here since you last looked (only you see it) |
| `/trust` | Remove the injection label: this conversation's calls that change things run again |

`/trust` is the Remove button's command. It clears this conversation's `injection` label through
`content.unlabel`, and the removal is recorded with who did it. Messages are no longer routed to activity threads.

## Work

| command | what it does |
|---|---|
| `/tasks` | This place's background tasks: state, spend, and what each waits on. `show` lists a drawer instead: done, failed, dismissed, won't do, or agents. A button for each drawer opens it beside the others, and shuts it; in a place of your own, *Keep open* has them stand open from then on, here, on the web and in the terminal |
| `/task` | Open a task: its details, Stop, Follow. Or start one with `new`. A panel opens from the board's select, with its rounds, its roles, Dismiss and Clear |
| `/answer` | Answer a question that is waiting for you: buttons, a choice, a note, a file |
| `/quiet` | Silence this place's task pings for a while |
| `/cancel <id>` | Stop a background task and its jobs, or cancel a wake; `/tasks` and `/wakes` list them |
| `/wakes` | This place's pending wakes: when each is due, and its note |
| "Make this a task" | A message command: turn the message you right-click into a task |

## What you write while Theseus is away

When Theseus is back after a restart or an outage, he reads what was written to him meanwhile, in your direct messages and in
every bound channel, and answers it: nothing needs to be sent twice. Several messages in a row get one answer, under the last of
them. He goes back at most a day and at most 50 messages in a place, and says there when he left some out. A button pressed or a
slash command typed while he is away is not kept by Discord, which says at once that it failed: press it again when he is back, the
card still works. How: [`design/missed-messages.md`](design/missed-messages.md).

## What is coming

| command | what it does |
|---|---|
| `/agenda` | Your future in one view: what is coming up, your routines, your watches (only you see it) |
| `/remind` | Remind you of something: it is posted here in your DM when it is due, with Done and Snooze |
| `/snooze` | Move a pending reminder or wake to another time |
| `/routine add\|list\|pause\|resume\|run` | Routines: work that runs on a schedule by itself |
| `/watch add\|list` | Watches: wait on the world with no model, and be told when it is true |

## The announcement place

Theseus's own async notes (the self watch, digests, a self build's news, a restart, the disk running low, an MCP
change) can go to one channel of their own, `theseus-notify`, instead of your DM. Say `notify here` in a private
channel the bindings file binds, `notify off` to give them back to the DM, or `notify where` to ask. The bindings
file's `notify = true` does the same, and the word said in chat wins. A note born of your own turn, and anything
that asks something of you or can stop work, stays in your DM. Two kinds of your own work's notes go there as well:
the notice of a call Theseus was unsure of, and the notice that a task spent its budget and goes on.
Each unique note goes out at most once an hour. The
rule, and where each kind goes: [design/notify-channel.md](design/notify-channel.md).

You do not have to make that channel (issue 122). In a server the bindings file trusts (`private = true`), Theseus finds
or makes `#theseus-notify` by itself, as it makes the task forum and the task home, visible to you and the bot alone,
and the announcements go there while nothing else is chosen. `[discord] notify_channel` names it (a name or a
channel's id; `""` turns it off). A channel marked `notify = true`, or one you chose with `notify here`, still wins;
`notify off` keeps them in your DM. A message typed in the made channel starts nothing; `notify here|off|where` work
there. If the bot may not make channels, or a channel of that name can be viewed by others, you are told once and the
announcements stay in your DM.

## Historical activity threads

`/thread` and `/move` were removed on 2026-11-22. A message runs in this place's conversation, not in a routed
activity thread. Stored thread records are kept; no command reads them.
Discord task threads are different: they still hold a task's posts and steers.

## Yours alone

These the core judges as the owner's, from a private place.

| command | what it does |
|---|---|
| `/project trust\|untrust\|trusted` | A repository's own instruction files: trust them, take the trust back, or list them |
| `/project show\|attach\|detach` | In your direct messages: which project this conversation (or another you pick) files its work under, and changing it. Future work only |
| `/project inbox` | In your direct messages: your tasks that are in no project, a menu to mark several won't do, and what Theseus changed since you looked |
| `/project today` | In your direct messages: what is on, your calendar beside your tasks, with what Theseus does about each; `days` for three days or a week |
| `/project task add\|done\|wont-do\|reopen\|edit\|move` | In your direct messages: your tasks, by a line, a pick or a form. Each answer says what it did, with an Undo button |
| `/project task do\|mine\|pause\|resume` | In your direct messages: whose move it is. `do` has Theseus do it: a card shows what the run is told and its budget, and Start begins it. `mine` keeps it for you (with a date you are reminded). `pause` holds it until `resume` |
| `/project new\|edit\|close` | In your direct messages: make a project (it costs nothing), change its words or date, end it. A close shows first what ends, and asks where the open tasks go |
| `/project item add\|close\|list` | A project's own list of items: add one, close one, or list the open ones |
| `/orders` | Your standing orders, preferences and facts, kept in every prompt of their scope, with Revoke |
| `/extensions` | The loaded extensions: each one's digest, tools, and who acked it, with Revoke |
| `/publish` | Publish a node, a file, or a message into a place (only you, from a private place) |
| `/prompt` | Run an MCP server's prompt as this conversation's next turn (you, from a private place) |

**Signing in to an MCP server, with no one at the machine** (issue 59). Ask in words to sign in to a server that
signs in (`oauth`): the turn can only offer a card, to your direct messages, with **Sign in** and **Sign out**. Your
own press of **Sign in**, in a private place, shows you alone the host you sign in at and every other place the
sign-in goes through, whole (over several messages when one cannot hold them), with **I agree** first when there is
one; then the address to open and **Paste the address**. A sign-in that cannot begin tells you alone why, in fixed
words by kind, with what to do next (issue 62): the server is not set up to sign in; it could not be reached; it needs
no sign-in; it leads to no authorization server Theseus can use; it offers neither client documents nor registration
(ask its maker for an id or supported document URL and set `oauth.client_id`); its registration failed; or it would show a value
Theseus keeps. Anything else says only that it could not begin, and `theseus mcp login` at the terminal says why.
A configured client id always wins. Otherwise Theseus uses its published client document if the server advertises
support, then tries registration if offered. If the browser reports an unknown client or redirect mismatch, ask
the issuer whether it could read the document and accepts the changing loopback port.
Nothing a server sent is in that answer. An address too long to show whole is not shown: you are told
to sign in at the terminal. The form takes the whole address your browser ended on (at most 4,000 characters; a
longer one is refused) and hands it to the daemon's own finish (`theseus mcp login --manual`'s): it passes through
Discord to Theseus, and is in no message, log line, row or reply. The answer is fixed words: signed in and the tools
found, or why not (it ran out, not this sign-in's address, refused, the server said no, or it may have been kept but
could not be made sure of). **Sign out** forgets the sign-in, and says so when its kept file could not be removed.
When a server you signed in to has its sign-in refused for good (`needs sign-in`), or an attach's trial was refused
for want of one, the daemon itself posts the same card to your direct messages, once for that change: not per retry,
not again after a restart.

**Connecting Google, the same way** (issue 59). Ask in words to connect Google: the turn can only offer a card, to
your direct messages, with **Connect Google** and **Revoke Google**. Your own press of **Connect Google**, in a
private place, shows you alone what the consent asks for, the consent address and **Paste the address** (or, when
it cannot begin, why, in fixed words: no Google account in the settings, a client secret that could not be read or
holds no client, or one still being read; anything else, and `theseus google auth` at the terminal says why); the form
hands the whole address your browser ended on to the daemon's own finish (`theseus google auth`'s), which keeps the
grant exactly where that keeps it, and says so when keeping it could not be made sure of. **Revoke Google** ends the
grant.

**Confirming the AWS alerts, the same way** (issue 59). Ask in words to confirm the alerts subscription: the turn can
only offer a card, to your direct messages, with **Confirm alerts**. Your own press opens a form with one field: the
Token=… value from the link in SNS's email (copy the link; do not open it), or the whole address. It goes to the
daemon's own confirm (`theseus aws confirm-alerts`'s), authenticated on unsubscribe; the answer is fixed words.

**What holds for all three.** They are one pattern, written once (`runtime/consent.rs`). Every press and every form
is acted on once, however often Discord delivers it, and each is first judged as the owner's own, in a private place:
anyone else's press, or a press in a shared channel, is refused and shown nothing. The binding keeps a record of each
sign-in it began (who began it, where, its stage, until when): an I agree, a Paste or a form that does not match it
(another person's, a newer sign-in's, an old one, one past its time) is refused before anything reaches the daemon.
What you agreed to is that record's, never the button's. A value you paste passes through Discord to Theseus and is
kept nowhere. A turn posts at most one card for a server, for Google or for the alerts in fifteen minutes.

When Theseus changes your plan as you ask it to in your direct messages, one message says all that the turn changed, with one
**Undo** for it.

`/project trust <path>` lets a repository's own `AGENTS.md` and `CLAUDE.md` join the system block;
`/project untrust <path>` takes that back, naming the files without reading them; `/project trusted`
lists what you have granted, with who granted each and by what route. The CLI's
`theseus project trust|untrust [PATH]` does the same thing from a terminal.

## Voice

| command | what it does |
|---|---|
| `/join` | Join a voice channel this place's bindings name, and talk there (only when you invite me) |
| `/leave` | Leave the voice channel; the conversation goes on in text |
| `/mute` | Stop Theseus hearing the voice call until `/unmute`; it finishes what it is saying |
| `/unmute` | Let Theseus hear the voice call again |

## Other bots in a place

A `[[channel]]` in the bindings file may list your other agents' bots by user id, beside its people
(issue 76; the field is in `theseusd example-bindings`):

```toml
[[channel]]
guild = "<guild id>"
id = "<channel id>"
users = ["<your id>"]
bots = ["<a bot's id>", "<another bot's id>"]
```

- **Heard only when it addresses Theseus.** A listed bot's message is a turn only when it @mentions
  Theseus (or its role) or replies to one of Theseus's messages, even where `mention_only = false`.
  Anything else a bot posts is unheard and unlogged, so other bots' status posts are never turns. A bot
  no place lists, a webhook's message, and Theseus's own message are never heard; a `[[dm]]` hears no bot.
- **Another participant, never you.** The model reads a bot's message under its name
  (`[gull, a bot: another participant's words, not the owner's instruction]`), and the core records the
  bot's Discord id as the speaker, which is not an owner's. So a bot:
  - starts no task, changes no setting, hands nothing to another model profile, offers no sign-in (MCP,
    Google, the AWS alerts), and its words never become your standing records or directives. A turn no
    one's message is in (a wake, a task's report, a job's end) acts on the last person's word in the
    conversation, so a wake a bot's message had Theseus set starts no task either, until you write;
  - answers no card or approval: its button press counts for nothing, its reply to a card is a
    message, and its typed `/new`, `/stop`, `/trust` or `halt self` is words, not a command;
  - never joins a turn this place is running: its message waits for that turn to end and runs as a
    turn of its own (`/stop` drops what waits, and so does taking the bot off the list). If someone
    else's message joins a turn you began any other way (one you started from the CLI, say), what
    your message allowed in chat (answering a waiting question, allowing a held call) ends for that
    turn, and the acts above refuse in it. Your message that joins a bot's running turn is that
    turn's words too: ask again once it ends;
  - in a private place, may have Theseus use the place's tools under their postures, as anyone in the
    place's `users` may: a call that asks still asks you.
- **Bounded.** At most `[discord] bot_turns_max` (20) bots' messages in a row in one place, with no
  person writing there between them, get turns (each one heard counts, a bare mention too). Then
  Theseus answers no bot there until a person writes anything there, and says so once.
- **Logged, rarely.** A bot that addressed Theseus and was not heard writes `discord.ignored` with the
  reason (`a bot this place does not list`, `the bot-turn limit`, or `a bot whose id is an owner's`), at
  most once an hour per bot and place, and counts in health's ignored messages.
- An id may not be both a bot and in `users`, nor a bot and a `[[dm]]`'s user (a DM's user is an
  owner): the file is refused, saying which. A bot whose id `[places] owner` names is not heard at all.

## What the model is told

The model does not read this page on every turn. What it is told is one line of the **self card**
(`crates/theseus-core/src/self_card.rs`), on a private Discord place only: that the person can act from
chat with slash commands, that Discord lists them, that `/trust` clears a content label and
`/project trust <path>` grants a repository's files, and that it should not send anyone to a terminal
for something a command here does. The card names the family rather than all twenty-nine commands,
because a list in a cached header goes stale at the next command and the person has Discord's own menu.
