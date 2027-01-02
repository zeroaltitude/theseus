# The two things Theseus needs, and what is added (issue 177, build 376)

Claude and Jev: a key each, which only the person can get. A maker who is down never keeps Theseus from working.

**Everything else is an addition, and its absence is no fault.** Each has one way in, ours: `theseus init`, a key under `[secrets]`,
a word in the first line of health. `ADDITIONS` lists web search and Discord. `needs::settle` decides once, at the start, whether each
is there, and turns it off for the whole program where it is not: no `web.search` is registered, and Discord's binding hands over to
`theseus-discord`'s `desk.rs`, which takes what the outbox holds for the owner and writes it into the conversation Notices
(`Core::tell_here`). Senders ask `PlaceRule::owner_reached`, and not whether a DM is bound. A question posts nothing there: every
surface asks it itself.

## Where it is

- **The list:** `NEEDS` in `crates/theseus-protocol/src/setup.rs`, in the order they are asked for. The questions of `theseus
  init`, the words of a Theseus that lacks one, and the tables in the README, `docs/setup.md` and `docs/agent-setup.md` come
  from it (a test writes the tables with `THESEUS_WRITE_DOCS=1`).
- **Which are lacking:** `needs::lacking` in `theseus-core/src/config/needs.rs`. It reads the settings alone: no entry under
  `[secrets]`, the template's placeholder still there, or the part turned off by `enabled = false` (for Jev also by an older
  Theseus's `max_mode`, which reads as that; the step takes it out on a yes). Never a key, a file, a variable or the network, so
  the answer cannot change by itself from one day to the next.
- **The try:** `provider::key::takes`, one small request to each maker, read off the status alone: `Yes`, `No`, `Unpaid`,
  `NotKnown`. Asked where a person gives a key, and by `theseus init --plan` until the running Theseus has it.
- **The step:** `theseusd/src/init/mine.rs`. One way through it, new or again: what is there and works is said; what is missing or
  refused is asked for, tried, and in the settings before the next question. Discord is there once the bot knows its person
  (the bindings file).

## A Theseus that lacks one

It starts and serves, and refuses every turn before it begins (`TurnRunner::await_secrets`, class `not_set_up`) with what is
missing and the command that mends it. Nothing starts by itself meanwhile, and no model and no judgment is paid for: the
driver starts no turn, takes no task and fires no reminder and no routine, so what falls due waits whole for the Theseus that
has both; the nightly work is not begun, and Jev is asked nothing, though its key may work. Health's
first line, the log and `theseusd check` say the same.

It does not refuse to *start*, on purpose. A refusal at the start strands people: an update that installs before it checks, a
self install that is judged by health and put back, settings kept in 1Password whose bad edit takes the place of the good copy, a plain
restart with no way back, systemd using up its starts.

`config.propose`, an undo and a card's yes refuse a change that would take one away (`needs::taken_away`), and an edit of a vault's
note that does is held. `scripts/setup.sh` asks the new build (`theseusd config --lacks`) before it replaces an older one.

## A key that is named and does not work

That lacks nothing. The vault does not answer, the file is gone, the maker refuses it, the maker is down: Theseus goes on
without that part, says so where it says it today, and has it back when it is back.

A key that was given and could not be checked is kept, and said not to have been seen to work; it takes the place of one that is
there only on a yes. A new key gets a file of its own, so an older one is never written over.

## A scratch Theseus

`theseusd --scratch`, or `THESEUS_SCRATCH=true`, works with the keys it has, for a try, a test or a bench. Health's first line says
so. It is on Discord only through a stand-in (`[discord] gateway_proxy`), never on its owner's bot. `.cargo/config.toml` sets the variable for `cargo test` and `cargo run`; the sims, the exam and the benches set it
themselves. `[judge] enabled = false` is for such a one: it is honoured everywhere, and any
other Theseus counts the part as lacking.
