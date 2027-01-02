# Theseus documentation

## Where to start

1. **[The README](../README.md)**: what Theseus is, why it exists, and how to set it up. Each of its features has
   a page of its own under **[features/](features/README.md)**: how it is built, what is measured, what is still
   rough, and what is coming. The measurements behind the README, with their dates and where Theseus loses, are
   on **[Proof points](proof.md)**.
2. **[Status and roadmap](status.md)**: what works today, what is rough, what comes next, and the releases so far.
   What it said of the builds before 2.0.0 is in [status-history.md](status-history.md), a record.
3. **[Technical overview](technical-overview.md)**: the core in depth. It covers the protocol, the store (a
   write-ahead log with a rebuildable index), the kernel (executions, actions, budgets, cancellation), and the tool
   loop, with the commands to see each one work.
4. **[The Ship of Theseus](spec/README.md)**: the design document, and the source of truth. Since v0.80 it is in
   chapters under [spec/](spec/), each under about 150 KB, and its [index](spec/README.md) says what each holds
   ([the-ship-of-theseus.md](the-ship-of-theseus.md), the one file until v0.79, points there). It is both the
   specification and the record:
   - Part I, the specification: what Theseus is meant to be, and why;
   - Part II, the build plan: the order of the steps, and the test that gates each one;
   - Part III, as built: what each step actually built, how it was proven, where it diverged from the plan, and
     what it left open.

   When the code and Part I disagree, Part III says so, and one of them gets fixed. The PDF is a rendering of the
   whole document, the chapters concatenated in the index's order, sent to the operator with each version and not
   committed.

## The rest

- **[design/](design/)**: the designs, as written before they were built. Its [README](design/README.md)
  indexes them:
  - the v1 roadmap, re-cut into one spine of steps on `main` and parallel lanes;
  - the phase designs: Stage 2 (the operator's surfaces), the AWS toolset, M4 boundaries, M5 judgment, M6 memory,
    and M7 surface;
  - Review 2, a read-only review of complexity, speed, and hardening, whose findings became fix batches.
- **[cli.md](cli.md)**, **[discord.md](discord.md)** and **[glossary.md](glossary.md)**: every `theseus` command by
  the job it does, every Discord slash command by the same measure, and the words
  Theseus uses (thread, mode, place, surface and the rest) as the code uses them.
- **[defcon.md](defcon.md)**: DEFCON, the Theseus-wide alert that notifies only: its four levels, the signals that
  move it, its judge and floor, decay, the owner's acknowledgement and Lock, and where it is shown.
- **[design/landing.md](design/landing.md)**: how finished work on Theseus goes from a commit to the running program: the steps,
  what stops it, how to call it off, and the settings.
- **[back-up-and-restore.md](back-up-and-restore.md)**: the copy Theseus keeps in your own AWS account: what is in it, what
  is not, how to turn it on, and how to bring Theseus back on a new machine.
- **[root-install.md](root-install.md)**: the administrator's one-time step that lets Theseus install into a directory of root's, and what
  it gives up.
- **[agent-setup.md](agent-setup.md)**: for the agent a person already has, asked to set Theseus up for them: two commands, what is
  the person's own, and how to tell that it works.
- **[setup.md](setup.md)**: from a checkout to a running daemon (`scripts/setup.sh`, then `theseus init`): what it needs,
  what each step does, keys in a file or in 1Password, where the config lives and the order theseusd looks for it, a second
  daemon beside yours, and the same steps by hand.
- **[settings.md](settings.md)**: asking Theseus to change its own settings, for the person who owns the machine: pairing the
  authenticator app, the card, which settings need the code, the 24-hour window, history and undo, attaching an MCP
  server, the restart and its way back, the install setting, and what none of this protects against.
- **[user-service.md](user-service.md)**: running the daemon as a systemd user service. It covers why, the one
  command (`scripts/user-service.sh install`), what each step does, daily use, undoing it, and the WSL notes.
- **[program-status.md](program-status.md)**: Theseus in a terminal that reads the Program Status Protocol (OSC 7501):
  each state it reports and when, the record for each running task and job, where it is not sent, and the
  protocol's rules as Theseus keeps them.
- **[working-agreement.md](working-agreement.md)**: the rules the agents who build Theseus work by, for a fresh
  Claude Code or Codex session: GitHub issues as the sole record, releases, lanes, the two machines, review under
  the impact rule, the owner's keel acknowledgement, land trains, installs on the owner's go, budgets, packs and
  benchmarks, signing, and the public-repository rules.
- **[development.md](development.md)**: how Theseus is developed, by agents and by itself: tracking, the gate, the
  keel, review, joins, installs, version cuts and releases.
- **[privacy.md](privacy.md)**: what Theseus does with data, Google's included, and how to revoke access.
- **[benchmarks/](benchmarks/README.md)**: every benchmark run's report, newest first, with its numbers and their
  intervals, plots, analysis, cost and reproduction, and how a report is written. How to run them:
  [`bench/README.md`](../bench/README.md).
- **[research/](research/)**: what Theseus was measured against. Its [README](research/README.md) indexes it:
  - "Theseus among the harnesses": how Theseus compares with the provider-made and independent agent harnesses,
    as of October 2026;
  - the two research reports behind it, with every source.
- **[notes/](notes/)**: research and design notes the spec drew on: the hooks investigation and comparison, the
  hooks design, the event-driven execution review, and the tool surface review.

The markdown is the source of truth. After editing the spec, regenerate its PDF from the chapters' concatenation
(marked, then headless Chrome; the index gives the one-line concatenation) and send it. Git ignores it
(`docs/*.pdf`), so a new version no longer adds megabytes to every clone.
