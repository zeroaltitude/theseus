# Using what the vault holds, by name (issue 26)

Much of Theseus's own configuration is kept in the vault, so the owner expects it to use the vault more widely. It does,
by tools of its own that have the daemon's own wiring to the vault. The rule that holds all of it: **a secret is used by
its name; its value is never asked for and never shown, and it passes through no turn, no card and no record.** The vault's
program in a shell has no session by design (the daemon's token is never given to a command a turn runs). (The floor held
such a command until 2026-12-05; it reads no command line now, and the command runs at its posture, still with no
session.)

## Field names (`look.vault`, `fields_of`)

A setting that reads the vault needs a field's name, and the look listed titles only. `look.vault` takes `fields_of` (an
item's title or id) and gives each field's label, its section if it has one, and a kind from a closed list (`concealed`,
`text`, `email address`, `web address`, `one-time code`, `a note`, ...; a type the program adds tomorrow is `other`).

- One more verb joins the closed set (`secrets::look::Verb`): `item get <id> --format json`, where the id is one the
  program itself listed (`ItemId`, letters and digits only). No string a model wrote is in it. A title that matches two
  items is not guessed between: both ids are given and nothing is run.
- That verb's answer holds the fields' values, beside their labels. It is read by `OpReader::look_item` alone, kept in
  zeroizing memory, and rebuilt by `parse_fields` from `label`, `id`, `type`, `purpose` and `section` only. **The `value`
  key is never read**; a note's text, a url or a field's own reference are not either. A test whose stub program returns
  values (a field, a note, a section's, an odd type's) shows none reaches the result, the record or the ledger.
- The wall, the outside-text hold and the failure classes are the other look's.

## One card to use it (`vault.use`, family `vault`)

The turn names a vault, an item and a field **in words**, a name of its choosing for the secret, and (as `also`, written as
for `config.propose`) the other settings that should read that name: a provider's `api_key_secret`, a program's
`broker.programs.<p>.env.<VAR>`, a server's `auth_secret`. For one run of a program, the run form below takes no card at all.
The daemon:

1. lists the vaults with its own token and finds the one named (by id or name). **Where the account cannot see it, the
   result says so, lists what it does see, and says what the owner can do: grant the account that vault, or move the item to
   one it sees. The vault's maker does not let a service account into a personal vault.**
2. finds the item among that vault's items (by id or title; two of one title are refused with both ids) and the field among
   its fields (by label or id; a section when two share a label).
3. **builds the reference itself**, from the names it found, or from their ids where a name is shared with a sibling
   (the vault's program matches names ignoring case) or has a character a reference cannot carry (anything but letters, digits, space, `-`, `_`, `.`, so a `/`, a `?` or a `#` can never make the reference
   mean another thing); and says on the card when ids were used. A field or a section is written only by a label or id
   that it alone answers to, among the fields the reference reaches (a sectionless field's are all the item's fields);
   when neither its label nor its id is, there is no card and the owner is told to rename one in the vault.
4. **reads the reference once, as a start will, and keeps nothing**: the proof that the item and field are there, that the
   account can read them, and that the field holds something. A failure is told by class (`Failed`), never in the program's
   words, and makes no card.
5. **puts the whole change to the owner as ONE card** (`config_change::put_using`, the path every settings change
   takes). There is no use without a card (issue 54, round 4): a new name may be read by a setting that names it by
   default (the voice's key is read by an audition even with voice off), so nothing is written before the owner's yes.
   `vault_use::classify` decides, by a positive list and nothing else, which proof the card asks:
   - **a pure use** (the secret's own entry, new or re-pointed, and only readers on the list, each set to exactly the
     name: the main model's key, an existing provider's key, an existing URL server's `auth_secret`): no second proof
     ("using a secret must not ask for 2fa", the owner, 2026-11-25);
   - **anything else** (an address, a new server or provider, an MCP `env`, any other setting): `config.propose`'s proof
     for the whole change, at the card and at its yes (`config_change::sensitive_of`).

   The card says the item and field as the owner would say them, that the daemon read it just now, the name it is kept
   under, and **what is given it**: every setting set to that name, and every reader whose field names it by default
   (the main model, GitHub, Discord, the web search, the judge, the voice, Theseus's own MCP server, Google, each AWS
   account), each with where it sends the key when the daemon knows (an existing provider's or the main model's address,
   an MCP server's URL, as a scheme and host). When none is found it says a setting that reads this name by default may
   use it, never that nothing does. A new name's card begins "This gives a secret from the vault a name in the
   settings."; a re-point's says what the name was read from until now and which settings already read it. After the yes
   the card's own restart applies it; the new secret resolves at that start.

**A vault reference is never written by a turn.** `config.propose` (and `also`) refuse a change that writes a `[secrets]`
entry that is not `env:` or `file:`, in words that point to `vault.use`. Before this, a proposal could write any string
that parses: it was never checked against the vault, a title with a slash was silently read as another item and section,
and a `?attribute=otp` read the one-time code, not the field the card appeared to name. An undo may put back a reference an
earlier card showed. `also` may not write `[secrets]`: the tool writes that entry, and it is the one the daemon built.

## One run of one program (`run`, issue 64)

"Using a secret should not be an ask" (the owner, 2026-11-27). The run form puts an item to use for **one run of one
program**: `vault.use` with `run: {program, variable}` in place of `name` and `also` (which it refuses). No card, no
second proof, nothing written to the settings, no restart. The model makes two calls: this, then the run.

1. **The program** is resolved when the form is called: a bare name on the daemon's PATH (absolute directories only), as a
   configured grant's is, or a path with a `/` in the turn's working directory, to its canonical file. What it does with the variable is the
   program's own. The grant is to that path, not to the file's contents: a file put at the same path before the
   run takes it. A run by a bare name is launched as the very path it was matched to, never by a second search of the
   PATH: if the kernel cannot start that file the run fails, and no other file of its name gets the key.
2. **The variable** may not be one that steers how a program is found, loaded or started, or one Theseus keeps for itself:
   `PATH`, a loader's (`LD_*`, `DYLD_*`), a shell's start file (`BASH_ENV`, `ENV`), `GNUPGHOME`, and Theseus's own (`THESEUS*`). A key's own name (`VENDOR_TOKEN`, `API_KEY`) is what the form is for.
3. **The item** is found, its reference built and read once, as for the card (steps 1 to 4 above); the value is kept for
   the run, not read twice.
4. **Every item is given, a key Theseus itself runs on too** (the owner, 2026-12-30, below). The note says when it is one,
   and what reads it (`service.rs`: by the `[secrets]` name it is read from, or by value). One rule older than this stands: the key Theseus contributes with is handed to nothing (issue 160).
5. **A value shorter than the scrubber's floor** (8 characters) could be masked at no exit, and is not given.
6. **The item is remembered, by name**, before the value can reach a program (`used.rs`; the META record `vault.used`: the
   vault, item, field and the reference the daemon built, never a value; one entry per item). **At every start, before
   the daemon serves, each remembered item is read again** (`Core::hold_vault_used`, all at once, within 20 seconds for
   all of them) and held (`vault-used:<n>`), so the exits mask its value in every copy that leaves from the first moment:
   the requests the model is sent, the Discord courier's and the push line's text, whatever record holds it (a read of a
   running job, an earlier step's output, a capped output's kept file, a result taken after a restart). It is the item's
   **current** value that is masked after a restart: a value the item held before it was changed in the vault is not
   known to Theseus. A lent run's own output is cleaned before it is kept at all (step 8). An item unread
   at the bound, or whose read failed, is named in one warning, and the start goes on without waiting for it; it is tried
   again in the background (three more times a minute apart, then once five minutes later) and held the moment a try
   succeeds. A record of the items that cannot be read is not an empty list: the start holds nothing from it, and the run
   form gives nothing, so it is never replaced.
7. **The value is held on the board** (`vault-use:<call>`) from the grant, so the scrubber and every exit mask it, and the
   broker gives it to **the next run of that file in this turn** (`broker/once.rs`): run by its own argv, with no variable
   the call sets, never by a shell, an interpreter or a wrapper around it. A run that does not take it leaves it for the
   next. It ends when a run takes it; when its turn ends, unless a run of that program's file waits on the owner's answer
   (the continuation his answer begins may still take it); and when any later occasion begins in that session (a message,
   a wake, a task's report, a job that ended), before any call that occasion resumes runs. **The turn that asks is noted
   before the vault is read** (`Broker::once_ask`), and whatever ends its grants ends that too, under one lock: a vault that
   answers after its turn is over makes nothing ready, and the call says so. A run in the background is not given it, and its `secret.withheld` row says
   why.
   **The last look is at the spawn itself** (`once::hand_over`), under the session's door that `proc.sudo`'s launch holds
   (`toolrun/waits/inbound.rs`): the wall once more, with another participant's input counted from the moment it reaches the
   daemon. A no takes the key back; the run goes on without it, and its row says why.
8. **What the run printed is cleaned before any of it is stored or read** (`toolrun/loaned.rs`): its result, a batch's
   earlier step, a running job's tail (`job.read`, `job.wait`, the work board's peek and last line) and a cut result's kept
   file. The value is found as it is, in the encodings the exits know, as a shell writes it (`set -x`, `printf %q`,
   `export -p`), and by each of its lines of 8 characters or more (`scrub/lent.rs`). A program that changes the value some
   other way before it prints it is not caught, here or at the exits. A running job shows whole lines only, up to a key it
   has begun to print, and is not followed live (`action.output` says so once). A cut result's kept file holds the last 4 MiB,
   what the result was read from. The spool's own file is what the program wrote, 0600, and goes with the result.
   A record by the run's id says it was lent a key (`loan.rs`, `vault.loan.<call>`: the variable, the reference, and two
   bytes of a salted digest of the value), so a daemon that restarted while the job ran cleans its output with the item read
   again, and **shows none of it when the item cannot be read or its value is another now**: the result then says how the run
   ended and why its output is not there.
9. **The owner is told, and a row is kept, before the key can be used.** One FYI note, with Theseus's reason in its own words,
   the item, the field and the vault as the vault listed them, the program's file name, the variable, the conversation or task, and, when so, that
   the conversation had read text from outside, and **each item in front of the model that the check says steers it**, by its
   kind and where it came from, never its words (`vault_use/steering.rs`: `item_labels::context::standing_in`, so an item that
   is no longer in the context, or whose label he cleared, is not named). With it, in one frame, a `vault.lent` row (`state: ready`). At the
   spawn a second row (`state: handed`): the item, the program, its arguments, the variable, the reason and the run's
   `correlation_id`. **A row that cannot be written gives no key.** A
   write is answered before the disk has it, so the spawn waits until the second row is on disk (`Store::durable`), and with
   it the note and the first row, which came before; **if that fails the program is not started.** How the run ended is the run's own row, `action.succeeded`,
   `action.failed` or `action.outcome_unknown`, by that `correlation_id`; `secret.granted` is written as for any grant. No row
   and no note holds the value, though the reason, an argument, the working directory or the program's own name repeats it:
   each string is masked as it came, before it is folded, quoted or cut, in the notice of the call and the job's row too. The form's own
   notice is written before the vault is read, so its reason and its program are left to the row `ready`. The
   program runs with its arguments as they were given, and the call itself stays in the conversation's record as it was made.
   The note goes to his DM and nowhere else (`outbox::DM_ALONE_KEY`): with no DM that takes approvals it is refused, not
   posted in the conversation's channel. Written is not delivered: Discord may be away, and then the note waits in the outbox. Where
   notes fold, its closed line says that a key was made ready, the item and the program (`outbox::CLOSED_KEY`). No Undo.

### Reading is never asked for

The owner, 2026-12-30: "theseus has been given an already operator trusted subset of 1password, a separate vault,
specifically for its use. READING those keys is intrinsic, and always allowed, though I like the idea of an auditable
notify. WRITING is not allowed, at least not to one of the two vaults configured in theseus."

**What is loosened.** Before, the run form asked on a card after outside text, in a session with an `injection` label, and in any turn his own
typing did not begin (a wake, a task's report, a job that ended), and it refused every key Theseus itself runs on. Now it does
none of these where his own message led to the turn. It also refused every task; a task that his own turn led to may use it now.

**What that lets happen.** A session steered by text it read can hand any key Theseus's account can see to any program it can run, with a notice and no yes. The program can keep or send a copy, which works until the key is changed at its vendor: "one run" bounds what
Theseus hands over, not what the program does. That holds for the sudo password and the signing passphrase while they lie in
that vault: `proc.sudo` tells him of each command and the signing door is as it was, but a program that has the sudo password
can itself run a command as root where sudo takes a password, and is not told as one. Spending on a lent key is not in Theseus's budgets. What limits it is what
Theseus's vault account can see, and the note and the rows. An item that must not be lent is moved to where that account cannot see it.

**What is not loosened.** Using a secret in the settings (`name`) changes the settings, and keeps its card. `http.request` sends
a key out, and keeps its asks and its refusal of keys Theseus runs on. The signing door and every outward act keep theirs.

**The owner's own vault is never written.** `secrets/write.rs` refuses every write to it, by its name or its id
(kept there as fingerprints, since the source is public), before any command runs, whatever its account is given. A keep in
another vault keeps its card (`vault-keep.md`).

A request the daemon itself makes carrying a key (no program) is not this form: it is `http.request` (issue 65,
`key-request.md`), which reads, holds and masks the value as this form does and sends it in one HTTPS request.

## Who may, and what an injected turn can do

The wall is the settings tools' (`wall.rs`): the owner's own turn in a private place, never a job, a task, the self loop, an
MCP client's session or a shared place. **When the turn has read text from outside since the owner's last
message**, `[content_based_security] outside` decides (issue 54): at `"notify"`, the default, the call
goes on and the owner is told once in an FYI note; at `"ask"` it is asked at the gate before the daemon reads anything from
the vault (`vault_use::ask_if_outside`), with Approve and Decline only. The tool is in `routine::grant::NEVER`. At either
setting the use itself is then a card: nothing is written before the owner's yes, and it warns when an item in the
request's context seems to steer. No label asks by itself (build 316): the note of a key's use names the item instead.

**The run form is not asked** ("Reading is never asked for", above) in a turn that is the owner's doing, and is asked in any
other (`once::ask_unless_his`): one whose own message a job or an agent's process sent, where the place rule would let it be
his input, and one that no message began and nothing shows a turn of his led to. The second is read as `proc.sudo` reads it
(`exchange::cause`, `sudo.md`): a wake, a report or a job that ended is followed back to the message that caused it, so a
guest's wake that fires after the owner wrote about something else is the guest's. Its wall is `wall::read_refusal`: the
settings tools' wall, and also a task the owner's own turn led to, at any depth, by the call that opened each. Each parent in
between must be the owner's execution, and none may be a routine; what the record does not show is refused.

The tool has no field that carries a value, and its description and the family's always-seen summary say that a secret is
used by its name, that its value is never asked for, and that the vault's program in a shell has no session by design.

## Keeping a new secret

Not here. The design for keeping a secret the owner gives (a card's own form, never a chat message) is a note for the
owner's answer first; no code for it exists.
