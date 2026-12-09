# The wall: a trusted channel is the owner's own place, on his own turn (issue 91)

The owner marks a guild channel (or a whole guild) `private = true`: his word that he trusts the place. Theseus offers
such a place every tool the command line has. Until issue 91 one wall still called it shared: the settings wall
(`config_change/wall.rs`) asked that the owner be *alone* in the place, and a guild channel is never alone, "whoever is in
it" (`capture::owner_alone`). So in a trusted channel `look.theseus` answered "this one is shared with others".

## The rule now

The wall asks four things, in this order, and refuses in the words of the first that fails:

1. **The place's class is private** (`PlaceClass::Private`): the terminal and the web UI, a DM with the owner, a guild
   channel the bindings bind `private = true` (its own word or its guild's), a thread's virtual place. The owner's word
   is the whole test: a place he did not mark stays shared and is offered the public tools only (`places::refusal`).
2. **It is not a task's session** (a routine's run is one).
3. **The execution's principal is the operator's**: not an MCP client (`mcp`), the self loop (`self`) or a job.
4. **The turn is not another participant's** (`TurnCtx::others_turn`, the check `proc.sudo`, `mcp.restart` and the
   MCP, Google and AWS offers already used): a guest or another agent's bot wrote the message that opened the turn or
   one that joined it while it ran, or a job's `theseus ask` did, or the turn has no input of its own and another
   participant wrote last. A turn another person drives in the owner's trusted channel leaves every owner-only tool
   refused, in words that say it is another participant's turn, in the tool's own name (`wall::words`, `wall::OTHERS_TAIL`).

`wall::judged` is the pure rule over `wall::Facts { class, task, others, principal }`; `wall::refusal` reads the facts
from the turn (the turn's history only when the earlier clauses have not refused already).

## Who keeps the wall

`config.propose`, `config.show`, `config.history`, `config.undo`, `config.propose_file`, `config.read_file`,
`daemon.restart`, `vault.use`, `vault.keep`, `http.request` (the keyed form), `mcp.attach`, `mcp.detach`, the looks
(`look.theseus`, `look.vault`, `look.work`, `proc.list`, `host.info`), the profile tools (`profile.ask`, `profile.hold`,
`profile.run`), `ontology.proposals_offer`, `proc.sudo` and `mcp.restart`. Every one says a refusal in one wording
(`wall::words`, or the proposal's words renamed for the settings tools, `wall::for_tool`). The census
`config_change::tests_wall` walks the source for each file that asks the wall and holds the list of tools against the
matrix that drives each through a trusted channel (the owner's turn: allowed; another person's, one a guest's message
joined, a task, a shared channel: refused; his DM and the terminal: allowed as before).

## What did not change

- **The hold on a call after outside text** (`look::ask_if_outside`, `config_change::hold`): a turn that has read another
  person's words, a page or a flagged source since the owner's last message is asked first, in a trusted channel as
  anywhere. It is a separate gate from the wall.
- **Shared places** (places the owner has not marked private) keep the public tools only.
- **Every other user of `capture::owner_alone`** keeps its meaning (the terminal and an owner's DM; a guild channel is
  never "alone"). Each acts on the owner's words or shows what is private to him, and a trusted channel has other
  writers whose words can be mixed into a turn: the owner's own words as standing records, the observer's cards,
  `self.file` and `self.pause` (each with a wall of its own), the secret's typed value, the reply hold and the capture
  judge. The owner can revisit them one by one. The wall alone changed.
