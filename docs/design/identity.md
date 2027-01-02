# Who a Theseus is to another one

Step one of two Theseus servers that trust each other over the internet: every daemon has an identity of its own. It makes a
pair of keys at its first start, by itself, keeps the private half, and gives the public half to whoever asks. Pairing, step two,
is not built: nothing listens, nothing knows a peer. Code: `crates/theseus-core/src/identity.rs`.

## The key

**Two keys, one identity:** Ed25519 and ML-DSA-87 (FIPS 204), made together. What is signed is signed by both over the same
bytes, and counts only when **both** hold. So it is never weaker than Ed25519 alone, and it stands when a quantum computer breaks
elliptic curves. Both are in from the start because pairing pins these keys: a second one later would mean pairing every two
servers again. Both come from AWS-LC (`aws-lc-rs`, pinned): `ring`, which the rest of the program has, knows no ML-DSA.

**The file** (`key.json`) holds each key's 32-byte seed, which the library makes the key from again, with its algorithm's name; a
version; when it was made; a hash of the machine's id; and the identity's id, so that a seed that changed on the disk is noticed.
A third algorithm is a third entry and a new version: old pairs go on.

**The fingerprint** is SHA-256 over a fixed word, then each algorithm's name and public key in order, each with its length before it.
Programs compare all 256 bits (`sha256`). People compare the first 128, in eight groups of four (`3f2a 11bb …`): enough that nobody
makes a second key with the same one, and short enough to read out on the phone.

## What it is called

The product is Theseus, and every server is one. `[server] name` is what *this* one is called among others (375): asked for last in
`theseus init`, shown beside the fingerprint (health, `theseus identity`, *Systems*, `identity.get`), and told to the servers it is
paired with. Without one, health says so, and the server cannot be paired; nothing else changes. Every rule about it is in
`crates/theseus-core/src/server_name.rs`.

- **What a name may be:** 2 to 32 characters: letters of one alphabet, digits, and a space, a hyphen or an apostrophe alone between two others.
- **Two names are the same** when a reader takes them for one: no case, no accents, no separators, and one letter for all that look
  alike (`Th3seus`, `THE-SEUS`, and the same shape in Greek or Cyrillic letters). `Theseus 2` is another name.
- **A name is never what a server is known by.** That is its key. Two partners may have the same name; their owner then calls one
  of them something else, for himself.
- **The model** reads its name only in the built-in persona, and only where the name is not Theseus: then "You are Halcyon, a durable agent
  of the kind called Theseus" stands where "You are Theseus, a durable agent" does. That is about seven tokens more, and the cached start of every
  conversation is written once again when the name changes. A persona file of the owner's own says its own name.

**One name is kept in the program.** `RESERVED` lists names with the whole fingerprint of the one key that may have each. `Theseus`
is the only one. Whoever else takes it keeps it at home, is told why in health, and is neither paired under it nor are partners told it; and a
partner that calls itself so with another key is refused. An entry that says "nobody yet" lets no one have the name.

**After a restore the list is out of date.** The restored server has a new key, so to others it may not be called Theseus until the
new fingerprint (`sha256` in `theseus --json identity`) is in the list, in a new build, here **and at its partners**, who
judge by their own copy of it. At home it keeps its name all the while, with the line that says so.

## Where it is, and what does not copy it

Beside the state folder and outside it: `~/.theseus-identity` for `~/.theseus`, or what `[server] identity_dir` names; a folder
inside the state folder is refused. Folder 0700, file 0600, both the daemon's own user's, looked at on every start. What others
could read, what is a link, and what does not read is said in health and in the log and is **not used and not replaced**: a new key
in silence would be a new identity in silence.

- **No copy Theseus makes has it:** not the continuous copy to S3, not an export, not the ledger or the store (they know the public
  half), not the log. The record keeps what a command prints as it was, and his own shell can print this file. So the seeds, and
  nothing else, are taken out of every frame where the store writes it, whoever wrote it, and out of a long output that is kept as
  a file (`identity/unkept.rs`); and the owner is told, once. They are found as they stand in the file, as plain hex
  digits, and in base64, percent- or JSON-encoded. **Not found** are a hex dump with offsets, a hex dump of the file itself,
  url-safe base64, and a part of a key: what is printed so is in the record and in every copy, and nobody is told. And while a
  job runs, its raw output lies in the spool, a file on the state's disk that only its user can read, until the job has ended and
  its result is written.
- **A snapshot of the whole disk does have it.** So does `cp -a ~`. If such copies are made of the disk your home is on, name a
  folder on a disk that is not copied (`identity_dir`), owned by the user Theseus runs as, mode 0700.

**A restored Theseus is somebody new.** A restore brings no key; the next start makes one, and tells the owner once. A new key can't
be signed by a lost one, so **to a peer that knew the old one it is simply a stranger**, like anybody else who says "I am that
server, I only lost my key". A peer must not take that word. The owner pairs it again, comparing fingerprints, and that is the
only way back. `origin: restored` and `before` in its answer are its own claim, good for finding out what happened, never a proof.

**A copied disk is no second Theseus.** The file knows a hash of its machine's id, and beside it one of the EC2 instance's, since a
clone carries `/etc/machine-id` along. Where one of them was read and **differs**, this is another machine: the key is set aside
unused, a new one is made, and the owner is told. An id that can't be read at one start says nothing: the key goes on, and health
says that it is not sure of the machine. A key set aside by mistake is put back by hand as `key.json`, on its own machine. Elsewhere
than on EC2 a clone that keeps its `/etc/machine-id` is **not** noticed: give a clone a new one (`systemd-machine-id-setup`).

## Who can read the private half

Nobody through Theseus: no answer of the protocol, no tool (a file tool is refused outright, not asked about: a yes would put the key in a
conversation), no command under the mask, no L1 job. The seeds of every key in the folder, one set aside or refused too, are held as
every secret is, so an output or a search that shows one is masked before it reaches a model or a channel.

**What can:** a program that runs as the same user without the mask. That is the owner's own shell, and the shell commands of work he asked
for (build 325). It can read the file, as it can read `~/.ssh`. Hiding only this folder from such a command would take a namespace
of its own around it, which breaks what it has the freedom for (`sudo`, his agents). Root can, and so can whoever holds the disk.
The remedy would be another user or a chip (TPM) that holds the key; neither is here.

## What it signs

`sign(purpose, bytes)`, inside the one module. What is signed is ssh's form for the signature of a file (`PROTOCOL.sshsig`): the word
`SSHSIG`, the purpose's name as its namespace, and a SHA-512 of the bytes. So a signature for one purpose never passes for another, for a
login of ssh's (a session's id comes first there) or for a TLS handshake (64 spaces come first there). Each new use gets a new name.

There is one use: `identity.prove`, on the caller's nonce, 16 to 128 random characters no sentence can be written in
(`identity-prove@theseus`). Ssh's own program checks the Ed25519 half:

```
theseus --json identity | jq -r '"theseus " + .keys[0].ssh' > signers
N=$(openssl rand -hex 16); theseus --json identity --prove $N | jq -r '.signatures[0].ssh' > sig
printf %s $N | ssh-keygen -Y verify -f signers -I theseus -n identity-prove@theseus -s sig
```

The ML-DSA half signs the very same bytes; ssh knows no such key yet, so a program has to check it.

**What a proof is not:** it says that somebody who holds the key answered *this nonce*, not that he is the one at the other end of the
line. A man in the middle can pass the question on. Pairing has to sign what both ends of one connection share, or be that
connection's own certificate.

## Who sees the public half

`identity.get` and `identity.prove` on the socket, in the web UI, and as `identity_get` and `identity_prove` on Theseus's own MCP server, for
other agents; `theseus identity`; a line in health; *Systems* in the web UI, with a button that copies both keys. Theseus himself has
it in `look_theseus` (part `build`). The ledger has a row when a state gets an identity (`identity.set`): its id, why, and the one before.
