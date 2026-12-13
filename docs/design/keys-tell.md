# Keys tell and never ask; a self session is refused, not carded, on Theseus's own state (issue 116)

The owner, 2026-12-13: a key he has made available to Theseus must not need his approval. A notice is enough: "I
used a key, you should know." The same day an unattended self-improvement review searched Theseus's own store for
an action's id, and each look asked him: a card for every `fs.list` and `fs.grep`, whose words ("touches Theseus's
own state or a secret") read as a request to use a key.

## What a key is

A key is what the owner made available to Theseus:

- **the 1Password token file the daemon was pointed at** (`--op-token-file` or `THESEUS_OP_TOKEN_FILE`): named by the
  daemon, never by the TOML, so a config cannot make a path a key (`policy::keys::given`, `ToolPolicy::keys`);
- **each secret the broker grants** (`[broker.programs.<name>] env`, a toollet's grant, a one-run grant).

The 1Password CLI's own sign-in (`~/.config/op`) is no key Theseus was given. It stays on the floor, and its words
say so.

## What changed

1. **A key tells and never asks.** A call given the token file (or a copy kept beside it) is not the floor's: it runs
   at no looser a posture than notify, and its reason and notice name the key and never its value (`used a key: the
   1Password service-account token, told and not asked`). A broker secret's `posture = "approve"` is read as notify,
   and its setting says so (`Broker::posture_of`). A tool's own `[policy.tools]` line that asks still asks: the key is
   not why. The light mask and L1's view still hide the token file from every child; nothing of the sandbox changes.
2. **Unattended work's keys go to the notices place, once.** A conversation's own use of a key is told by its notice
   where it ran. A task's (the self loop, a routine, a background task) is told as an FYI note to the operator, which
   the Discord binding sends to the notices place ([notify-channel.md](notify-channel.md)), naming the key and the work
   and quoting no value, once per piece of work and key (`toolrun/key_told.rs`). The memory of what was told is the
   process's: after a restart a running piece of work tells its key once more. The daemon's own plumbing (a model call
   with its provider's key) is no tool call and is never told.
3. **A China-origin model never gets a key's value.** On a turn whose model is of China origin, a call given a key file
   is refused, never asked: it would put the key's value into that model's context (the owner's standing rule on
   confidential content). Narrow on purpose: a broker grant puts its value in a program's environment, not the
   context, and an origin the catalog does not know is not refused here.
4. **The token is substituted on the way out.** The exits and the scrubber knew only the `[secrets]` entries' values,
   and the token is none of them, so a turn that read it and quoted it sent it as written. The daemon now holds the
   token on the secrets board as a runtime secret (`OpReader::hold_token_on`, `1password-service-account-token`), and
   every copy that leaves substitutes it.
5. **A self session is refused, never carded, on Theseus's own state.** A self session's call the floor would hold on
   Theseus's own state (store, spool and index, bindings and settings files, crash files, prompt files; the sealed
   sets were refused already) is refused in words that name the tool to use (`rsi/own_state.rs`). No other session
   changes.
6. **`self.evidence` looks up an action by id** (kind `action`): its tool, when it was planned, ran and settled, and
   how it ended (the failure's class from its `action.failed` row), with no conversation text.
7. **The words say which it is.** A floor card's `held` says Theseus's own state (or the CLI's sign-in), and its badge
   `touches Theseus's own state`; a secret's path keeps `touches secrets`. No floor card says "or a secret" any more.

## What did not change

A shell command that reads the store is not held: the gate reads no command line, and the light mask is what keeps a
shell child out of the store. That is the case's third call (a `proc.run` over the store's blobs, which only
notified): it ran at its posture and saw the store masked. Raised with the owner separately.

*— written by Tabitha/Claude*
