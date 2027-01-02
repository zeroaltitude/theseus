# Back up and restore

With an AWS account of your own, Theseus keeps a copy of itself there, a few seconds behind. If the machine is lost, you
bring it back on another one. The copy goes to your account and nowhere else, and it is off until you turn it on.

## What is in the copy

- **Everything it remembers**: every conversation, task, project, person and ledger row, and the pictures and files in them.
  A new record is there within seconds.
- **Your settings**: the settings file (`theseus.toml`, wherever it is), the places it speaks in (`bindings.toml`), your
  instructions (`AGENTS.md`), your personas with their memory and their souls, and the pages that `[context] files` names,
  also where they lie outside Theseus's folder. They go once at the start and within a minute of a change. Every earlier
  version stays, so you can go back to yesterday's. A file that is gone keeps its last copy, and `theseus health` says so.

## What is not in it

- **Passwords and keys.** Your settings say where a key is (`op://…`, `env:…`, `file:…`), and only that is copied. A value
  that somebody wrote into the settings itself is left out, also in a server's command or address, and `theseus health` names
  the setting. A comment that seems to hold one goes without its words. Where it is unclear whether something is a key, it is
  left out. In a page in words, only the known kinds of key and what your vault holds are seen, and a short password in the
  middle of a comment's sentence can be missed. Keep your keys in 1Password or another safe place: without them the copy
  comes back, and cannot sign in anywhere.
- **The machine's own identity.** Its private key never leaves the machine it was made on. A restored Theseus gets a new one at
  its first start.
- **Sign-ins**: to an MCP server in a browser, the authenticator app for approvals, the keys of work hosts. You make them
  once more. What Theseus keeps of an answer of 1Password or of a provider is only a cache, and is not copied either.
- **Your projects' files.** They belong in git.
- **What Theseus can make again**: its search index, builds, the whole output of old jobs, loaded extensions.
- A file in a persona's folder that is not text, is longer than 4 MiB, or has a name like `token` or `password` in it.
  `theseus health` names each one.

If the settings file itself cannot go as it is now, for instance because it does not parse, the copy before it stays, health's
line begins with `WARNING`, and Theseus tells you once. If the whole copy stands still for an hour, because AWS refuses or
cannot be reached, it tells you once too, and once more when it runs again.

## Turn it on

1. `theseus aws bootstrap` makes the bucket, the table and a role in your account: it shows the plan first and asks. What it
   makes is in [infra/aws/bootstrap.md](../infra/aws/bootstrap.md).
2. In the settings, in your account's table:

   ```toml
   [aws.accounts.111122223333]
   owner_role = "theseus-owner"
   deployment = "my-theseus"   # a name for this Theseus: two machines never share one
   durability = true
   ```

3. Start Theseus again. `theseus health` then has a line such as `durability caught_up · shipped to position 1,234, now ·
   nothing unshipped · the settings are in: 12 files, as of 2h ago`. If something is wrong, it begins with `WARNING`.

What it costs is Amazon's price for storage and requests: for one person, usually cents a month.

## Bring it back on a new machine

1. Stop the old Theseus, if it still runs: two with the same settings would both answer you.
2. Install Theseus, the same version or a newer one ([setup.md](setup.md)), and the 1Password program if your keys are there.
3. Write a small settings file, for instance `~/restore.toml`, with what it needs to reach your account: `[secrets]` with your
   model key and the two AWS keys, and the `[aws.accounts.…]` table from above, with its `region`.
4. Bring back the copy. The address is in the health line; it is made of the account, the region and the deployment:

   ```bash
   theseusd --config ~/restore.toml restore --from s3://theseus-111122223333-us-west-2/durability/my-theseus/
   ```

5. Read what it prints. It says where the settings are, which values you have to fill in, and the command that starts Theseus
   on them. It never writes over a file that is there: the copy's then lies beside it, as `<name>.from-s3-<a number>`. A page
   that was outside Theseus's folder is under `elsewhere/`, for you to put back.

## Go back to earlier settings

```bash
theseusd restore --from s3://…/durability/my-theseus/ --settings-at "2026-12-31 19:00"
```

This brings back the settings alone, as they were then (`now` for the newest). Theseus may go on running: the files that are
there stay, and the earlier ones lie beside them, to compare or to put in their place. A file that is not there any more comes
back, and each one is named: a restored `AGENTS.md` is read from then on, and a `~/.theseus/theseus.toml` goes before the one in
`/etc/theseus` at the next start. Move away what you do not want.
