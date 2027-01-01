"""What the Harbor adapter does that needs no Harbor (theseus-n88g.3).

- `profile`: the bench profile (`bench/theseus-bench.toml`) with the lines a
  trial sets (the model, the limits, the task's working directory);
- `run_script` and `stop_script`: the shell a trial's container runs, with
  the harness sampler around the turn (`sampler.py`, theseus-7gir.12);
  `daemon_script`, the async bench's trial on a daemon of its own
  (`bench/async/`);
- `ENDS`: what each of `theseus ask`'s exit codes says (theseus-n88g.2,
  `theseus ask --help`).

Standard library only, so the tests (`test_bench.py`) run without Harbor.
"""

from __future__ import annotations

import json
import os
import re
import shlex
import tomllib
from pathlib import Path
from typing import Any

import efficiency as ef
import measure as msr
import plan as planmod
import sampler as smp

PROFILE = Path(__file__).resolve().parent.parent / "theseus-bench.toml"
# The routed arm's profile (theseus-eo3h): the plain one with the judge and
# the routing table on, and the Jev key as a second secret.
PROFILE_ROUTED = Path(__file__).resolve().parent.parent / "theseus-bench-routed.toml"
# The profiles the routed arm names, each given the trial's loop cap.
ROUTED_PROFILES = ("sonnet", "sonnet_high", "opus", "opus_high", "fable", "haiku", "haiku_high")
# The environment variable that holds the Jev key (the profile's
# `jev_api_key = "env:TYPESAFE_API_KEY"`): passed into the container for the
# routed arm only.
JEV_KEY_ENV = "TYPESAFE_API_KEY"
# What a trial may spend before it stops is $2.00 (`TRIAL_BUDGET_USD`), the
# same budget Claude Code's `--max-budget-usd` gets. Theseus's spend limit
# (`THESEUS_BENCH_SPEND_LIMIT`, `[kernel] spend_limit_usd`) is what stops a
# trial, and the kernel reserves a call's worst case before it runs: the
# output cap at the output price plus the input estimate at the input price
# (`Catalog::reserve_micros`), and no profile caps its output, so the cap is the
# model's own (128,000 tokens; DeepSeek's is 384,000 and Kimi's 131,072, in
# `efficiency.MAX_OUTPUT_TOKENS`). So a trial that has spent $1.99 would be refused the call that
# takes it past $2.00 by the reservation alone, and stop early. The default
# limit is therefore the budget plus one maximum reservation at the arm's
# model (`spend_limit_usd`): 128,000 output tokens and, for the input, as many
# again (a mid-trial context), at the model's list price, rounded up to a
# quarter dollar. That is $3.75 for Sonnet 5.5 (1.28 + 0.26 = 1.54, so 1.75)
# and $5.25 for Opus 5.5 (2.56 + 0.51 = 3.07, so 3.25). A trial past
# $2.00 of real spend is named in its report (`efficiency.OVER_BUDGET_USD`).
TRIAL_BUDGET_USD = 2.0
RESERVE_OUTPUT_TOKENS = 128_000   # the cap of a model without a row in `efficiency.MAX_OUTPUT_TOKENS`
RESERVE_INPUT_TOKENS = 128_000
RESERVE_STEP_USD = 0.25
# The routed arm's default clears Fable's reserve with room for what the
# trial has spent (review of theseus-eo3h; the number is the owner's): one
# Opus 5.5 call reserves about $2.6 and one Fable 5.1 call about $6.5.
ROUTED_SPEND_LIMIT_USD = 20.0
# The trial limit under `measure.no_cap` (theseus-710ch, the owner 2026-10-25
# 23:17): not "no limit" — a runaway guard. The kernel must still refuse a
# trial that loops, because a driver's own spend stop counts *finished* trials
# only, so it overshoots by about one trial times the parallelism and latches
# once tripped (memory `tb-driver-spend-stop-latches`). $50 is about seven
# times the most expensive uncapped trial on record (Codex's $6.54 on the
# 10-25 run, whose mean was $1.37), so it cannot bind a trial any arm has ever
# run while still bounding one that goes wrong. It replaces the budget term
# only: the arm's model reservation is still added on top, since a reservation
# the limit cannot clear would end the trial at exit 5 before it spent
# anything (theseus-xkzsn is the same hazard from the other side).
# `THESEUS_BENCH_SPEND_LIMIT` still names another, and overrides this.
NO_CAP_TRIAL_LIMIT_USD = 50.0
# A trial's daemon's day ceiling (theseus-l9on), `[kernel]
# daily_spend_ceiling_usd`, set explicitly so a run never meets the daemon's
# default ($200) by surprise: this many times the trial's spend limit, above
# it, so the limit (exit 5) is what ends a trial, and the ceiling bounds what
# the limit does not count (the routed arm's Jev calls) and a daemon whose
# limit failed. `THESEUS_BENCH_DAY_CEILING` names another; a key of its own,
# apart from the trial limit.
DAY_CEILING_PER_LIMIT = 2.0
# The ceiling's mode (theseus-9e02): the daemon's default only warns at the
# ceiling, so a trial sets `stop` beside it, and a benchmark run never spends
# past its own budget.
DAY_CEILING_MODE = "stop"
DAY_CEILING_ENV = "THESEUS_BENCH_DAY_CEILING"


# The providers the adapter has a `[providers.*]` shape for (theseus-fhwo7),
# spelled as the model catalog spells them (crates/theseus-core/src/catalog.rs).
# `key_env` is the variable the human who runs the arm sets; its name is data
# here and its value is never read into a file, a profile or a record. The
# daemon reaches it as `env:<key_env>` through the provider's `[secrets]` entry.
# Anthropic is the profile's own `[model]` and needs no block.
ANTHROPIC_PROVIDER = "anthropic"
PROVIDERS: dict[str, dict[str, str]] = {
    "zai": {"api_base": "https://api.z.ai/api/anthropic", "secret": "zai_api_key",
            "key_env": "ZAI_API_KEY"},
    "moonshot": {"api_base": "https://api.moonshot.ai/anthropic", "secret": "moonshot_api_key",
                 "key_env": "MOONSHOT_API_KEY"},
    "deepseek": {"api_base": "https://api.deepseek.com/anthropic", "secret": "deepseek_api_key",
                 "key_env": "DEEPSEEK_API_KEY"},
}


def split_model(name: str | None) -> tuple[str, str]:
    """`-m`'s `provider/model` as (provider, model); a bare model, or none,
    is Anthropic's (the default, `claude-sonnet-5-5`). A provider the adapter
    has no shape for raises, naming the ones it has."""
    provider, _, model = (name or f"{ANTHROPIC_PROVIDER}/claude-sonnet-5-5").rpartition("/")
    provider = provider or ANTHROPIC_PROVIDER
    if provider != ANTHROPIC_PROVIDER and provider not in PROVIDERS:
        raise ValueError(
            f"the bench profile has no provider {provider!r} (from {name}): it runs "
            f"{', '.join([ANTHROPIC_PROVIDER, *PROVIDERS])}")
    return provider, model


def key_env(provider: str) -> str:
    """The environment variable that holds `provider`'s key."""
    return "ANTHROPIC_API_KEY" if provider == ANTHROPIC_PROVIDER else PROVIDERS[provider]["key_env"]


def reservation_usd(model: str) -> float:
    """One maximum reservation at `model`: its output cap (the catalog's
    `max_output_tokens`, `efficiency.MAX_OUTPUT_TOKENS`, else
    `RESERVE_OUTPUT_TOKENS`) at its output price plus `RESERVE_INPUT_TOKENS`
    at its input price (the bench's list prices, `efficiency.LIST_PRICES`, the catalog's numbers), rounded up to
    `RESERVE_STEP_USD`."""
    p = ef.LIST_PRICES.get(model.split("/")[-1])
    if p is None:
        raise ValueError(f"no list price for {model}: add it to efficiency.LIST_PRICES")
    cap = ef.MAX_OUTPUT_TOKENS.get(model.split("/")[-1], RESERVE_OUTPUT_TOKENS)
    raw = (cap * p["output"] + RESERVE_INPUT_TOKENS * p["input"]) / 1e6
    return round(-(-raw // RESERVE_STEP_USD) * RESERVE_STEP_USD, 2)


def trial_budget_usd(env: dict[str, str] | None = None) -> float:
    """What a trial may spend before the kernel stops it: `TRIAL_BUDGET_USD`,
    or `NO_CAP_TRIAL_LIMIT_USD` under `measure.no_cap`."""
    return NO_CAP_TRIAL_LIMIT_USD if msr.no_cap(env) else TRIAL_BUDGET_USD


def spend_limit_usd(model: str, env: dict[str, str] | None = None) -> float:
    """The plain arm's default spend limit at `model`: the trial's budget
    (`trial_budget_usd`) plus one maximum reservation."""
    return round(trial_budget_usd(env) + reservation_usd(model), 2)


def routed_spend_limit_usd(env: dict[str, str] | None = None) -> float:
    """The routed arm's default: `ROUTED_SPEND_LIMIT_USD`, or the no-cap
    guard plus Fable's reservation, which is what the $20 was built from."""
    if not msr.no_cap(env):
        return ROUTED_SPEND_LIMIT_USD
    return round(NO_CAP_TRIAL_LIMIT_USD + reservation_usd("claude-fable-5-1"), 2)


# The capped default at Sonnet 5.5, the R0 arms' model. Deliberately computed
# against an empty environment: a module constant that moved with
# `NO_CAP_ENV` would make a run's conditions unreadable from the code. An
# arm's live limit comes from `spend_limit_usd` / `routed_spend_limit_usd`.
SPEND_LIMIT_USD = spend_limit_usd("claude-sonnet-5-5", {})

# `theseus ask`'s exit codes, by how the turn ended (theseus-n88g.2).
ENDS = {
    0: "done",
    1: "failed",
    2: "usage",
    3: "unreachable",
    5: "spend_limit",
    6: "waiting",
    7: "refused",
    8: "cut",
    9: "stopped",
    130: "signalled",
    143: "signalled",
}

# The files a trial's run leaves in its agent log directory.
TURN = "theseus-turn.json"
HISTORY = "theseus-history.json"
EXIT = "theseus-exit.txt"
LOG = "theseus.log"
DONE = "theseus-done"
# The routed arm's two reads of the ledger, taken after the history: Jev's
# judgments (`judge.call`, with their cost) and where each turn ran
# (`route.decided`).
# How long `ask` follows what its turn left for later (theseus-mqxk; the CLI's
# default is 30 minutes): 0, so a trial ends with its turn, as every run before
# the follow did, and a rerun compares with them (theseus-mqxk's review). A run
# that wants late results back sets THESEUS_BENCH_FOLLOW_FOR to the task's
# agent timeout less a margin (Harbor's SIGTERM at the timeout ends the follow).
FOLLOW_FOR = "0"
FOLLOW_FOR_ENV = "THESEUS_BENCH_FOLLOW_FOR"

# The seconds of a task's timeout the turn's deadline leaves out: one minute
# for the stop note's report, the stop script and the history read. The turn
# is told the rest (`ask --deadline`, theseus-5mkz1), so its time steer and its
# stop-and-report can fire before Harbor's timeout ends the trial unreported.
DEADLINE_MARGIN_S = 60
# `THESEUS_BENCH_DEADLINE=0` runs the turn with no deadline (an A/B).
DEADLINE_ENV = "THESEUS_BENCH_DEADLINE"


def task_timeout(task_dir) -> float:
    """The task's agent timeout in seconds, from `task.toml`'s `[agent]
    timeout_sec` under `task_dir` (900 when absent or unreadable)."""
    try:
        cfg = tomllib.loads((Path(task_dir) / "task.toml").read_text())
        return float(cfg.get("agent", {}).get("timeout_sec") or 900)
    except (OSError, ValueError):
        return 900.0


def deadline_secs(timeout: float) -> int | None:
    """The turn's deadline for a task of `timeout` seconds: the timeout less
    `DEADLINE_MARGIN_S`, none when that leaves under 60 s or when
    `THESEUS_BENCH_DEADLINE=0`. Harbor's timeout multiplier is not read (the
    async agent does not read it either), so the deadline falls early, never
    late."""
    if os.environ.get(DEADLINE_ENV) == "0":
        return None
    left = int(timeout) - DEADLINE_MARGIN_S
    return left if left >= 60 else None
JUDGE = "theseus-judge.json"
ROUTES = "theseus-routes.json"


def ended(code: int | None) -> str:
    """`done`, `failed`, `spend_limit`, …: what an exit code says."""
    return "unknown" if code is None else ENDS.get(code, "unknown")


def settings(
    model: str,
    workdir: str,
    *,
    max_loops: int = 200,
    spend_limit_usd: float = 2.0,
    proc_sync_secs: int = 900,
    system: str | None = None,
    api_base: str | None = None,
    routed: bool = False,
    day_ceiling_usd: float | None = None,
    effort_bounds: str | list[str] | None = None,
    end_note: bool = True,
    provider: str = ANTHROPIC_PROVIDER,
) -> dict[tuple[str, str], Any]:
    """The `(table, key)` values a trial sets in the profile: the lines it
    marks "set by the adapter", and the optional system text and API base.
    The day ceiling is `day_ceiling_usd`, else `day_ceiling`'s. `effort_bounds`
    (a plan's, `plan.effort_bounds`) caps the efforts Jev may ask for.
    `end_note` false writes `[model] end_note = false`; true leaves the
    daemon's default (on). A `provider` other than Anthropic (`PROVIDERS`)
    is carried into `[model]` and `[profiles.bench]`, with its `[providers.<name>]`
    block and a `[secrets]` entry naming its key's variable as `env:<NAME>`."""
    s: dict[tuple[str, str], Any] = {
        ("model", "model"): model,
        ("profiles.bench", "model"): model,
        ("model", "max_loops"): max_loops,
        ("profiles.bench", "max_loops"): max_loops,
        ("kernel", "spend_limit_usd"): float(spend_limit_usd),
        # A conversation has no limit unless one is set (329).
        ("kernel", "session_limit_usd"): float(spend_limit_usd),
        ("kernel", "daily_spend_ceiling_usd"): float(
            day_ceiling(spend_limit_usd) if day_ceiling_usd is None else day_ceiling_usd
        ),
        ("kernel", "daily_spend_ceiling_mode"): DAY_CEILING_MODE,
        ("tools", "projects_dir"): workdir,
        ("tools", "proc_sync_secs"): proc_sync_secs,
    }
    if provider != ANTHROPIC_PROVIDER:
        if routed:
            raise ValueError("the routed arm's profiles are Anthropic's: no other provider")
        p = PROVIDERS[provider]
        s[("model", "provider")] = provider
        s[("profiles.bench", "provider")] = provider
        s[("model", "api_key_secret")] = p["secret"]
        s[(f"providers.{provider}", "api_base")] = p["api_base"]
        s[(f"providers.{provider}", "api_key_secret")] = p["secret"]
        s[(f"providers.{provider}", "kind")] = "anthropic_messages"
        s[("secrets", p["secret"])] = f"env:{p['key_env']}"
    if system:
        s[("profiles.bench", "system")] = system
    if api_base:
        s[("model", "api_base")] = api_base
    if effort_bounds is not None:
        s[("routing", "effort_bounds")] = planmod.effort_bounds(effort_bounds)
    if not end_note:
        s[("model", "end_note")] = False
    if routed:
        # The profiles the router may pick run as many loops as `bench` does.
        for name in ROUTED_PROFILES:
            s[(f"profiles.{name}", "max_loops")] = max_loops
    return s


def end_note_on(value: Any) -> bool:
    """`--ak end_note=…`: off for `off`, `0`, `false`, `no`; else on (none is on)."""
    return str(value).strip().lower() not in ("off", "0", "false", "no")


def day_ceiling(spend_limit_usd: float, env: dict[str, str] | None = None) -> float:
    """A trial's daemon's day ceiling, in dollars: `DAY_CEILING_ENV` from
    `env` (the process's environment by default) when it names one above
    zero, else `DAY_CEILING_PER_LIMIT` times the trial's spend limit."""
    named = (os.environ if env is None else env).get(DAY_CEILING_ENV, "").strip()
    if named:
        v = float(named)
        if not v > 0:
            raise ValueError(f"{DAY_CEILING_ENV}={named!r} must be a dollar amount above zero")
        return v
    return DAY_CEILING_PER_LIMIT * float(spend_limit_usd)


def profile_effort(text: str | None = None, path: Path | None = None) -> str | None:
    """The reasoning effort the bench profile asks for, `[profiles.bench]
    effort` (theseus-n6p5): the same one the other arms ask for
    (`measure.EFFORT`)."""
    parsed = tomllib.loads((path or PROFILE).read_text() if text is None else text)
    return parsed.get("profiles", {}).get("bench", {}).get("effort")


def profile(text: str, values: dict[tuple[str, str], Any]) -> str:
    """`text`, a TOML profile, with each `(table, key)` of `values` set: the
    line that holds the key is replaced, a missing key goes at the top of its
    table, and a missing table is added at the end. The result is parsed, and
    each value checked, before it is returned."""
    lines = text.splitlines()
    table, found = "", set()
    for i, line in enumerate(lines):
        head = _header(line)
        if head is not None:
            table = head
            continue
        m = re.match(r"\s*([A-Za-z0-9_-]+)\s*=", line)
        if m and (table, m.group(1)) in values:
            lines[i] = f"{m.group(1)} = {_toml(values[(table, m.group(1))])}"
            found.add((table, m.group(1)))
    for t, k in values:
        if (t, k) in found:
            continue
        entry = f"{k} = {_toml(values[(t, k)])}"
        at = next((i for i, line in enumerate(lines) if _header(line) == t), None)
        if at is None:
            lines += ["", f"[{t}]", entry]
        else:
            lines.insert(at + 1, entry)
    result = "\n".join(lines) + "\n"
    parsed = tomllib.loads(result)
    for (t, k), v in values.items():
        got = parsed
        for part in t.split("."):
            got = got.get(part, {})
        if got.get(k) != v:
            raise ValueError(f"the profile's [{t}] {k} is {got.get(k)!r}, not {v!r}")
    return result


def run_script(bin_dir: str, state: str, logs: str, sampler: str | None = None,
               sample_ms: int = smp.INTERVAL_MS, routed: bool = False,
               follow_for: str = FOLLOW_FOR, deadline: int | None = None) -> str:
    """The trial's one command, run as the task's user, with the instruction
    in `THESEUS_BENCH_INSTRUCTION` (unset before anything else starts).

    `theseus --spawn theseusd --json ask --follow-for <follow_for> -` runs the
    turn in the background (following what it left for later for at most
    `follow_for`, `FOLLOW_FOR`'s 0 by default), its pid kept for
    `stop_script`; then its exit code is written, the
    session's history is read from the store (the trajectory, and the spend
    of a turn cut short), and the done marker is written. A failure's last
    `theseus:` line goes to stderr, where Harbor reads a failed command's
    cause, and the command exits with `ask`'s code.

    With `deadline` (seconds; `deadline_secs`), the ask carries `--deadline
    <n>`: the turn is told its time and the progress check can steer and stop
    it (theseus-5mkz1). Without it only the spend steer can fire.

    With `sampler` (its path in the container), the harness sampler
    (`sampler.py`, theseus-7gir.12) starts before the turn and stops after
    the history is read, before the done marker; it never fails the run.

    With `routed` (theseus-eo3h), the history is followed by two reads of the
    ledger, `JUDGE` (the `judge.call` rows: Jev's calls and their cost) and
    `ROUTES` (the `route.decided` rows: which profile each turn ran on), at
    most 1000 rows each. A failed read leaves its file empty and fails
    nothing."""
    b, s, lg = (shlex.quote(p) for p in (bin_dir, state, logs))
    spawn = f"{b}/theseus --spawn {b}/theseusd --json"
    arm = ef.ARMS["theseus"]
    limit = f" --deadline {shlex.quote(str(deadline))}" if deadline else ""
    start = stop = ""
    if sampler:
        start = smp.start_script(sampler, logs, state, arm["names"], arm["wrapper_args"],
                                 sample_ms) + "; "
        stop = smp.stop_script(logs, state) + "; "
    ledger = ""
    if routed:
        ledger = "".join(
            f"{spawn} ledger -n 1000 -k {kind} > {lg}/{out} 2>> {lg}/{LOG}; "
            for kind, out in (("judge.call", JUDGE), ("route.decided", ROUTES))
        )
    return (
        'instruction="$THESEUS_BENCH_INSTRUCTION"; unset THESEUS_BENCH_INSTRUCTION; '
        f"rm -f {lg}/{DONE}; "
        f"{start}"
        f'printf "%s" "$instruction" | {spawn} ask --follow-for {shlex.quote(follow_for)}{limit} - '
        f"> {lg}/{TURN} 2> {lg}/{LOG} & "
        f"echo $! > {s}/ask.pid; wait $!; rc=$?; "
        f"echo $rc > {lg}/{EXIT}; "
        f"{spawn} history > {lg}/{HISTORY} 2>> {lg}/{LOG}; "
        f"{ledger}"
        f"{stop}"
        f"touch {lg}/{DONE}; "
        f"if [ $rc -ne 0 ]; then grep '^theseus: ' {lg}/{LOG} | tail -n 1 >&2; fi; "
        "exit $rc"
    )


# The async bench's driver reaches the daemon through a link of this name
# beside the state, so its polls' `comm` is not a harness name (`ARMS`).
POLL = "async-driver"


def daemon_script(bin_dir: str, state: str, logs: str, sampler: str | None = None,
                  sample_ms: int = smp.INTERVAL_MS) -> str:
    """The async bench's trial (theseus-7gir.16): a real daemon for the
    whole trial, not one turn on stdio, so a job, a task, or a wake that
    outlives the turn is still read. The daemon starts in a session of its
    own on `<state>/theseus.sock` (its pid in `theseusd.pid`), the
    conversation's session is opened (its id in `session`, where the driver
    reads it to send its messages), and the instruction is its first turn;
    the command exits with that `ask`'s code, as `run_script`'s does, and
    leaves the daemon running for the driver's settle and finish.

    `<state>/async-driver` (`POLL`) is a link to `theseus` for the driver's
    own calls, so the sampler sees them as outside the harness. With
    `sampler` (its path in the container), the harness sampler starts before
    the daemon, in a session of its own so that it outlives this command, as
    `run_script` runs it (theseusd's job wrappers apart); the driver's finish
    stops it after the daemon's clean stop (`driver.Theseus.finish_script`)."""
    b, s, lg = (shlex.quote(p) for p in (bin_dir, state, logs))
    cli = f"{b}/theseus --json"
    start = ""
    if sampler:
        arm = ef.ARMS["theseus"]
        start = "$detach sh -c " + shlex.quote(
            smp.start_script(sampler, logs, state, arm["names"], arm["wrapper_args"], sample_ms)) + "; "
    return (
        'instruction="$THESEUS_BENCH_INSTRUCTION"; unset THESEUS_BENCH_INSTRUCTION; '
        f"export THESEUS_SOCKET={s}/theseus.sock; rm -f {s}/session {lg}/{DONE}; "
        f"ln -sf {b}/theseus {s}/{POLL}; "
        "detach=$(command -v setsid || true); "
        f"{start}"
        f"$detach {b}/theseusd < /dev/null > /dev/null 2>> {lg}/{LOG} & echo $! > {s}/theseusd.pid; "
        f"i=0; until {cli} health > /dev/null 2>&1; do i=$((i+1)); "
        f"if [ $i -ge 100 ]; then echo 'theseus: the daemon did not answer in 10 s' >&2; exit 3; fi; "
        "sleep 0.1; done; "
        f"ses=$({b}/theseus sessions open --label bench 2>> {lg}/{LOG}) || exit 3; "
        f'echo "$ses" > {s}/session; '
        f'printf "%s" "$instruction" | {cli} ask -s "$ses" - > {lg}/{TURN} 2>> {lg}/{LOG}; rc=$?; '
        f"echo $rc > {lg}/{EXIT}; "
        f"if [ $rc -ne 0 ]; then grep '^theseus: ' {lg}/{LOG} | tail -n 1 >&2; fi; "
        "exit $rc"
    )


def stop_script(state: str, logs: str, wait_secs: int = 20) -> str:
    """After Harbor's timeout: a SIGTERM to the turn's `theseus`, which
    stops the turn as `/stop` does and its daemon cleanly (exit 9), then a
    wait for the run's own end (its history read, the sampler stopped, the
    done marker). A second SIGTERM, if the first is not done in `wait_secs`,
    ends it at once (143), and the daemon still stops cleanly. A sampler the
    run's end did not stop is stopped last."""
    s, lg = shlex.quote(state), shlex.quote(logs)
    wait = (
        f"i=0; while [ ! -e {lg}/{DONE} ] && [ $i -lt {int(wait_secs)} ]; "
        "do sleep 1; i=$((i+1)); done"
    )
    return (
        f'pid=$(cat {s}/ask.pid 2>/dev/null); if [ -n "$pid" ]; then '
        f'kill -TERM "$pid" 2>/dev/null; {wait}; '
        f'[ -e {lg}/{DONE} ] || kill -TERM "$pid" 2>/dev/null; {wait}; fi; '
        f"{smp.stop_script(logs, state)}; exit 0"
    )


def _header(line: str) -> str | None:
    m = re.match(r"\s*\[([A-Za-z0-9_.\-]+)\]\s*(#.*)?$", line)
    return m.group(1) if m else None


def _toml(v: Any) -> str:
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        # A JSON string is a TOML basic string: the same escapes.
        return json.dumps(v, ensure_ascii=False)
    if isinstance(v, list):
        return "[" + ", ".join(_toml(x) for x in v) + "]"
    raise TypeError(f"no TOML for {v!r}")
