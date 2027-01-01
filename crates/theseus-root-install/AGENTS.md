# theseus-root-install

The helper that does one thing (`docs/root-install.md`): `theseus-root-install <commit>` copies the four programs of a commit from the fixed staging directory into
`/usr/local/lib/theseus/<commit8>/`, root-owned, and changes nothing else. Standard library and `libc` only. Run by the daemon through `sudo -n`.

Key modules: `lib.rs`, `install.rs`, `prune.rs`, `stage.rs`, `stamp.rs`, `sys.rs`. Read by: the core's `landing/install` (it calls the program, no crate).

- **Never run what is copied.** Running `--version` of an owner-written program as root hands the owner root: the commit is read out of the copy's bytes.
- **The real paths are compiled in** (`Config::real`), and it reads nothing of its environment. Any new input is a new way for the owner's program to
  steer a root program: do not add one.
- **Every name after the first open is resolved by descriptor with `O_NOFOLLOW`**, and every check reads the open descriptor or the copy, never a name twice.
- **`prune.rs` removes only its own oldest builds**, never the running one, its rollback or the new one.
- Tests run as the user. What none can show without root: the ownership of results, and refusing a file someone else owns.
