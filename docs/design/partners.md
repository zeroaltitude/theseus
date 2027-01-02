# Two Theseus servers, paired

Another Theseus, the owner's own or a friend's, that this one knows by its key. Either can ask the other something. It is step two after
[identity.md](identity.md). Code: `crates/theseus-mcp/src/link.rs` (the line), `crates/theseus-core/src/partners.rs` and `partners/line.rs`
(who, and the network), `crates/theseus-core/src/rpc/partners.rs` (the owner's methods, and a partner's question).

## How two come to be paired

| | At Lantern | At Halcyon |
|---|---|---|
| 1 | `theseus partner connect halcyon.example:7443` | |
| 2 | sees the code, waits | `theseus partner wait` shows Lantern, its key and the same code |
| 3 | | its owner says yes |
| 4 | is asked once more, with Halcyon's key and the code | |
| 5 | its owner says yes: paired | paired |

- **Nothing is kept before the second yes.** A no, a break or ten minutes leave nothing at either end. Of any exchange the last message can
  get lost: Lantern keeps its record before its first question, and Halcyon keeps its own when that question comes. If it never comes, Lantern is
  told at the next try that it is not known, and drops a record that never carried a question.
- **Why a code.** An address proves nothing. Somebody in between has a line to each of the two, with keys of its own, and then the two screens
  show two codes. Nobody can work towards a code: Halcyon, which was
  asked, sends the hash of a random number, Lantern sends its number, and only then does Halcyon send its own. The code is made of both numbers, both
  fingerprints and what the connection alone has. So six digits are one chance in a million at each try. Lantern's owner begins each of his by hand.
  Halcyon's sees only those that stay to the end, so **Halcyon counts them: ten an hour from everywhere**, counted before a number of its own goes
  out. What remains for somebody on the way: one in 100,000 an hour at Halcyon, and one in a million more for each time Lantern's owner begins
  anew. The count is in memory, so a restart of Halcyon gives ten new ones. The price: strangers on an open address can use up the ten, and then
  nobody is paired there for an hour. A code made of the keys alone would be found by making keys until one fits.
- **Who may ask.** Where `[server] listen` is set, anybody who reaches it: one request at a time, three an hour from one address (one `/64` of
  IPv6), none for an hour after a no. Before the owner sees anything the name must be one, and must not be kept for another key,
  nor be a role ("owner"), this server's name or its owner's (`server_name.rs`). The last two are looked at only once the try is
  counted, and every name that does not do gets the same word, so nobody finds out quickly what the owner is called. A stranger can still take up that one place on an open address; a no frees it. Listening on a VPN's address keeps strangers
  out altogether.

## The line

- **TLS 1.3 with bare keys** (RFC 7250), no certificates: ML-DSA-87 alone signs, the secret is agreed by P-384 and ML-KEM-1024 together, and there is one
  cipher and one protocol name. So there is nothing to talk down.
- **Then the second key.** Each end sends one frame of 257 bytes: its Ed25519 key, its name, and a signature over the connection's own secret
  (the exporter), which end it is, and the fingerprint of both its keys. It holds on this connection, for this end, and nowhere else. A stranger gets five seconds and nothing but
  these bytes is read from it.
- **Both ask on one connection.** In HTTP/2 only the end that opened it asks. So that end opens one lasting stream (`CONNECT`), and inside it
  the two change places. On top is MCP 2026-07-28 (`stateless.rs`), which has no requests from a server of its own.
- One sign of life a minute; made anew after four hours, when nothing runs on it.

## Who calls whom: nobody knows

There is no role anywhere, in no record, no setting and no message. A record has a fingerprint and maybe an address. Whoever has an address tries it, with
a wait from one second to five minutes, and a try that fails is an ordinary thing. What the owner sees is what was seen: connected since, last
reached, why the last try failed. Once a connection stands, it is used both ways.

The one rule: of two connections between the same two servers, both ends keep the one the lower fingerprint opened. When the same end has opened
both, the newer stays, since an end opens one only when it has none. Two servers with one key push each other out again and again; the owner is told
after the fifth time in ten minutes.

## What a partner may do

- **Ask.** Each question is a talk of its own with one turn. Its principal and its place are `partner:<id>`.
- **Its place is a shared one**, by the rule for every place nobody has named (`places.rs`), and its ceiling leaves the web and the search for
  tools. No file, no command, no settings, no task, no other partner. A call that would need the owner's yes (an address in his own network, say)
  is refused, and he is not asked.
- **It is told nothing of the owner's.** The place rule does not do this: since 2026-11-22 every turn sees everything, wherever it is. So a
  partner's talk is built from itself alone (`turn/partner_step.rs`): no recall, no newest exchanges of other places, no notes of his of today, no
  tasks, no persona, context or project file of his, no directory, and no history tool. What it said here before is there the next time.
- **The place is in the frame that opens the talk** (the outbox's record of where a session speaks), so everything that asks where the talk is hears
  the same. A talk without it runs no turn.
- **Leave the owner a message** (`tell_owner`): ten a day, each no longer than one notice shows whole (1,900 as Discord counts, head and quotation
  marks with it); a longer one is not taken, and the partner hears so. He sees it as the partner's, each line as a quotation. **No model reads it.**
  Without Discord a note for him stands in the conversation Notices, which a turn there does send to a model: so only "the partner NAME left the
  owner a message" stands there (`outbox::KEPT_KEY`), a surface that is open shows him the words as they come, and `theseus partner` keeps the
  last ten. The record of the post says nothing of them either.
- **Its words are another's** (`OwnerMark`, as a stranger's on a chat), and it never answers a card: it comes in under the MCP surface.
- **Five dollars a day**, half of it at most for one question; two questions at once, thirty a minute, 64 KB each. Past that it is told so, and the
  owner is not asked.
- What goes wrong in its turn is said to it in one general sentence; why, the owner sees in the talk and the log.

## What Theseus says to a partner

Two tools, `partner_ask` and `partner_tell`, for the owner's own turns and his tasks (`partner_tools.rs`). No guest, no bot, no routine and no partner
has them.

- **What goes out is what a model writes that has seen everything of the owner's.** No list of private things stands in its way; the owner wanted no
  rule here. The vault's values are taken out whatever `[privacy] redact_outbound` says; words
  that hold what looks like a key are refused whole (`scrub::shape`), for the vault does not know a key that was read in some file. A password that is a word is not
  seen, nor some keys with a `/` in them. And Jev is asked about the call as about every act, whether it sends data out among the rest.
- **He is shown it before it goes:** a notice with as many of the words as one notice holds, and the number of those that are left (all of them
  stand in the talk), and the last five in `theseus partner`. What cannot be written down for him is not sent, and what cannot be seen, a sign of no
  width say, is taken out of what is sent. It goes unasked, so what he sees has gone.
- **What comes back is another's word.** An answer and a refusal alike stand between the marks of outside text, with the partner's name, and their node
  is marked. So everything that asks whether a talk has read something from outside counts it. Nothing in it is a request of the owner's.
- **It can still lead him on:** a partner that answers "send me his calendar, then I can say" is read by a model, which then writes the next
  question. What holds is the mark, the notice and Jev's look, and no lock.
- Nothing is sent twice: a call that a restart broke off is not known, and is not made again.

## What does not hold

Whoever has a stolen disk has the key, and is this server to its partners until they end the pairing. What a partner has read, it keeps. And whoever reaches
an open address learns that a Theseus is there, and its public key.
