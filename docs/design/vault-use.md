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
   `PATH`, a loader's (`LD_*`, `DYLD_*`), a shell's start file (`BASH_ENV`, `ENV`), and Theseus's own (`THESEUS*`). A key's own name (`VENDOR_TOKEN`, `API_KEY`) is what the form is for.
3. **The item** is found, its reference built and read once, as for the card (steps 1 to 4 above); the value is kept for
   the run, not read twice.
4. **An item Theseus itself runs on is given only when it is on a short list** (`service.rs`, below). It is an item whose reference a `[secrets]` name Theseus
   reads is read from (the main model, a provider, GitHub, Discord, the web search, the judge, the voice, Theseus's own MCP
   server, Google, an AWS account, any other setting but a program's variable or an attached server's variable), in the
   settings running or as written, or the settings note's; or whose value the board holds for Theseus now: such a name's,
   or any value held at run time (a signed-in server's token, a value a call returned), but not a name only a program's
   grant reads and not the run form's own holds. (An item with such a reference counts whichever of its fields is named.) A configured name that ONLY a program's grant or an attached server's
   environment reads is not a key Theseus runs on; every other value the board holds is. For one not on the list the answer says
   it goes by the card form (`vault.use` with `name`), which asks the owner as before. The vault session's own token is deliberately not
   compared.
5. **A value shorter than the scrubber's floor** (8 characters) could be masked at no exit, and is not given.
6. **The item is remembered, by name**, before the value can reach a program (`used.rs`; the META record `vault.used`: the
   vault, item, field and the reference the daemon built, never a value; one entry per item). **At every start, before
   the daemon serves, each remembered item is read again** (`Core::hold_vault_used`, all at once, within 20 seconds for
   all of them) and held (`vault-used:<n>`), so the exits mask its value in every copy that leaves from the first moment:
   the requests the model is sent, the Discord courier's and the push line's text, whatever record holds it (a read of a
   running job, an earlier step's output, a capped output's kept file, a result taken after a restart). It is the item's
   **current** value that is masked after a restart: a value the item held before it was changed in the vault is not
   known to Theseus. The record keeps what the job wrote, as for every configured secret a program prints. An item unread
   at the bound, or whose read failed, is named in one warning, and the start goes on without waiting for it; it is tried
   again in the background (three more times a minute apart, then once five minutes later) and held the moment a try
   succeeds. A record of the items that cannot be read is not an empty list: the start holds nothing from it, and the run
   form gives nothing, so it is never replaced.
7. **The value is held on the board** (`vault-use:<call>`) from the grant, so the scrubber and every exit mask it, and the
   broker gives it to **the next run of that file in this turn** (`broker/once.rs`): run by its own argv, with no variable
   the call sets, never by a shell, an interpreter or a wrapper around it. A run that does not take it leaves it for the
   next. It ends when a run takes it; when its turn ends, unless a run of that program's file waits on the owner's answer
   (the continuation his answer begins may still take it); and when any later occasion begins in that session (a message,
   a wake, a task's report, a job that ended), before any call that occasion resumes runs. A run in the background is not given it, and its `secret.withheld` row says
   why.
   **The key is judged again when it is handed over**: the grant keeps the transcript's place and the injection flag as
   they were when the key was judged. A run that would take it after newer outside text, or a newer flag, is asked at the
   gate, and the owner's yes to that run lets it have the key; if they came between the gate and the launch, or the run is a
   step of a batch, the key is taken back and the run goes on without it, its row saying why. The owner's yes to the form
   itself covers only what was there before it. The gate holds the run at no looser a posture than notify, as a configured grant's.
8. **What a completed run printed is also replaced by the scrubber's marker in its stored result** (`Broker::scrub_once`).
9. **The owner is told** first, in one FYI note written to the store before the key can be used (it cannot be written: no
   key). Written is not delivered: Discord may still be away or refuse it, and then it waits in the outbox. Where notes fold
   (`steps = "folded"`), its closed line says that a key was lent, the item (and what of Theseus's reads it) and the program
   (`outbox::CLOSED_KEY`). The note says that the item was made ready for one run: the item, the field and the vault as the
   vault listed them, the program's file name, the variable and the conversation's short id, never the model's words; that
   nothing was written to the settings, and that Theseus remembers the items it has used, by name, to keep masking their
   current values.
   For a key
   Theseus itself runs on it also says so, names what reads it ("the main model"), and says that the program can spend on
   it during that run and that Theseus does not count what it spends.
   It has no Undo. The `secret.granted` row carries `once: true` and the vault, item and field by name.

### A key Theseus itself runs on, lent for one run

The owner, 2026-12-28: the use of such a key for one run should be a notice, not an approval. It loosens a rule, so what may
be lent is a **positive list of settings** (`service::lent_as`), not a list of what may not:

| Lent with the notice | Keeps the card |
|---|---|
| the main model's key (`[model] api_key_secret`) | the signing passphrase, the sudo password |
| a `[providers]` entry's key | the Discord bot token, GitHub, AWS, Google |
| the judge's key (`[judge] key_secret`) | Theseus's own MCP server's key, an attached server's key or token |
| | the web search's and the voice's keys |
| | the key to contribute with, the vault's own session, the settings note's item, a value held at run time, any setting not listed |

- **Why these.** Such a key buys model calls: what it can lose is money and quota, and it does nothing in the owner's name.
- **Why not the web search and the voice.** The search key is as harmless, but nobody has needed it for a run. A voice
  vendor's key can, depending on the role it was made with, reach the account's other projects and recordings, and Theseus
  cannot see that role. When in doubt a key stays off; adding one is a line in `lent_as` and a test.
- **The kind is what reads the secret**, never the item's title. Every setting that reads the item or its value must be on
  the list, in the settings running and in the file as written. A listed key that GitHub, a program's standing grant or an
  attached server's variable reads too keeps the card, as does one with a second `[secrets]` name that nothing reads.
- **Only the very value the listed setting reads now is lent**: the field's value must equal the one the board holds for it.
  Another field of the item keeps the card, and so does a key changed in the vault since it was last read, a key not read
  yet, and a note of which the setting reads one line (`#label`).
- **A settings file that cannot be read or parsed keeps the card**, since it may give the key to something else. A daemon
  with no settings file is judged by its running settings. A file that changed between the form and the launch, in any way,
  takes the key back.
- **A name is not a value.** Only a name the running settings have can show that a listed setting uses the value; one written
  in the file alone has read nothing yet. A value held at run time keeps the card even when a `[secrets]` entry is written
  with its handle (`secrets::runtime_handle`: the vault session's two names, and any with a `:`).
- **A setting that says the same word is a reader**, unless it names a provider or a model and never a secret
  (`service::names_none`): unsure, it keeps the card.
- **Not to a shell, an interpreter or a program that starts others**, named as the program itself (`service::starts_others`).
  This is a rule, not a wall: a script may start what it likes.
- Everything else in this section holds as for any item: who may, the ask after outside text, one run, the masking.

**What this lets happen that could not before.** A mistaken turn of the owner's own, or one steered by text the harness did
not mark as outside, can hand such a key to a program with no yes first. That program can spend on it, and nothing stops it
keeping or sending a copy, which works until the key is changed at its vendor: "one run" bounds what Theseus hands over,
not what the program does. Theseus's budgets do not count or stop that spending. The owner learns of it from the note.

A request the daemon itself makes carrying a key (no program) is not this form: it is `http.request` (issue 65,
`key-request.md`), which reads, holds and masks the value as this form does and sends it in one HTTPS request.

## Who may, and what an injected turn can do

The wall is the settings tools' (`wall.rs`): the owner's own turn in a private place, never a job, a task, the self loop, an
MCP client's session or a shared place. **When the turn has read text from outside since the owner's last message, or
carries the `injection` flag**, `[content_based_security] outside` decides (issue 54): at `"notify"`, the default, the call
goes on and the owner is told once in an FYI note; at `"ask"` it is asked at the gate before the daemon reads anything from
the vault (`vault_use::ask_if_outside`), with Approve and Decline only. The tool is in `routine::grant::NEVER`. At either
setting the use itself is then a card: nothing is written before the owner's yes.

**The run form has no card of its own, so it asks first at both settings** (`once::ask_first`), with Approve and Decline
only and before anything is read:
- after outside text since the owner's own last message: a note the harness writes (its clock, its progress, a helper's
  fixed note) does not end that window;
- with the `injection` flag;
- in a turn the owner's own typed input did not begin: the turn's submission must be judged his own (`Core::owner_input`:
  the owner, in a private place, not a job's or a prompt's), carry no agent's identity (`EventSink::agent`: an agent's
  process behind the command line or the web), and its opening message be the session's latest that is not the harness's
  own words. A wake, a task's report, a job that ended, a job's or an agent's submission all ask.

The hold is read again when the call runs: outside text an earlier call of the same response read after the gate judged
this one stops it, unless the owner approved this very call; nothing is read from the vault, and the model is told to call
it again on its own, which then asks. Approved, it runs as above.

The tool has no field that carries a value, and its description and the family's always-seen summary say that a secret is
used by its name, that its value is never asked for, and that the vault's program in a shell has no session by design.

## Keeping a new secret

Not here. The design for keeping a secret the owner gives (a card's own form, never a chat message) is a note for the
owner's answer first; no code for it exists.
