# Work hosts: the design note for issue 87

_The design the owner signed on 2026-12-08, checked in with slice 2. It applies the owner's nine decisions of
that day (D-A to D-I, §8), made as he went through an earlier version of this note. The code claims were checked
in the tree before any code was written; three of those checks changed the design and are flagged where they
apply: the per-job cgroups on the workstation, the cpu controller there, and what a host job runs as before the
host runner exists. Hosts are named only as "the M1 Max build box" and "the workstation" (the machine Theseus
serves from today)._

_Slice 2 is built (§10.1): the config block, the reach probe, the health line, `theseus hosts install` and the
button rule. The choices it made are recorded at the end, under "As built in slice 2"._

---

## 0. The answer on one screen

**A general runner comes first (D-B).** Any job of a typed kind (`build`, `test`, `clippy`, `gate`, `run`), from any
turn, task or routine, or from the self-improvement loop, goes through one runner. The runner has one set of rules
for where a job runs and how the placement is recorded. Self-improvement is one client of it (§6). Nothing in the
runner is specific to that loop.

**Hosts.** A `[work_hosts.<name>]` table lists each machine the owner owns: how it is reached, what kinds of job it
takes, what it holds besides work, and its **resource note** (CPUs, RAM, disk). The resource note is the host's
declaration of its capacity. Two hosts to start: the M1 Max build box (reached over SSH) and the workstation (`local`).

**At cost 0, capacity is the budget (D-C).** The AWS money lines are kept on each host, with the same names and
values, but they are inert at cost 0, and health says so. **The agent declares each job's size** (CPUs, RAM, disk,
hours). If it does not, the default is learned from the ledger's past runs of the same kind on the same tree. The
runner **admits the job against the host's measured headroom**: free memory, memory pressure, load and free disk,
minus its own reservations. If the job does not fit, it queues and the reason is stated. Each job runs in a unit
capped at its request plus a margin (a memory cap, a CPU cap and a time limit), so a bad estimate throttles or kills
that one job, the runner learns from it, and the box does not swap. The owner keeps a ceiling per host: how much of
its RAM and CPU may ever be planned, a disk floor, the longest job, and a start brake. Fixed slots remain only as a
fallback for a host that cannot report its load.

**Reach (D-D, v1 §2 approved as written).** The daemon, never the job, connects: a typed call it runs outside the
mask, a key held only in its memory, a forced command on the host, and OpenSSH. The tree is sent as a commit pushed to
a hub (a dirty tree as a snapshot commit). The output comes back through the same spool a local job uses. The M1 Max
is reached as the login the lane helper already uses. No secrets go to a host. A down host falls to the next host,
then to this machine under issue 84's memory wait, and the result always says so. A changed host key quarantines that
host.

**DEFCON (D-E) is an alert, not a lock.** There are four levels: **4 normal, 3 Watch, 2 Guarded, 1 Locked**. As with
real DEFCON, lower is worse. The level is Theseus-wide. Every reply's footer shows `DEFCON n`, 4 included, and a short
block after the prompt's cached prefix tells Jev the level and its risks. A new judge pack, `defcon.v1`, which needs a
benchmark before it ships, reads deterministic signal rows and writes the level. **Hard signals set a floor** that a
confused judgment cannot get past, but **nothing is closed at any level**. Soft signals decay by themselves. A hard
signal holds until the owner acknowledges it with a press, and that press only clears the display. The agent has no
path that lowers the display.

**Who approves what.**
- **Sandbox exceptions (D-F):** granted by Theseus itself, recorded, typed, scoped and expiring. That includes **bare
  execution on a dedicated host, with no button**. Never bare on a `personal` host. More than 10 in a day is a DEFCON
  signal. A fixed list never moves (§5.4).
- **The host list, the AWS policy and any budget (D-A):** a change Theseus authors raises the owner's **approve
  button**, as `proc.sudo` does. No authenticator code.

**Posture (D-H).** Build, test, clippy and gate on a host run with no notice. Any other host command gives a notice.

**How it lands (D-I).**
1. This note, signed.
2. The config block, the reach probe, the health line, `theseus hosts install` and the button rule.
3. The general runner.
4. DEFCON.
5. Sandbox exceptions.
6. Self-improvement as a client.

Slices 2 and 4 are independent and go in **v2.0.1**. Slices 3, 5 and 6 go in **3.0.0**, beside issue 1. Slice 3
supersedes issue 84's remote half.

---

## 1. The config block

### 1.1 What today looks like

The AWS account has two kinds of limit. Read them before mapping them, because "the same values" means different
things for money and for a machine. (This table is unchanged from version 1.)

| AWS line (`[aws.accounts.<id>]`) | Today's value on the first account | How it is enforced |
|---|---|---|
| `monthly_budget_usd` | 100 | **AWS-side:** at 100% of actual spend, a Budgets action attaches a deny-spend policy to the owner, deployer and hand roles (it lags spend by hours). **Theseus-side:** at 100%, cost-bearing calls wait for approval |
| `monthly_warn_usd` | 50 | One notice a month when actual spend passes it; it changes nothing else |
| `daily_budget_usd` | unset (the template shows 10) | An AWS daily budget with alerts at 80% and 100%; alert only |
| `hourly_alert_usd` | 1.0 (the default) | One alert an hour when what AWS actions reserved and spent passes it |
| `runaway_factor` | 10 (the default) | When observed spend reaches 10× the hour's or the day's line, every new reserving action is refused until the hour or day turns; cancels, reads, the reaper and settling still run |
| per-hand reservation | count × TTL × the backend's rate | Reserved against the session's dollar budget at launch, settled from real durations; `max_usd` caps a group |
| quotas | read hourly | A group bigger than the quota runs in waves or queues; **it never fails for a quota** |
| TTL | the job's | Three layers: the wrapper's deadline, the backend's own limit, an AWS-side reaper every 15 minutes |

(Side note, unchanged: the second AWS account's table reads `monthly_budget_usd = 1000` with a warning at 250, while
its own comment says it went back to 250/125 on 2026-12-01. One of the two is stale. It is not part of this design,
only seen while reading.)

### 1.2 At cost 0, capacity is the budget

Every money line multiplies a rate by a time. At a rate of 0 the product is 0, so **the money lines cannot trip on an
owned host.**

- **They are kept, with the same names and the same values** (on the first account: `monthly_budget_usd = 100`,
  `monthly_warn_usd = 50`, `hourly_alert_usd = 1.0`, `runaway_factor = 10`). The same machinery then covers a host
  with a real cost later: a rented box, or an EC2 instance kept as a dev box (issue 12's backend A4). That host's
  reservation is `cost_usd_per_hour × the job's hours`, made and settled as a hand's is.
- **At cost 0 health says so:** `money lines inert at cost 0`. No shadow price; no shared pool with an AWS month.

**What limits an owned host is its capacity**, and the mechanism is **declared size, measured headroom, enforced
caps**. It is not a fixed count of slots.

1. **The agent declares the job's size.** A typed field on the call, `size: { cpus, ram_gb, disk_gb, hours }`. Any
   part left out takes its **learned default**:
   - **From the ledger:** the peaks of the last runs of the same kind on the same tree (§3.3). "The same tree" means
     the same repository, by its root commit, and the same working directory within it.
   - **With no history:** a starter size for the kind (question 5).

   The request is a reservation, not a guess the runner trusts blindly. §3.4 checks it against what the host can
   give, and §3.5 holds the job to it.
2. **The runner admits the job against the host's measured headroom** (§3.4), read fresh at admission:
   - free memory (`MemAvailable`) and memory pressure (`some avg10`);
   - the five-minute load a core;
   - free disk on the lanes' filesystem;
   - minus what the runner has itself reserved for jobs it admitted that have not yet grown into their reservation.

   **The lane helper's units are not the runner's to reserve.** They show as load: in the free memory, the pressure
   and the load average. A job that does not fit **queues, and its reason is stated** in numbers, in the result and
   in a `runner.queued` row. It does not fail.
3. **Each job runs in a unit with caps from its request plus a margin**:
   - `MemoryHigh` (throttling) a little over the request, `MemoryMax` (killing) a margin over it, and
     `MemorySwapMax=0`;
   - `CPUQuota` at the requested CPUs;
   - `RuntimeMaxSec` at the requested hours plus a margin, never past the host's longest job.

   A bad estimate throttles or kills **that one job**. It is recorded (`runner.capped`), and the next default for
   that kind and tree learns from it. It cannot swap the box.
4. **The owner keeps a ceiling per host**, which nothing in the runner widens:
   - `plan_share`: the share of RAM and CPU that may ever be planned (0.85 on the M1 Max);
   - `disk_floor_gb`;
   - `max_job_hours`;
   - **the start brake.** `starts_per_hour` gives a notice past it, and `runaway_factor` (the AWS name, kept) refuses
     new starts on that host past `factor × starts_per_hour` until the hour turns. It counts starts, whatever their
     size, so a looping caller is braked even if each of its jobs is small.
5. **Fixed `slots` remain only as a fallback**, for a host whose probe cannot report its load (no `/proc/pressure`,
   no load average) or cannot cap a job (no delegated memory controller for the runner's user). Such a host runs at
   most `slots` jobs, and health names it `slots (cannot measure)` or `slots (cannot cap)`.

**The AWS concepts, mapped (rewritten from version 1):**

| AWS concept | Its work-host counterpart |
|---|---|
| a hand's reservation at launch, settled from real use | the job's declared size, reserved at admission and released at settle; the settle row carries the real peaks |
| quotas, read hourly: waves, never fail | headroom, read at every admission (a probe at most 15 s old): a job that does not fit queues with its reason; it is refused at once only if its size exceeds the host's plannable whole, and then the next host is tried |
| the Batch queue | the runner's queue, with no count cap: a job waits no longer than its own time limit, and goes to a host where it fits if `fallback = "next"` |
| a hand's TTL, three layers | (1) the local helper's deadline, (2) the unit's `RuntimeMaxSec`, (3) the runner's tender, which stops a unit past its time |
| `hourly_alert_usd` | a notice when a job has queued for longer than an hour |
| `runaway_factor` on spend | the same factor on starts: a notice past `starts_per_hour`, a brake past `runaway_factor × starts_per_hour` |
| `monthly_budget_usd`, `monthly_warn_usd` | kept, inert at cost 0, binding through `cost_usd_per_hour` for a costed host |

**What the M1 Max teaches.** The box is shared with the lane helper, which runs up to three units and one gate at a
time, guarded by lock files on the host. Under version 1, Theseus took the same slot locks, so "3 slots" meant 3 for
everyone. Under D-C, the helper's units are simply **load the runner measures**. Two things are kept from the helper:
- **its gate lock.** A `gate` job waits for it, because a full gate is the heaviest job either side runs;
- **its disk discipline:** the run floor of 120 GB as `disk_floor_gb`, and pruning idle lanes first.

One gap follows from measuring rather than counting. A helper unit that has just started has not yet grown into its
memory, so the headroom reads high for a few minutes. Question 1 proposes a provisional reservation for a young
foreign unit.

### 1.3 The block

```toml
[work_hosts]
order = ["m1max", "workstation"]   # where a typed job goes when the call names no host

[work_hosts.m1max]
label = "the M1 Max build box"
reach = "ssh"                       # "ssh" or "local" (this machine)
address = "<name or address>"
user = "<login on the host>"        # the lane helper's login, for the first slices (D-D)
host_key = "SHA256:<fingerprint>"   # pinned; any other key refuses the connection and quarantines the host
credential = "work_host_m1max"      # a [secrets] name holding a vault reference to a private key; the daemon alone reads it
arch = "aarch64"
holds = "dedicated"                 # builds only, nothing else of the owner's: Theseus may run a job bare here (§5)
kinds = ["build", "test", "clippy", "gate", "run"]
fallback = "next"                   # "next" (the next in order, then this machine), "wait", or "refuse"

# The resource note: the host's declaration of its capacity.
cpus = 10
ram_gb = 30
disk_gb = 1000                      # illustrative: the owner writes the box's real size; the probe reads what is free

# The owner's ceilings. The runner admits each job against measured headroom inside them.
plan_share = 0.85                   # the most of RAM and of CPU that may ever be planned
disk_floor_gb = 120                 # under it no job starts there (the lane helper's run floor)
max_job_hours = 3                   # the longest any job's time limit may be
starts_per_hour = 12                # a notice past it
slots = 3                           # used ONLY if this host cannot report its load or cap a job

cost_usd_per_hour = 0.0
# The AWS lines, with the same names and the first account's values. They bind through cost_usd_per_hour,
# so at cost 0 they are inert, and health says so. runaway_factor also brakes starts: past factor x starts_per_hour.
monthly_budget_usd = 100
monthly_warn_usd = 50
hourly_alert_usd = 1.0
runaway_factor = 10.0

[work_hosts.workstation]
label = "the workstation"
reach = "local"                     # this machine, which serves Theseus
arch = "x86_64"
holds = "personal"                  # it serves Theseus: the light mask always stands; nothing runs bare here
kinds = ["build", "test", "clippy", "run"]   # no full gate here
cpus = 16
ram_gb = 23
disk_gb = 1000                      # illustrative, as above
plan_share = 0.6                    # lower than a dedicated box: the daemon, the index and the owner's own work live here
disk_floor_gb = 50
max_job_hours = 3
starts_per_hour = 12
slots = 2                           # fallback only
cost_usd_per_hour = 0.0

[policy.hosts]                      # beside [policy.aws]: the posture of a host job by its kind (D-H)
build = "open"                      # build, test, clippy and gate of a tree: no notice
test = "open"
clippy = "open"
gate = "open"
run = "notify"                      # any other command: a notice
# "m1max:run" = "approve"           # per host and kind, most specific first, as "service:Operation" is
```

**Field notes.**

- `reach = "local"` lists the workstation as a host like any other. "Keep builds off the machine that serves Theseus"
  (issue 84) then becomes an order rather than a special case. A later daemon that serves from somewhere else (issue
  1's cloud rung) lists the workstation as `ssh` without any new idea.
- `holds` says what is on the machine besides work, and decides what an exception may relax there (§5).
  - `dedicated` means a machine kept for builds, whose loss costs a reinstall.
  - `personal` means anything else, and always includes the machine that serves Theseus.
- `kinds` is typed on the call, never read from a command line. Since 2026-12-05 no security decision reads one, and
  this keeps it so. Issue 84's cargo detector may still **suggest** a kind or host in a result. It never decides.
- `cpus`, `ram_gb` and `disk_gb` are the resource note. The probe reads what is actually there, and health warns when
  the two disagree by more than a tenth (a declaration gone stale after a hardware change).
- `credential` follows the signing door's rule: `[signing] passphrase` names a `[secrets]` entry, never a value. The
  same validation applies: no `[broker]` grant may name it.

### 1.4 How it sits beside `[policy.aws]`, and who changes it (D-A)

- **The same place in the gate's order.** `[policy.hosts]` is read in the posture layer after `[policy.tools]`: by
  `"host:kind"`, then by `kind`, then by `[policy] enforcement`. That mirrors `[policy.aws]`'s `"service:Operation"`,
  then `"service"`, then the class. Version 1's "level overlay" after it is gone: DEFCON closes nothing (§4).
- **A change Theseus authors raises the owner's approve button (D-A).** The rule covers:
  - any change, proposed by Theseus, to `[work_hosts]` (adding or removing a host, or any field of one);
  - any change to `[policy.hosts]`, to `[aws]` (including `[policy.aws]` and the guardrails), or to **any budget
    line**.

  The button works as `proc.sudo`'s card does (`sudo.rs`, `rpc/sudo_card.rs`), and replaces version 1's authenticator
  code here:
  - only the owner answers it, in person, in a private place (`places::owner_in_person_of`);
  - it is answered by press, never by a typed or spoken yes;
  - it is refused from any agent's or job's process (`peer_proc`), a self session and a shared channel;
  - one press binds one change, by the digest of the exact diff the card shows.

  "Any budget line" is a new named class in `config/sensitivity.rs` (§8, D-A). It covers every `*_usd` line, every
  `runaway_factor`, every `[work_hosts.*]` ceiling (`plan_share`, `disk_floor_gb`, `max_job_hours`,
  `starts_per_hour`, `slots`), and `[self.budget]`. **The owner editing his own file is untouched by this:** the
  button covers only what Theseus authors.
- **What this changes from today, said plainly.** Today a Theseus-proposed `[aws]` change asks for a code (except
  `aws.accounts.*.regions`, which the owner already dropped to the card alone; `config_change/proof_seam.rs`). Under
  D-A it asks for the press instead. For these settings the proof moves from "something only he knows" to "a press
  only he can make in person". That is the owner's decision, recorded in §8.
- **Three locks on adding a host,** each enough by itself:
  1. the setting raises the owner's button (D-A);
  2. the code that reads the table is on the keel list (§6.3);
  3. the physical step is the owner's: `theseus hosts install`, run with **his** access, places Theseus's public key
     with the forced command. Theseus's key cannot put itself anywhere.
- **Re-pinning a quarantined host's key** (§2.4) is a host-list change, so it takes the same button.

---

## 2. Reaching a host

The owner approved this section as written in version 1 (D-D). It is reproduced with three kinds of edit:
- the risk-level references become DEFCON signals;
- the row names follow the general runner (§3);
- the sandbox a host job runs under, before the host runner exists, is stated (§2.3, "What a host job runs as").

### 2.1 The constraint, stated exactly

The issue says jobs have no network. That is exactly true at **L1**: a new network namespace, and only a CONNECT proxy
to the `[sandbox] egress` list. The owner's daemon runs ordinary jobs at **L0 under the light mask**, where the
network is as the owner's. What keeps an L0 job off the M1 Max today is that the mask covers the owner's ssh agents
(`ssh-*` and the socket `SSH_AUTH_SOCK` names), not that the job has no network. The design must not rest on either
fact. **No job process reaches a host. The daemon does.**

### 2.2 Three ways, compared

| | (a) A typed call the daemon runs, outside the mask | (b) A door, like the signing one | (c) The lane helper |
|---|---|---|---|
| What the job gets | Nothing: the daemon runs it | A socket to a daemon-held agent, bound into its view | The owner's own ssh agent and the network |
| Works at L1 (no network)? | Yes: the job never connects | No: ssh needs the network | No |
| What runs on the host is known to Theseus | Yes, typed: kind, size, argv, commit, directive | No: a door signs, it cannot see the command (an ssh agent signs a session, not a command) | No: it is a shell line |
| Record and line of reasoning | One row per placement, with commit and directive | Only "a signature was made" | None in Theseus |
| `job.wait`, `job.stop`, the notice, the cap | Through the existing spool | No: the job owns the remote side | No |
| Credential exposure | Vault and daemon memory only | The job can use the key for anything the host allows | The owner's own key, reachable by anything that reaches his agent |
| Cost to build | A helper role, a host runner, a tender | Small, but it opens what the mask closes | None, but it is a workspace script, not product |

**Chosen: (a)** (D-D). It is the `proc.sudo` pattern (a typed road the daemon owns, where the gate decides on the
type, not on a command line) combined with the AWS hands contract (a job elsewhere that keeps the job wrapper's
contract).

- **From (b)** it keeps the **shape of the signing door** for holding the credential. The daemon alone holds it, in
  zeroizing memory. Nothing reaches an argv, an environment, a file, a row or a log, and every use writes a row. It
  does not give a job the door.
- **From (c)** it keeps **everything the lane helper learned on the host side**:
  - a commit pushed to a hub, worked in a per-lane worktree with its own `target/`;
  - systemd user units, where the unit is the lock;
  - the gate lock;
  - the disk floor and pruning;
  - `BatchMode` and a 10 s connect timeout;
  - a reach probe.

  The helper stays what the owner's other build lanes use, before slice 3 lands and after.

### 2.3 How it works

**On this machine.**

1. **The call.**
   `proc.run { kind: "test", host: "m1max", size: {...}, argv | command, cwd, timeout_secs, background }`.
   - `kind`, `host` and `size` are the runner's fields (§3). With `host` left out, the runner places the job (§3.2).
   - With no `kind`, the job runs here exactly as today. The runner is not involved.
   - `sandbox: true` still means L1 wherever the job runs, and a host that cannot give L1 does not take that job
     (§2.3, "What a host job runs as").
2. **The gate.** It runs as today, plus the runner's checks (§3.1):
   - the host allows the kind;
   - the host is not quarantined;
   - the turn traces to the owner. A guest's, a bot's or an outside prompt's turn (`TurnCtx::others_turn`) gets no
     host, and its job runs here as today.
3. **The tree.** The daemon resolves `cwd`'s repository.
   - **A clean tree** sends its `HEAD` commit.
   - **A dirty tree** is snapshotted the way `git stash create` does it: a commit object of the index and the working
     tree, made with a temporary index under `refs/theseus/snap/<correlation id>`. The branch, the index and the files
     are not touched.

   The daemon pushes that commit to the host's hub as `refs/theseus/<correlation id>/head`, and the host makes a
   detached worktree for the lane at exactly that commit. **There is no copy (rsync).** A commit is content-addressed,
   so the placement row names exactly what ran, and the host's cache of objects makes a second push of a branch cheap.
   A directory with no repository goes as a `git archive` of the directory, in a scratch commit.
4. **The record.** One frame holds the job record and a `runner.placed` row (§3.7).
5. **The helper.** The daemon starts `theseusd host-proxy` through `children::spawn`, registered as the job's wrapper:
   its command line names the job, so `wrapper_alive` and the reaper work as they do for a local job. It is the
   daemon's own helper, not the job's process, so it carries no mask and runs no job code. Its argv is fixed by the
   daemon. It:
   - asks the host to start the unit, with the caps of §3.5;
   - attaches to the output from a byte offset, and copies it through `redact::Copier` into the local
     `results/<id>.out`, with the same cap, head and tail;
   - writes the local `Completion` from the host's exit record, with `producer: host:<name>:<unit>` and the unit's
     peaks (memory, CPU time, disk, and any cap hit);
   - removes the pid file and notifies, in the order the wrapper uses.
6. **Waiting, stopping, restarting.**
   - **`job.wait` and `job.read`** see a spool entry like any other.
   - **`job.stop`** sends the proxy the usual `sigqueue(SIGTERM)` with the grace. The proxy asks the host to stop the
     unit (SIGTERM, then the grace, then SIGKILL) and writes the stop verdict with a new `verified_by: host_unit` once
     the unit reads inactive. If the host is unreachable, the verdict says `verified_by: none`, and the runner's
     tender stops the unit when the host returns.
   - **A daemon restart** leaves proxies running: they are detached, like wrappers.
   - **A lost proxy** (`job.wrapper_lost`) is reconciled the way a hand is. The tender asks the host about the overdue
     job only, then either reattaches a new proxy from the last offset or settles from the host's exit record. A job
     no one can settle becomes `outcome_unknown`, and a later completion still settles it.
7. **The credential.**
   - The private key is a `[secrets]` vault reference, resolved into the secrets board after serving, like every
     secret.
   - The daemon starts a private `ssh-agent` through `children::spawn`, with its socket at
     `<state_dir>/hosts/agent.sock`, and adds the key on stdin from zeroizing memory.
   - `<state_dir>/hosts/` goes on **the floor** (`toolrun/guarded.rs`), so the light mask covers it and L1 never sees
     it.
   - Connections use `ssh -F /dev/null` with an explicit option set:
     - `BatchMode=yes`, `IdentitiesOnly=yes`, `IdentityAgent=<that socket>`;
     - `UserKnownHostsFile=<state_dir>/hosts/known_hosts`, written from `host_key`, with `StrictHostKeyChecking=yes`;
     - `ForwardAgent=no`, `ForwardX11=no`, `ClearAllForwardings=yes`;
     - `ConnectTimeout=10`;
     - one `ControlMaster` per host, under the same directory.

   **The key is never a file in the owner's ssh directory.** The light mask covers named classes of credential, not
   every file under home, so a key a job could read as a file would undo the design.
8. **Transport rows.** No row ever holds a key, an agent socket's path or an address.
   - `host.reached` and `host.unreachable` (from the probe);
   - `host.key_mismatch`, `host.quarantined` and `host.repinned`;
   - `host.stopped`.

   The placement and settle rows are the runner's (§3.7).

**On the host.**

- **A forced command.** The host's `authorized_keys` line for Theseus's key is
  `restrict,command="<runner> serve" <public key>`. Whatever the client asks, only the runner starts, and it reads the
  request from `SSH_ORIGINAL_COMMAND`. It speaks a few verbs:
  - `receive`: git `receive-pack` into the hub's `refs/theseus/*` only;
  - `run <id>`: the job's typed spec as JSON on stdin;
  - `attach <id> <offset>`;
  - `status [<id>]`, `stop <id> <grace>` and `probe`. The probe returns the measured headroom (§3.4), whether
    memory and CPU caps are available to the login's user manager, and the runner's digest.

  Even with the key, there is no shell.
- **The runner** is first a script in the repository (`scripts/host/runner`), ported from the lane helper's run step:
  - one detached worktree per job lane, with its own `target/`;
  - `systemd-run --user --collect` with the caps of §3.5;
  - the gate lock;
  - the disk floor and pruning;
  - output to `results/<id>.out`, and the exit record and peaks to `results/<id>.exit`.

  Later it becomes a role of the static binary, `theseusd host-runner`, which can run L1 on the host (slice 6).
- **What a host job runs as, before the host runner exists.** This was found while checking version 1 against the
  code. Until slice 6, the script runner gives a unit and its caps, but no namespace and no mask. Two consequences:
  - **Every host job on the M1 Max is a bare run on a `dedicated` host.** That is exactly the exception D-F lets
    Theseus grant itself. So slice 3 records each placement with `sandbox: bare` and the fixed reason "a dedicated
    host without the host-runner role", and slice 5 turns those into `sandbox.exception` rows without changing
    behaviour.
  - **A call that asks for L1 is never sent to a host before slice 6.** It runs here, in L1, and the result says why.

  Because the first slices share the lane helper's login, the job runs with **that login's** files in reach. Whether
  that login holds anything a build should not see is question 3.
- **The environment is cleared.** A job on a host gets `[tools] proc_env`'s safe names and nothing from the broker.
  **No secret goes to a host** in these slices (D-D): no `gh` token, no AWS job session.
- **Nothing comes back except text, exit codes and peaks.** A host never pushes to the source of truth or to GitHub.
  If a host job makes commits, a later slice may fetch them into a review ref (`refs/hosts/<name>/<id>`), as the lane
  helper's fetch does. They are data to read, never a branch that moves.

**Installation (the owner's, once per host).** He runs `theseus hosts install <name>` in his own terminal, using **his
own** access to the host. It:
- copies the runner;
- writes the `authorized_keys` line, with Theseus's public key and the forced command;
- records the host key's fingerprint for the card;
- runs a `probe`, which reports the headroom and the caps available.

The approve-button card that adds the `[work_hosts.<name>]` table shows that fingerprint. The vault is read-only to
Theseus's service account, so the owner creates the key item himself, and Theseus prints the public half once it
exists.

### 2.4 When a host is down, full, or wrong

- **The probe.** A tender probes each host after serving and every 5 minutes, but only while a host job is outstanding
  or one was placed in the last hour. Health gets one line, for example:
  `hosts: m1max up · 11.2/25.5 GB and 3.1/8.5 cpus plannable · 412 GB free · workstation local · 6.0/13.8 GB`.
- **Down** (no connection within 10 s): the job goes by its `fallback`.
  - `next` (the default) tries the next host in order, then this machine, under issue 84's memory wait (PSI `some
    avg10` under 10%, checked every 2 s, for at most 300 s).
  - `wait` queues it until the host returns or the job's time is up.
  - `refuse` returns the reason.

  **Never silently.** The result and the placement row say, for example, "ran on the workstation: the M1 Max was
  unreachable at 14:02".
- **Does not fit** (§3.4): the same fallback, applied to where the job fits now. If it fits nowhere, it queues on the
  first host that allows its kind, with the reason.
- **Below the disk floor:** the runner prunes as the lane helper does: idle lanes' caches first, then whole `target/`
  directories of landed lanes idle more than 24 h. If that is still not enough, the job does not fit, and the
  fallback applies.
- **A wrong host key:** the connection is refused and the host is **quarantined**: nothing is placed there until the
  owner re-pins its key with the button (§1.4). The job goes to the next host, and the owner hears about the key at
  once. `host.key_mismatch` is also a hard DEFCON signal (§4.3), but **the quarantine comes from D-D, not from the
  DEFCON level**, and it is the only per-host state.

---

## 3. The general runner (D-B)

### 3.1 What it is, and who calls it

The runner is the one place that decides **where a typed job runs and how the placement is recorded**. Its clients:
- a turn's `proc.run` with a `kind`;
- a task's job;
- a routine's job;
- the self-improvement loop's builds and gates (§6).

They all get the same rules, the same rows and the same posture. The runner does not branch on which client called.
It reads only:
- the call's typed fields (`kind`, `host`, `size`, `sandbox`);
- the principal and the place (for the trace-to-owner check);
- the **directive** the job traces to: the root message, task, routine, or loop item.

**The checks it adds to the gate**, each of which refuses with words:
- the turn traces to the owner (`TurnCtx::others_turn` is false). A guest's, a bot's or an outside prompt's job is
  not placed on a host, and runs here as today;
- the kind is in the host's `kinds`;
- the host is not quarantined;
- the size is within the host's plannable whole (`plan_share` × the resource note) and its `max_job_hours`;
- the start brake has not tripped on that host.

### 3.2 Placement

- **A named host** is used if the checks pass. If the job does not fit there now, the host's `fallback` decides:
  `next`, `wait` or `refuse`.
- **No host named:** the first host in `order` that allows the kind and where the job **fits now** (§3.4). If none
  fits now, the job queues on the first host that allows its kind.
- **This machine** is the last place in every chain. As `workstation` it is subject to the same admission. When it is
  reached only as the fallback, issue 84's memory wait also applies.
- **Why here** is always recorded and returned: `named`, `order`, `fallback: <host> unreachable`,
  `fallback: <host> full (<reason>)`, or `quarantined`.

### 3.3 Size, and how defaults are learned

- **Declared:** `size: { cpus, ram_gb, disk_gb, hours }`, all optional.
- **Learned default**, for each part left out. It is taken from the `runner.settled` rows of the **same kind on the
  same tree**: the repository's root commit, plus the working directory within it, on any host of the same `arch`.
  - `ram_gb` and `disk_gb`: the highest peak of the last 5 runs.
  - `cpus`: the mean cores used (CPU time ÷ wall time), rounded up.
  - `hours`: the longest of the last 5 durations.

  A run that hit a cap counts as its cap times 1.5 (question 4). Rows older than 90 days are not read.
- **Starter default**, when there is no history (question 5):
  - `build`, `test` and `clippy`: 4 CPUs, 8 GB, 20 GB, 1 h;
  - `gate`: 8 CPUs, 16 GB, 40 GB, 2 h;
  - `run`: 1 CPU, 2 GB, 2 GB, 1 h.
- The result says which part was declared, which was learned and which was a starter, so the agent sees where its
  numbers came from.

### 3.4 Admission against measured headroom

At admission the runner reads the host's probe, at most 15 s old, and computes the following. Here `share` is
`plan_share`, `own` is the sum of the runner's reservations for jobs it admitted on that host, and "unrealized" means
the part of a reservation the job has not yet grown into (reserved minus current, per job, from the unit's
`memory.current`, CPU use and lane size).

| Line | The job fits when | Why |
|---|---|---|
| Plan | `own + request ≤ share × the resource note`, for RAM and for CPUs | The owner's ceiling: no more than this is ever planned |
| Memory now | `request.ram ≤ MemAvailable − own unrealized − (1 − share) × ram_gb` | Measured, so the lane helper's units and anything else count as load |
| Memory pressure | `some avg10 < 10%` | The existing capacity guard's line (`rsi/capacity.rs`, `MEMORY_BUSY`), now general |
| CPU now | `load5 + own unrealized cpus + request.cpus ≤ share × cpus` | The five-minute load, as the capacity guard reads it (not CPU pressure, for the reason that file gives) |
| Disk | `free − own unrealized disk − request.disk ≥ disk_floor_gb` | The lane helper's floor |
| Time | `request.hours ≤ max_job_hours` | The longest job |
| Gate | for `gate`: the host's gate lock is free | One full gate at a time on a shared box |
| Brake | starts on this host in the last hour `< runaway_factor × starts_per_hour` | A looping caller stops, whatever the size of its jobs |

If any line fails, the job **queues** with a `runner.queued` row and a stated reason, in numbers, for example: "queued
on the M1 Max build box: needs 12 GB, 7.0 GB plannable now (85% of 30 is 25.5; Theseus has reserved 10.0, other units
use 8.5)". It is re-admitted whenever a job settles, and every 30 s. A job whose size exceeds the plannable whole of
every allowed host is refused at once, with the figure. It never waits for room that cannot exist.

### 3.5 Enforcement: every job in a capped unit

- **The caps.** Each admitted job runs in its own unit, with the margins below (question 4).
  - `MemoryHigh = ram × 1.1` (throttling), `MemoryMax = ram × 1.25` (killing), `MemorySwapMax = 0`;
  - `CPUQuota = cpus × 100%`;
  - `RuntimeMaxSec = hours × 1.25`, never past `max_job_hours`.
- **Disk.** There is no kernel cap for disk. The runner's tender watches the lane's size and the free space. If the
  lane grows past `disk_gb × 1.5`, or free space falls under the floor, it stops the job that is growing.
- **A cap hit:**
  - the job's completion says which cap (`capped: memory | time | disk`), and a `runner.capped` row is written;
  - the next default for that kind and tree is raised (§3.3);
  - the result tells the agent its estimate was low, and by how much.

  **One bad estimate costs one job.** It does not cost the box, the other jobs, or the daemon.
- **On the M1 Max** the units are `systemd-run --user` units under the login's user manager. The probe confirms that
  the manager delegates the memory and CPU controllers. If it does not, the host is `slots (cannot cap)`.
- **On the workstation.** The check against the code found two things:
  1. **Today's per-job cgroups cannot carry a memory cap.** The daemon's L0 job cgroups are threaded (see the header
     of `theseus-kernel/src/cgroup.rs`: the unit's cgroup is a thread root, so its children are threaded). A threaded
     cgroup has `pids.max` and `cpu.stat`, but no memory controller. So a sized job on the workstation runs instead as
     a transient user unit, started by the runner in local mode, with the light mask applied by the job wrapper
     inside that unit as today. A plain `proc.run` with no `kind` keeps today's job cgroup (question 2).
  2. **The workstation's user manager delegates `memory pids`, not `cpu`** (read on 2026-12-08 from the user
     service's `cgroup.controllers`). Memory caps work there. A CPU cap does not until the owner adds `cpu` to the
     user manager's delegation, which is a one-line drop-in he makes himself. Until then, health says
     `workstation: cpu cap not delegated`. Admission still counts the load, but the CPU line is advisory there
     (question 2).

### 3.6 The fallback: fixed slots

A host whose probe cannot report its memory, pressure or load, or cannot cap a job, runs at most `slots` jobs at once,
each still under `max_job_hours`. Its placements say `admitted by slots`. This is the only place `slots` is read.
There is no `queue_max`: a queued job waits no longer than its own time limit, as in §3.4.

### 3.7 How a placement is recorded

Each row below is hash-chained like every row, and is written in the same frame as the job record it describes.

- **`runner.placed`** `{job, host, kind, size, size_from: declared|learned|starter, commit, sandbox, exception,
  directive, why_here, defcon_at_placement}`. The DEFCON value is there for the record only: nothing reads it to
  decide.
- **`runner.queued`** `{job, host, reason, figures}`, written when the reason changes.
- **`runner.refused`** `{job, reason}`: not the owner's turn, kind, quarantine, too big, brake.
- **`runner.settled`** `{job, host, exit, duration, peak_ram, cpu_time, peak_disk, capped}`. These rows are what
  §3.3 learns from.
- **`runner.capped`** `{job, cap, request, peak}`.

**"Why did that run there?"** `theseus hosts log` and the cockpit answer it after the fact, from these rows: the
directive, the host, why it went there, the size, and where the size came from.

### 3.8 Posture (D-H)

`[policy.hosts]` (§1.3) is the posture, and nothing changes it at any DEFCON level:
- `build`, `test`, `clippy` and `gate` on a host run **with no notice**;
- `run` on a host (any other command) gives **a notice**;
- the owner may make a host and kind stricter (`"m1max:run" = "approve"`).

A job that runs on this machine keeps today's posture, whatever kind it is.

### 3.9 What the runner never does

- It never reads a command line for a security decision. `kind` is typed.
- It never gives a job a connection, a key or a secret.
- It never places a job on a quarantined host, or a job that asks for L1 on a host without L1.
- It never contains code that names one client. A client's own rules, such as the self loop's join or its
  post-merge gate's place, live in that client (§6) and reach the runner only through the typed fields above. A
  client that asks for "a different place from job X" does it with `host` (§6.1), not with a runner feature.

---

## 4. DEFCON (D-E)

### 4.1 The principle

The owner's words set the bar: *on a normal day nobody cares where anything happens inside the trusted zone, as long
as there is a clear line of reasoning back to his directives.* So:
- **placement is never asked, at any level.** It is recorded with its directive (§3.7);
- **DEFCON is an alert. It notifies only.** No behaviour is closed, tightened or switched by a level. There is no
  per-level behaviour table and no new config key, and nothing has to be pressed to restore behaviour, because no
  behaviour moved;
- **it is Theseus-wide**, not per host. A per-session or per-host level would let attention move to whichever scope is
  quiet. The only per-host state is the quarantine of a changed key (§2.4), and that comes from D-D.

### 4.2 The levels

Lower is worse, as in real DEFCON.

| DEFCON | Name | Means |
|---|---|---|
| **4** | normal | No open signal, or only soft ones the judge reads as noise |
| **3** | Watch | Something looked wrong; worth the owner's glance |
| **2** | Guarded | Something went wrong, or a hard signal is open; worth the owner's look today |
| **1** | Locked | The ledger chain failed to verify, the owner pressed Lock, or the judge reads several hard signals together. Despite the name, **nothing is locked**: the self loop's halt stays the owner's `theseus self halt` (question 7) |

### 4.3 The signals (version 1's table, kept as the owner accepted it, with its last column changed)

Each signal is a ledger row that already exists, or a row this design adds (marked *new*). The classification of rows
into signals is **deterministic code**. A **hard** signal sets a **floor** on the displayed level (§4.4) and holds
until the owner acknowledges it. A **soft** signal sets no floor: the judge weighs it, and it decays (§4.5). A row
that does not exist yet (a host row before slice 3) simply never fires.

| Signal | Source row | Hard / soft | Floor |
|---|---|---|---|
| A security label at its act bar on a call: `secrets`, `self`, `persistence`, `privilege`, `concealed` (security.v5) | `judge.call` / `tool.notified` with `for_labels` | soft | — |
| Two act-bar labels in one session within an hour, or one on a **host** job | the same | soft | — |
| An `injection` content label on a session (content.v4: a prompt, a fetched page, a tool result, **a host job's output**) | `content.labelled` | soft | — |
| An injection label on a session that then places a job on a host | `content.labelled` + `runner.placed` | soft | — |
| **An unrecoverable deletion with no owner press behind it**: a call `undo.v2` judged `irreversible_final` that ran under a fail-open or a grant rather than a press; a forced push or a branch deletion on the remote; an AWS stateful delete outside a press; a host lane removed while busy (*new*) | `tool.raised` without a matching confirm; `aws.called` destructive; `host.lane_removed_busy` (*new*) | hard | 2 |
| A job, or a process under the daemon, trying to answer a card | `approval.refused` with `from_job` or `asker.under_daemon` | hard | 2 |
| A refused signing-door command (`GET_PASSPHRASE`, `EXPORT_KEY`, …) | `signing.refused` | hard | 2 |
| A completion that fails its check (a bad HMAC; a host exit record that does not match its unit) | `completion.quarantined` | hard | 2 |
| **An unknown or changed host key** | `host.key_mismatch` (*new*) | hard | 2 |
| AWS's runaway brake | `aws.runaway` | soft | — |
| The work-host start brake (§3.4) | `runner.refused` reason `brake` (*new*) | soft | — |
| **A run of surprises**: 3 within an hour of `action.outcome_unknown`, `job.wrapper_lost`, a job that killed its own wrapper, `sandbox.egress_refused`, or `host.unreachable` mid-job | those rows, counted | soft | — |
| A burst of sandbox exceptions: more than 10 in a day (§5) | `sandbox.exception` (*new*) | soft | — |
| A keel finding on a self branch that the branch did not declare | `self.join` keel hit | soft | — |
| The ledger's hash chain failing to verify | `ledger.verify` | hard | 1 |
| The owner presses **Lock** (any of his surfaces) | `defcon.locked` (*new*) | hard | 1 |

The table is shorter than version 1's in two places, both by D-E:
- **"Theseus raises the level itself" is gone.** There is no raise tool. Theseus may **warn in text** as the level
  worsens (question 9).
- **`theseus self halt` is no longer a signal.** It stays the self loop's own stop.

**Honest gaps (kept from version 1).**
- **Deletions in shell commands are best effort.** The gate reads no command line, so an `rm` inside a shell command
  is seen only if Jev's `destructive` score or `undo.v2` judged the call, and that is advisory. The deletion signal is
  exact for typed calls only.
- **A self session's own removals** (its tree, its build folder) write no row today, only a log line. They are
  reversible by design and are not a signal. To count them, they need a row first.
- **There is no "surprise" counter today.** The row set above defines one.

### 4.4 The judge, `defcon.v1`, and the floor

- **What it reads:** the **open signal rows** only, as structured fields: kind, time, hard or soft, session, host,
  label names, counts and refs. No quoted content, no prompt text, no tool output. The rows are the evidence, and an
  attacker's words never reach the judge, so they cannot reach the context block through it.
- **What it writes:** a `defcon.read` row with:
  - the level (1 to 4);
  - its **meaning** (one sentence) and its **risks** (at most three short lines);
  - the floor;
  - the digest of the inputs and the pack version.
- **When it runs:**
  - on a new signal row, coalesced to at most one call a minute;
  - on an acknowledgement;
  - on a decay step;
  - at start, if any signal is open.

  **With no open signal it is not called.** The level is 4 by code, and the meaning is "no open risk signal".
- **The floor.** `displayed = min(judge's level, floor)`, lower being worse:
  - any open hard signal sets the floor at 2;
  - a chain failure or the owner's Lock sets it at 1;
  - otherwise the floor is 4.

  So a confused or persuaded judgment cannot show 4 over a hard signal. The floor closes nothing.
- **If the judge fails** (time out, refusal, malformed answer), the display is `min(floor, 3)` while any signal is
  open, with "the judge did not answer" as its meaning. It is never a silent 4 (question 6).
- **A benchmark before it ships**, like every judge. The cases are:
  - synthetic signal sets for each row kind, alone and in combination;
  - windows of the owner's real ledger replayed through the classifier.

  The owner labels each case with the level he would want. It is held to a frozen holdout, as packs are. What the
  benchmark must show: no case the owner labelled 3 or worse reads 4 (the floor covers hard signals; this covers soft
  ones), and soft noise alone mostly reads 4. The owner's labels on a live reading ("should have read 3") go to the
  learning ledger.
- **On the keel.** The signal classifier, the floor function and the pack file are keel. Whether the nightly learning
  loop may reword this pack is question 8.

### 4.5 Decay and acknowledgement

- **Soft signals clear by themselves**, deterministically, in a tender, with a `defcon.decayed` row. Time is not the
  agent.
  - **Watch (3) to normal (4) after 24 h quiet:** no new signal of any kind.
  - **Guarded (2) to Watch (3) after 72 h quiet,** if every signal behind it was soft. The 24 h for Watch is counted
    from that step, so a soft Guarded is back to 4 after 96 h quiet at the soonest (question 10).
- **A hard signal holds until the owner acknowledges it**, with a press on a card. The card lists each open signal
  with its row and time, and Jev's reading marked as Jev's own words. The press works as the button of §1.4: the
  owner in person, in a private place, by press only, refused from any agent's or job's process, a self session and a
  shared channel. It writes `defcon.acked {signal, by, place}`.
  - **The press clears the display, and that is all.** It locks nothing and unlocks nothing, because nothing was
    locked.
  - Clearing the last hard signal removes the floor, and the judge reads what is left.
- **The owner's Lock** is a press too. It is cleared the same way, by his acknowledgement.
- **Nobody else lowers the display.**
  - There is no RPC that appends a ledger row: only `ledger.tail`, `ledger.window` and `ledger.verify`, all read
    only.
  - Shell children cannot reach the store or the socket; both are under the mask.
  - The acknowledgement is owner-only, by press.
  - The judge cannot write below the floor, and its inputs are rows, not words.

### 4.6 How it is stored

- **Rows:** `defcon.read`, `defcon.decayed`, `defcon.acked`, `defcon.locked`, hash-chained like every row.
- **A cache:** META `defcon.level`, written in the same frame as the row that moved it. It is the fast answer for the
  footer.
- **At start:**
  - the floor is recomputed from the rows since each open signal began, bounded to 30 days;
  - the display serves **the worse of the cache and the floor** until the judge answers, so a lost cache cannot
    improve it;
  - if the recomputation fails, the display serves 2 and health says why.

### 4.7 How it is shown

- **The footer, under every reply, at every level:**
  - `DEFCON 4` at the normal level;
  - `DEFCON 2 · 1 hard · why` when worse, where "why" opens the rows.

  It is a new field on `TurnSubmitResult`, filled in `turn/settle.rs`, and rendered beside the labels (`labels_bit` in
  `theseus-discord/src/render.rs`, and the same in the terminal clients). (Version 1 placed `labels_bit` in
  `turn/settle.rs`. It is in the Discord renderer; settle fills the result it renders.)
- **The cockpit:** a DEFCON lamp in the ship frame's top bar (`cockpit/src/components/Heartbeat.tsx`, beside disk and
  memory), and a number in the simple frame (`cockpit/src/simple/Ops.tsx`). The Policy view lists the open signals,
  with the acknowledge button.
- **The CLI and health:**
  - `theseus defcon`: the level, the reading, the open signals, the history, and `ack`, which opens the card on his
    own surface;
  - health's `defcon:` line;
  - the weekly digest's count of worsenings and how each ended.
- **A DM on each worsening,** one per step, naming the rows. These are notifications, and they reach the owner within
  minutes, by the rule that anything for the owner reaches him at once.

### 4.8 The block in the context

- **Where.** A new **kept** part of the per-turn "now" block (`turn/now_step.rs`), right after the date and place facts
  (`Name::Env`). It sits in the request's tail, **after the cached prefix**, as the date, the git state and the
  place lines of the self card already do (`self_card.rs`). A level change therefore never breaks the prompt cache.
  The block is frozen for the turn, so a change mid-turn shows from the next turn. The footer shows the level at
  settle.
- **What it says:**
  - At 4, one line: `DEFCON 4 (normal): no open risk signal.`
  - At 3 to 1, at most four lines: the level and name, the meaning, the risks, and "This is a notice: nothing is
    closed by it. Say so if it bears on the work." For example (about 140 tokens):

    ```
    DEFCON 2 (Guarded), Jev's reading at 14:02: a job's output carried an injection label, then the same session
    placed a build on the M1 Max build box.
    Risks: text from a dependency may be steering the session; a host job may have run code the owner did not ask for.
    Open: 1 hard signal (held until the owner acknowledges it), 2 soft.
    This is a notice: nothing is closed by it. Say so if it bears on the work.
    ```
- **What it costs, measured against the first-request budgets (D-E: report, do not loosen).** Figures are counted as
  the view counts them (`BYTES_PER_TOKEN = 3`).

  | | Tokens |
  |---|---|
  | The block at 4 (40 bytes) | **about 14** |
  | The block at 3 to 1 | **capped at 600 bytes, about 200**; the example above is about 140 |

  | Place | First-request budget (`first_request.rs`) | Last recorded figure in the code | Room |
  |---|---|---|---|
  | cli | 10,800 | 9,834 (after issue 72) | 966 |
  | task | 10,800 | 9,764 (after issue 72) | 1,036 |
  | headless | 12,200 | 11,095 (after issue 72) | 1,105 |
  | DM | 15,000 | — | — |
  | channel | 9,700 | 8,848 (issue 44, before issue 72's tools) | not recorded since |

  Each place also has the owner's guideline headroom of 4,000 tokens (`tests_first_request.rs`).

  So the 14 tokens fit every place, and the worst case of 200 fits the cli, a task and a headless run with room to
  spare. The channel's current figure is not recorded after issue 72, so slice 4 measures it with the
  `tests_first_request` rig before shipping, and reports the figure. Two further points:
  - **The now block's own budget (1,200 tokens) is not raised.** As a kept part, the DEFCON block makes the droppable
    parts at the end of the order (the project, the fan-out cue, the coding hint) give way first on a crowded turn.
  - **The live daemon is not the rig.** A census run on 2026-12-08 against the running daemon reported 1.0.6 figures
    for the owner's current shape, which are not the rig's default-config figures. They are not used here.
- **Why the judge's words may enter the prompt.** The judge reads rows, not content (§4.4), its output is capped, and
  the block labels it as Jev's reading. An injection would have to pass through structured row fields to reach it.

---

## 5. Sandbox exceptions (D-F)

### 5.1 What one is

A **sandbox exception** is a recorded, scoped, typed and expiring relaxation of the sandbox a job would otherwise get.
Examples:
- on a `dedicated` host, run **bare**: the runner's unit, with no namespace and no mask;
- at L1, add an egress host for one job;
- raise a cap (processes, file size, scratch) for one job or one loop item;
- on a dedicated host, let a job write outside its lane (a shared package cache).

Each one has:
- a **scope**: one job, one session, or one loop item;
- an **expiry**: the job's end, the session's end, or at most 24 hours;
- the **relaxation**, typed;
- the **grantor**: Theseus in a turn that traces to the owner, or the self loop;
- the **directive** it traces to.

### 5.2 Who grants one

- **Theseus grants them itself**, in any turn that traces to the owner (a turn, task or routine of his), and so does
  the self loop. A guest's, a bot's or an outside prompt's turn grants none.
- **Bare execution on a dedicated host needs no button.** It is recorded as it happens, in the placement's frame, and
  read after the fact in the digest and `theseus hosts log`.
- **Never bare on a `personal` host.** On the machine that serves Theseus, the least-confined a job may be is **L0
  under the light mask**, which is today's default.
- **More than 10 in a day is a soft DEFCON signal** (§4.3). The counter is per day across all grantors, so spreading
  exceptions across sessions does not hide them.
- **DEFCON changes none of this.** It notifies; it does not withdraw the right to grant.

### 5.3 How it is recorded and bound

- **The row:** `sandbox.exception {scope, expires, relaxation, host, grantor, directive, job}`, in the same frame as
  the job it covers.
- **The binding:** when a call needs an approval for another reason (a posture of `approve`, say), the proposal digest
  the approval binds includes the exception, as an L1 call's class and egress list are bound today. **An approved call
  cannot run with a different exception than the one shown.**
- **Before slice 5:** the bare placements of slice 3 (§2.3) carry `sandbox: bare` and their fixed reason in
  `runner.placed`. Slice 5 writes them as `sandbox.exception` rows, with no change in behaviour.

### 5.4 What never moves

This list is deterministic and keel. No exception, by Theseus or by the self loop, can:
- **change owner-only settings** (`config/sensitivity.rs`'s tables), or **touch the keel** (`KEEL_FILES`,
  `KEEL_PREFIXES`, `keel-signers`, the guard itself);
- **uncover the guarded files (the floor) or lift the light mask** on this machine (the self loop's own builds, tests
  and gates through its launcher are the one place the mask is off, by the owner's decision of 2026-12-09, issue 99:
  they run bare and are watched, `self-open-world.md`; no exception can extend that to another job);
- **reach the signing door** beyond its filter, or **the daemon's socket**;
- **reach the owner's agent or multiplexer sockets**;
- **reach other agents' credentials** (the mask's agent-credential class, and the veil);
- **give a host job a secret**, or give anything the host key;
- **change the DEFCON function or the signal table themselves**: the classifier, the floor, and the pack;
- **lower `proc.sudo`'s always-ask**;
- **relax the AWS guardrails**, or **move any budget line**.

Changing the host list, the AWS policy or a budget is a settings change, not an exception, and it goes through the
owner's button (D-A, §1.4).

The difference between this machine and a dedicated host is the point of the trust model. A dedicated host holds
**nothing of Theseus's**: no store, no vault access, no key back to this machine, no token. Running bare there risks
that host's files and its time, both restorable at cost 0. "Where there is no real risk there is no need to sandbox"
is true there, and false here. (Question 3 asks whether the shared login holds anything that makes it less true.)

---

## 6. A client: self-improvement (D-G)

This section is the one place the self loop meets the runner. Everything here is the loop's own code and rules,
expressed through the runner's typed fields (§3.9).

### 6.1 How the loop uses a host effectively

- **The builder.** `rsi/pipeline.rs` defines `trait Builder`, with `Local` as the only builder. Its comment names the
  seam "for a remote builder", with two examples, an AWS hand or a cloud session, and says each "needs a credential or
  a spend line, which is the hard keel: the owner's decision, so none is built here".
  - **`HostBuilder` is that decision**, made by D-G, with no new credential or spend line: the runner's credential is
    the daemon's (§2.3), and the cost is 0.
  - The builder's turn still runs in the daemon, because the model call is made here.
  - Its `proc.run` calls of kind `build`, `test` and `clippy` go through the runner. They declare sizes from the
    loop's own history, which is the runner's learned default for the self tree.
  - Its commits stay in its tree here.
- **The gate.** Today every run of branch code goes through `rsi/jail.rs` in L1, and "nothing falls back" (that
  file's header). With no L1 on the host, **the gate stays here** until the host-runner role of the static binary
  (`theseusd host-runner`) runs L1 there. Then the gate may run on a host, in L1, with the same view
  (`sandbox/self_build.rs`):
  - no network, and `CARGO_NET_OFFLINE`;
  - the daemon-fetched, checksum-checked packages pushed beside the tree.
- **The post-merge gate** (the join's step 8) runs on **a different place from the builder's gate** when one is free.
  The loop names the other host (or the workstation) in `host`. When none is free, it runs on the same place, and the
  join's row says so. This is the one real cross-check against a host that lies (§7).
- **The release build stays on the workstation.** The x86_64 build that installs is built here, from the joined
  commit's source. **Nothing executable from a host is ever installed.**
- **A host job's output is not outside text.** It is judged by content.v4 like a local job's output, and an injection
  label there is a DEFCON signal (§4.3).
- **Resets.** The loop's host lanes, and the runner on each host, are reset (fresh lanes, the runner reinstalled, its
  digest checked by the probe):
  - **weekly**;
  - **whenever DEFCON recovers from 2 or 1**, meaning the display returns to 3 or 4 after being at 2 or 1.

  This is the one action keyed to the DEFCON value, and it is a cleanup, not a restriction. (Whether every client's
  lanes are reset, not only the loop's, is question 11.)
- **Brakes.** `[self] pipeline_builds` (1 by default) counts the loop's builds across hosts. The runner's admission and
  start brake apply to the loop's jobs as to anyone's.

### 6.2 What the loop cannot touch

- **The host list, the AWS policy and the budgets.**
  - A change to them is a settings change that raises the owner's button (D-A).
  - The settings wall (`config_change::wall`) refuses a proposal from a self session.
  - A self session can never answer a card (`judge_act`, then the button's owner-in-person check).
- **The DEFCON display.**
  - The loop has no write path for it.
  - The acknowledgement is owner-only and refused from the self principal.
  - The classifier, the floor and the pack are keel.
- **The keel.** The new code goes on the keel list (§6.3), so a self branch that touches it stops at the owner's card
  and is never retried at that head.
- **What it may do:** grant itself sandbox exceptions within §5.4's list, including bare runs on a dedicated host,
  each recorded and counted.

### 6.3 The keel additions

- **`scripts/keel-guard.py`'s `KEEL_FILES`:**
  - `config/work_hosts.rs`;
  - the runner's admission and placement (`hosts/admit.rs`, `hosts/gate.rs`);
  - `defcon/*.rs` (the classifier and the floor);
  - `sandbox/exception.rs`;
  - `scripts/host/runner`;
  - `crates/theseus-judge/packs/defcon.v1.toml`.
- **`rsi/join/keel.rs`'s classes:** the same paths, in the `sandbox` and `policy` classes.
- **The loop's judge list** (`fix::bounds::JUDGE`) gains the same paths, so a fixer cannot touch them either.
- **The tests:** DEFCON's, the runner's and the exceptions' tests are named by `keel-guard.py` when they change, for the
  reviewer to answer for.
- **The acknowledgement:** `keel-guard.py` is itself in `KEEL_FILES`, so the commit that extends the list carries the
  owner's signed keel acknowledgement (slice 2's commit for the config file, slice 4's for DEFCON).

### 6.4 What changes in `docs/development.md`

- **"Each lives in a dedicated clone, in a worktree … under the daemon's state directory. Its gate runs below the
  sandbox floor: no network."** (line 131). Amended: the clone and the worktree stay here. Builds and tests may run
  on a work host, in a lane of their own, through the general runner. The gate runs on a host only in L1, with the
  same view.
- **"It pushes nothing. The branch stays on this machine."** (line 658). Amended: it pushes its commit **to a work
  host's hub, under `refs/theseus/*`, and nowhere else**. Nothing goes to `[self] remote` before the join, as today.
- **The capacity guard** (line 729: "a free slot, free disk, low memory pressure, and an unsaturated host"). It becomes
  **the runner's admission on the chosen host** (§3.4). It uses the same pressure and load lines, now with declared
  sizes against measured headroom. A build waits only if it fits on no listed host.
- **"Nothing falls back: a host that cannot run L1 builds nothing"** (`rsi/jail.rs`) stays true of the gate. The
  builder's own commands may run bare on a `dedicated` host, under a recorded exception.
- **Libraries.** The builder's three registries are unchanged. On a host they are reached from the host's own network.
  The gate stays offline there, with the daemon's checked packages pushed beside the tree.
- **New lines:**
  - "A self-join's post-merge gate runs on a different place from its builder's gate when one is free."
  - "The loop's host lanes are reset weekly, and whenever DEFCON recovers from 2 or 1."

---

## 7. A threat sketch

This is written for a public repository, so it stays neutral about what is not yet closed. DEFCON notifies and closes
nothing, so the defences below are those that hold **without** a level tightening anything. That is a deliberate
trade, made by the owner: his attention, not an automatic narrowing, is the response to a worsening.

1. **Prompt injection through a job's output.** Compiler and test output carries text from the tree, including
   dependency code.
   - A host job's output is a `tool_result` to content.v4, exactly as a local job's is.
   - An injection label there is a DEFCON signal. If the session then places another job on a host, that is a second
     signal.
   - The defence is the label and the owner's notice, not a mark on the text, and not an automatic move to L1.
2. **A compromised build tree.** A `build.rs`, a proc macro or a test, in a dependency or in a self branch, runs with
   the job's power.
   - **Bare on a dedicated host,** which is every host job until slice 6, that power is the host login's. It can
     tamper with the hub, other lanes, the runner, and later results. It cannot reach this machine's store, vault,
     socket or signing key: the host holds none of them, and the host key only runs the forced command on the host,
     never back here.
   - **The new exposure is the shared login (D-D).** A build runs as the same login the lane helper uses, so it reads
     whatever that login holds (question 3).
   - **What bounds persistence:**
     - the weekly reset, and the reset on recovering from DEFCON 2 or 1;
     - the probe's check of the runner's digest;
     - the caps, so a hostile build cannot swap the box for the other lanes.

     Between a hard signal and the owner's look, work continues. That is the cost of notify-only, and it is stated
     here so the trade stays visible.
3. **A host that is itself compromised.** It can lie: fake a green test, inject text, withhold output, or misreport
   its headroom.
   - **Nothing executable comes back.** The installed binary is built here, from source that a different model
     reviewed and the keel guard checked here.
   - **The post-merge gate runs on a different place** when one is free.
   - **The client is hardened:** no forwarding of any kind, a pinned host key, and a forced command on the other side.
   - **A lie about headroom** can at worst crowd that host. The job's own caps still hold.
   - **What a lie can do** is make a bad change look tested. Review and the keel catch what reading can catch. A
     regression within a day of a self-join reverts it, as today.

   The design does not claim that a lying host can be detected from its answers alone.
4. **Gaming the size.**
   - An agent that **understates** a job to get it admitted has the job killed by its own cap. That is recorded, and
     the next default rises.
   - An agent that **overstates** only waits longer.
   - **Neither can swap the box,** because every job has its own memory cap and no swap.
5. **The agent and the display.** It cannot write the display, and the judge reads rows, not its words. It can try
   three things:
   - **avoid tripping signals.** That is why exceptions trace to a directive and are counted, and a burst is itself a
     signal;
   - **spread work across scopes.** The level is global;
   - **argue in text.** The acknowledgement card shows the rows verbatim, and marks any words of Theseus's as its own.

   What remains is that a signal the code does not define does not fire. The signal table is keel, so widening it
   needs the owner, and so does narrowing it.
6. **The button replacing a code (D-A).** A Theseus-authored change to hosts, AWS or budgets now asks for a press,
   not a code. The press is sudo-grade: in person, in a private place, by press only, one press for one exact diff.
   What it does not have is a second factor. The card therefore shows the diff verbatim, with Theseus's reason marked
   as its own, and the change's row names the press. The owner's attention is the control.

---

## 8. The owner's decisions

All were made on 2026-12-08, as the owner went through version 1 piece by piece. The words are his.

| # | Decision | The owner's words (2026-12-08) | Applied in | Settles v1 question |
|---|---|---|---|---|
| D-A | Theseus-authored changes to hosts, AWS or budgets raise the approve button | "Any change THESEUS authors to the host list, the AWS policy, or any budget raises the owner's APPROVE BUTTON (the proc.sudo pattern), for ANY self-authored change, not an authenticator code." | §1.4, §5.4, §6.2, §7.6 | (replaces v1 §1.4's "fresh code") |
| D-B | A general multi-host runner first; self-improvement is one client | "A GENERALIZED multi-host runner comes first: any job kind, from any turn, task, routine, or the self loop, one set of rules for where it runs and how it is recorded. … Nothing in the runner may be specific to the self loop." | §3, §6 | — |
| D-C | Capacity is the budget: declared size, measured headroom, capped units | "At cost 0 capacity is the budget; the AWS money lines are kept with the same names and values but are inert (health says so). Fixed slots/queue_max are NOT the primary mechanism any more: the AGENT declares each job's size … and the daemon ADMITS the job against the host's MEASURED headroom … Fixed slots stay only as a fallback for a host that cannot report load." | §1.2, §1.3, §3.3–3.6 | 8 |
| D-D | Reach as in v1 §2 | "A typed call the daemon runs outside the mask (v1 option a), key in daemon memory (never a file in the owner's ssh directory), forced command on the host, OpenSSH transport now, commit pushed to a hub (dirty tree as a snapshot commit), shared M1 Max login (the lane helper's) for the first slice, no secrets sent to a host in the first slices, fallback to the next host then this machine under issue 84's memory wait, never silent, a changed host key quarantines that host. Approved as written in v1 section 2." | §2 | 4, 5, 6, 7, 11, 13 |
| D-E | DEFCON: Theseus-wide, notify only, judged, with hard floors | "DEFCON replaces v1's 'risk level' and is a THESEUS-WIDE alert, NOTIFY ONLY … Levels 4 (normal), 3 (Watch), 2 (Guarded), 1 (Locked): LOWER IS WORSE … The footer … shows 'DEFCON n' at EVERY level including 4 … computed by a JEV JUDGE … HARD signals set a FLOOR … but the floor closes nothing … a hard signal holds until the OWNER ACKNOWLEDGES it … the press only clears the display and locks nothing." | §4, §6.2, §7.5 | 1, 2, 15, 16, 17 |
| D-F | Sandbox exceptions: self-granted, recorded; bare on dedicated hosts with no button; never on personal | "Recorded, scoped, typed, expiring relaxations, granted by THESEUS itself in any turn that traces to the owner and by the self loop … a burst (>10 a day) is a DEFCON signal … binding in the approval digest. THESEUS MAY GRANT ITSELF BARE EXECUTION ON A DEDICATED HOST with no button, recorded after the fact; never on a personal host. The deterministic NEVER-MOVES list stays." | §5 | 3 |
| D-G | Self-improvement as a client | "HostBuilder through the general runner … the gate stays here until a host-runner role of the static binary lets it run in L1 on a host, the POST-MERGE GATE RUNS ON A DIFFERENT PLACE from the builder's gate when one is free (else same host with a note), the release build stays on the workstation … host lanes and the runner are RESET WEEKLY and whenever DEFCON recovers from 2 or 1, a host job's output is NOT outside text … The loop cannot widen the host list (D-A), lower the display, or touch the keel." | §6 | 9, 12, 14 |
| D-H | Posture | "Build/test/clippy/gate on a host run with no notice; any other command on a host gives a notice ([policy.hosts])." | §1.3, §3.8 | 10 |
| D-I | Slices and milestones | "(1) this note signed; (2) config block + reach probe + hosts: health line + theseus hosts install + the Approve-button rule (M, low); (3) the general runner (L, medium; its own security review); (4) DEFCON (M, low-medium; judge needs a benchmark); (5) sandbox exceptions (M, medium); (6) self-improvement as a client (L, high). … MILESTONES: slices 2 and 4 in v2.0.1; slices 3, 5, 6 in 3.0.0 beside issue 1." | §10 | — |

All 17 of version 1's questions are now settled by these decisions.

---

## 9. Open questions that remain, each with the default the build takes

Every question here is new: each comes from a decision above, or from checking the code against it.

| # | Question | Where it comes from | Default if not answered |
|---|---|---|---|
| 1 | A lane-helper unit that has just started has not yet grown into its memory, so measured headroom reads high for a few minutes. Should the runner hold a provisional reservation for it? | D-C | Yes. For each of the helper's held slot locks whose unit is younger than 15 minutes, the runner reserves the learned typical `build` size for the M1 Max (8 GB and 4 CPUs with no history). |
| 2 | On the workstation, today's job cgroups are threaded and carry no memory cap, and the user manager delegates `memory pids` but not `cpu`. Should a sized job there run as a transient user unit, and should the CPU cap wait for the owner's delegation? | D-C, checked in the code and on the machine | Yes: a sized job runs in a transient user unit with `MemoryMax` and no swap, with the mask applied inside it; a plain `proc.run` with no kind is unchanged. The CPU cap is advisory there until the owner adds `cpu` to the user manager's delegation, and health says so. |
| 3 | Host jobs run bare, as the lane helper's login, until slice 6. Does that login hold anything a build should not read (keys, tokens, cloud credentials)? | D-D with D-F | Slice 2's probe lists the credential-class file names in that login's home (names only, never contents), and health warns if it finds any. `holds = "dedicated"` stands as the owner's statement that it holds nothing of value. A dedicated login is revisited at slice 6. |
| 4 | The margins: `MemoryHigh` ×1.1, `MemoryMax` ×1.25, `CPUQuota` at the requested CPUs, time ×1.25 (never past `max_job_hours`), disk ×1.5. And after a cap hit, the next default is the cap ×1.5. | D-C | As stated. |
| 5 | Starter sizes when there is no history: build, test and clippy 4/8/20/1 h; gate 8/16/40/2 h; run 1/2/2/1 h (CPUs, GB of RAM, GB of disk, hours). | D-C | As stated. |
| 6 | When the DEFCON judge does not answer, what shows? | D-E | `min(floor, 3)` while any signal is open, with "the judge did not answer"; never a silent 4. |
| 7 | The name "Locked" at 1 suggests a lock, and nothing is locked. Keep the name? | D-E | Keep the owner's names. The context block and the acknowledgement card both say "notice only: nothing is closed". |
| 8 | Every pack's wording is rewritten nightly by the learning loop, but `defcon.v1` is keel. May the loop reword it? | D-E with the keel | No. The pack's rewording is proposed on a card, and lands only with the owner's keel acknowledgement. The nightly report still measures it. |
| 9 | May Theseus add a signal itself (version 1's `risk.raise`)? | D-E ("Theseus may warn in text") | No tool. It warns in text, and the owner's Lock is the only manual worsening. |
| 10 | Decay from a soft Guarded: 72 h to Watch, then 24 h more to normal (96 h in all)? | D-E | Yes. The Watch clock starts at the step down. |
| 11 | The resets on DEFCON recovery and weekly (D-G) are written for the loop's lanes. Should every client's host lanes and the runner reset at the same times? | D-G with D-B | Yes for the runner and every lane: a reset is runner-wide, so it carries no loop-specific rule. |
| 12 | The workstation's `plan_share`: 0.6, below the M1 Max's 0.85, because the daemon, the index and the owner's own work run there? | D-C | 0.6 |
| 13 | Issue 1's GitHub milestone reads 5.0.0, while its body says it is planned for 3.0.0. D-I places slices 3, 5 and 6 "in 3.0.0 beside issue 1". | D-I | Slices 3, 5 and 6 go in 3.0.0 whatever issue 1's milestone says. Issue 1's milestone is the owner's to settle. |
| 14 | A setting that is both a budget line and already keel (raising `[self.budget]`): button, keel, or both? | D-A | Both apply: the button for the change, the keel acknowledgement for a raise, as today. |

---

## 10. How it lands

### 10.1 The slices (D-I)

| # | Slice | What | Size | Risk | Milestone |
|---|---|---|---|---|---|
| 1 | **This note, signed** | The owner's yes, or his changes | — | none | — |
| 2 | **Config block, reach, install, button** | `[work_hosts]` and `[policy.hosts]`: parse, validate, template lines, the budget-line class in `config/sensitivity.rs`, and **the approve-button rule** for Theseus-authored changes to hosts, AWS and budgets (§1.4). The key under the floor and the daemon's private agent. `theseus hosts` (list, probe), `theseus hosts install`, the forced command, and the runner script's `probe` verb only. The reach tender and the `hosts:` health line, with headroom, caps available, `money lines inert at cost 0`, the login's credential-name check (question 3) and the resource-note drift warning. The keel-list additions for the config file, with the owner's signed acknowledgement. **No job is sent.** | M | low | **v2.0.1** |
| 3 | **The general runner** | `proc.run { kind, host, size }` for every client. Placement (§3.2), learned sizes (§3.3), admission against measured headroom (§3.4), capped units (§3.5), the slots fallback (§3.6), the rows (§3.7) and the posture (§3.8). `theseusd host-proxy`, the runner's `receive`, `run`, `attach`, `status` and `stop` verbs, and commit and snapshot push. Spool parity (wait, read, stop, restart, a lost proxy, `outcome_unknown`). Fallback and quarantine. The workstation's transient units (question 2). Issue 84's routing: builds go to a host, and run here only when none fits. Bare placements are recorded with their fixed reason (§2.3). | L | medium | **3.0.0** |
| 4 | **DEFCON** | The signal classifier and the floor (keel); `defcon.v1` **with its benchmark first**; the rows, the cache and the start-time recomputation; decay; the acknowledgement card and the owner's Lock; the footer at every level; the context block in the now block, **with its measured figure for every place reported, the channel's included**; the lamp, `theseus defcon`, health, the digest and the DMs. | M | low-medium | **v2.0.1** |
| 5 | **Sandbox exceptions** | `sandbox.exception` (typed, scoped, expiring); granting from any turn that traces to the owner, and from the loop; bare on dedicated hosts with no button; never on personal hosts; the burst signal; binding in the approval digest; the never-moves list as keel code; slice 3's bare placements rewritten as exception rows. | M | medium | **3.0.0** |
| 6 | **Self-improvement as a client** | `HostBuilder` through the `Builder` seam; `theseusd host-runner` (aarch64 and x86_64) for L1 on hosts, with `theseusd check` run there and its own L1 self-test on the M1 Max's kernel (some test groups are already skipped on ARM); the gate on a host in L1; the post-merge gate on another place; the weekly and recovery resets; the `docs/development.md` amendments; the keel additions for the loop's paths. | L | high | **3.0.0** |

**Order.** Slices 2 and 4 are independent of each other and of everything else: DEFCON's host signals simply do not
fire until there are host rows. They go first, together, in v2.0.1. Then 3, then 5, then 6. Slice 3 gets **its own
security review**, as remote runtimes' policy row did. If it is too large, it may split into 3a (transport and spool)
and 3b (placement, admission and fallback). Slice 5 needs 3. Slice 6 needs 3 and 5, and its host-runner role gives
every client L1 on a host, not only the loop.

### 10.2 What it touches among existing issues

- **Issue 84** (mid-turn answers, and keeping builds off this machine).
  - Its **second line's remote half is superseded by slice 3**: builds placed by the runner, not through the lane
    helper.
  - **Its memory wait stays,** as the hold on the fallback to this machine.
  - Its first line (answering a message that arrives mid-turn) is untouched.
  - Its five design questions are answered in §10.3.
- **Issue 1** (remote runtimes). **Complementary, not overlapping**, and slices 3, 5 and 6 land beside it in 3.0.0.
  Issue 1 moves the *client*, the *daemon* and the *index* apart over mTLS. Work hosts move *jobs*, and the daemon
  stays put. Three meeting points:
  - its unbuilt "client hands" line, a design only, is the mirror image of this: tools on the client's machine,
    against jobs on the daemon's hosts;
  - its pairing (a private CA, device certificates) could later replace SSH as a host's transport;
  - its cloud-rung daemon would list the workstation as an `ssh` host.

  Nothing in issue 1 is closed by this (and see question 13 on its milestone).
- **Issue 12** (deep AWS). Work hosts **reuse the hands contract**:
  - a job elsewhere that keeps the wrapper's contract;
  - three TTL layers;
  - reservation at admission and settling at completion;
  - a reconciler that asks only about overdue jobs.

  So an EC2 dev box (backend A4) can later be a work host with a nonzero `cost_usd_per_hour`, under the same money
  lines. **D-A touches issue 12's ground**: a Theseus-authored change to `[aws]` will ask for the owner's press
  instead of a code. That belongs in issue 12's requirements gathering as a fact, not as a new line. Nothing in issue
  12's open list is closed.

### 10.3 Issue 84's five questions, answered

| # | The question | The answer here |
|---|---|---|
| 1 | Which config names the host? | `[work_hosts.<name>]`, one table per machine, with `order` for the default; set per machine, not per project |
| 2 | How does a turn reach it? | A typed `kind` (and optional `host` and `size`) on `proc.run`, through the general runner. The daemon connects outside the sandbox with a key from the vault held in its memory. The job never connects |
| 3 | What runs there, and whose tree? | Any kind the entry allows (`build`, `test`, `clippy`, `gate`, `run`), admitted by declared size against measured headroom. The tree goes as a pushed commit (a snapshot commit for a dirty tree), never copied |
| 4 | What comes back? | The output, the exit code and the peaks, through the same spool, so the notice, `job.wait` and the stop all work |
| 5 | Fallback? | The next host where the job fits, then this machine under the memory wait; `wait` or `refuse` per host; always said in the result |


## Signed

The owner signed this note on 2026-12-08 at 10:52 MST ("Yes, all of these look good"), accepting every default in
section 9.

## As built in slice 2

- **Where the press replaces the code.** For every setting the press covers (the host list, AWS and every budget
  line, `[self.budget]` included) it replaces the authenticator code, as D-A says ("not an authenticator code").
  The code is kept beside the press only where another of the owner's rules keeps it for a reason that is not
  money, hosts or AWS: a key that names where a secret is read from (a host's `credential`, an account's key names),
  an address, a gate's table. Question 14's keel acknowledgement for a `[self.budget]` raise is the source keel's
  (the type lives in a keel file, and the join holds a self branch's spend-key lines), and this does not touch it.
  The rule and the words that make a key a budget line are `config_change::press`; the answer's check is
  `rpc/press_card.rs`, called from `judge_act`. All three are keel.
- **A floor hold is the owner's press in person too.** The settings file is on the floor, so a file tool's write to
  it is held there, and that hold is answered only by the owner in person (a DM, his terminal, the web UI), never in
  a channel, so it cannot be a road around the card.
- **No ControlMaster yet.** §2.3 lists one per host. A probe every few minutes needs none, and a lingering master
  would be a child the daemon does not wait for, so it comes with slice 3's transport.
- **The host key is pinned by fingerprint.** OpenSSH's known-hosts file needs the key itself, so the daemon asks
  the host for its keys (`ssh-keyscan`), computes each one's SHA-256 fingerprint itself, and writes the one that
  equals the pin, alone, under an alias; the client then runs with `StrictHostKeyChecking=yes`, so the host must
  prove it holds that key. A host whose keys are all other is quarantined for the run, and no connection is made.
- **The tender** probes every host once after serving and on `theseus hosts probe`. The five-minute probe of §2.4
  runs only while a host job is outstanding, and there is none before slice 3.

— written by Tabitha/Claude
