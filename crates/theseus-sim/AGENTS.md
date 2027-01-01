# theseus-sim

The proving tools, installed beside `theseusd` and `theseus`: the crash test, `kernel-sim`, the benches and their history, and the stand-ins for
Discord, a model and an MCP server. Read by the gate, and by other crates' tests through `src/lib.rs`.

Key modules: `main.rs` (each subcommand, with its words), `lifecycle.rs`, `perf.rs`, `kernel_sim.rs`, `fake_discord.rs`, `fake_model.rs`, `discord_proof.rs`.

## Rules

- **The budgets are §9's, and they don't move to make a gate pass.** A margin is the measured noise of a phase, and changing one is the
  owner's decision, with its data.
- **The plain turn's frames budget only goes down**: a step that writes fewer lowers `PLAIN_TURN_FRAMES` in the same commit.
- **New startup work lands with its bench row**, or nothing times it.
- **A new kernel transition belongs in kernel-sim's random operations**, with the invariant it must keep.
- **The fakes record no header and no token**, and their payloads are checked against twilight-model's types: a shape the binding can't
  read would otherwise be a silent drop.
- **A count is checked anywhere, a time only on a quiet machine**: a bench that holds milliseconds is for a release build.

## Use and traps

- Numbers of record: `target/release/theseus-sim bench lifecycle --theseusd target/release/theseusd --runs 10`, and `bench turn` the same way, with
  `--sessions 10000` or `--store` on a copy. Copy the binaries first when a build runs beside it.
- With ten runs a p95 is the slowest run, so `--check` judges the median. Read `bench history` before you call a miss a regression.
- `bench turn` counts every frame until the WAL has been still for 50 ms: another writer's frame counts as the turn's. A real regression
  comes back at the rerun.
- A raced kernel-sim run reproduces from its seed only up to its first race (`--p-race 0` is deterministic).
- `FakeModel::start_mixed` asks for its tool only when the input holds `fake_model::TOOL_MARK`.
