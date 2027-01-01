# theseusd

The daemon binary: the kernel behind the protocol, on a Unix socket or `--stdio`, and its subcommands and roles: `job-wrapper`, `job-sandbox`,
`mcp-sandbox`, `hand`, `check`, `config`, `init`, `restore`, `install`.

Key modules: `main.rs` (the start, in order), `web.rs` (the cockpit), `install/` (the systemd service), `systemd.rs`, `logq.rs`, `stdio.rs`.

## Start and stop

- **Serve first.** Before the socket answers: the token, the config, the store, the kernel's startup. The network, a secret and every
  fsync but one go in `after_serving`. New start work needs its bench row.
- **`job-sandbox` and `mcp-sandbox` are dispatched first in `main`**, before the umask, clap and tracing: they need one thread.
- **Every clean stop is one path** and checkpoints, so the next start replays nothing. A new way out that skips it costs the next
  start a repair.
- **A value the core keeps must not hold the core**: a closure that reaches an `Arc<Core>` is a cycle, redb never closes, and the next
  start repairs the whole index. Hold `Weak`.
- **A daemon reads a pipe by threads over a socket pair, never by tokio's stdin**: that read blocks the runtime's end.
- **The log never blocks the daemon** (`logq.rs`): never write to stderr directly while it serves.
- **A config in the vault starts from its copy**, used at once only when its digest is the one the daemon recorded.
- **An unreadable pending-settings marker refuses the start**: it never means nothing is pending.
- **One index tender per state dir**, the `theseus-index` beside this binary, never one on PATH, and none outlives its daemon.

## Files and root

- **Files are the operator's alone**: umask 077 before anything is made; a job's command gets his own umask back.
- **Code that runs as root** (`install --separate`): every deletion is one planned file, an empty directory or a socket, never
  recursive; ownership by `lchown`; account tools by absolute path; `userdel` never takes the state dir.
- **`install` prints a plan and changes nothing without `--apply`**, and never opens the token file.

## Tests

- `tests/*.rs` run the real binary. Use `tests/common/mod.rs`'s `Daemon` for every spawn: it kills and reaps when dropped.
- A test config is `common::safe_note`: it turns `[index]`, the judge and other things off that would read the operator's files or spend.
- Rigs use a fake `op`, never a real secret, and stand-ins for `systemctl` and its kin.
- L1 tests run unprivileged (uid 65534 under `setpriv` on a root-only machine); as root only the refusal is tested.
- A CLI with no terminal is an agent's, and refused money: a test that answers as the owner gives it a pty.

## Traps

- A start right after a stop waits up to 3 s for the store's lock. Wait for the old process to exit before you read its files.
- A test that checks what the next start replays holds the stop until the daemon has `settled`.
- A test job's SIGTERM trap must not fork: the wrapper stops the fork too. Use bash's `$EPOCHREALTIME`, not `date`.
- A test script's wait loop ends when its temp dir is gone, or a failed test leaves it looping.
