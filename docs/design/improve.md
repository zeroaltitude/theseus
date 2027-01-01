# He improves himself

Once a day Theseus looks at his own records and mends what he finds there. This decides only where such a task comes from. The work
itself is an ordinary task: the same tools, tests and review, and it lands with [`work.land`](landing.md) as any other does.

Code: `crates/theseus-core/src/improve/`.

## When it is on

It is on where the clone of `[landing] repo` may be pushed to and signs with a key of its own. There is no other mode and nothing to
turn on. Whoever keeps a fork, or was given the right to push, has it as the maintainer does. He asks at the start, once a day, and
each hour while the answer is no, with a push that is not made (`git push --dry-run`).

`theseus health` says it in one line: on and for how much a day, or off and what would turn it on. The owner is told once, when it is
first on.

```toml
[landing]
improve = true           # false turns it off
improve_day_usd = 30.0   # the most that a day of it may cost
```

- **Switched off,** a task that is under way is cancelled at the next start with its helpers, and lands no more.
- **One Theseus to a clone.** The first that may push writes its state directory into the clone's git settings (`theseus.improves`).
  Another one with a copy of the same settings is off, and says whose the clone is. `theseusd --scratch` is always off.
- **The day's money is a hard end.** The look, the tasks and all below them count together, by the clock day in which the money is
  spent, and with what a call could cost before it is made. Past it the work rests where it is, as a held task does. It goes on by
  itself after midnight. Nobody is asked for more.

## The day

1. **The figures** (`records.rs`), with no model: what failed and how often, what the owner corrected, finished work that did not go
   live, what has stood still for two days, and which tasks cost most.
2. **The look:** one call of a model over them, in a task without tools. It names at most five causes, the most useful first. One that
   was named before counts up and is not kept twice. Where the clone has a remote `upstream` that has gone on, taking in its main is a
   cause as well.
3. **The work:** the first open cause gets a task. There is one at a time, and none is begun while anything of the owner's waits to run
   or to land, or with less than a dollar of the day left.
4. **The end:** a cause is mended once its landing is live, or on main where nothing is installed. It is given up after two tries
   without that, after an install that did not come about, and where it needs a guarded file. What is given up is not begun again.

The morning note has one line: what was found, mended and given up, and what it cost. "Pause everything" holds all of it.

## Words of others

A failed call can hold somebody else's words, and they must not become a task.

- Of a tool whose answers may be others' words (`external.rs`), the figures have its name, the kind of error and the count. The words
  stay out.
- All other words from the records are quoted beside the brief, as text of others, and are never in it. So Jev's injection question is
  asked of them, which it is not of a brief.
- A look that read something marked names no cause.
- A task that read something marked does not land on this word, and what its helpers read counts as well. `work.land` refuses it, and
  asks again right before the push. By then outside text that Jev gave no answer on counts as marked. The task
  reports, and the owner gets one line: "Shall this land? …". His "land it" is a request of his own, and that lands it. The same holds
  for the work of a project that he gave.

## Where he sees it

As any other task, in Working and in every list, with who started it. It reports where a task begun from his DM does (`open_own`): the
task home, and his DM where there is none. What a landing of it came to is told there too. Only what needs him goes to the DM.

## Whose word it is

The owner's standing wish. `exchange/cause.rs` keeps it as `Given`, as it does for the work of a project that he gave. Both are his
word for landing and for nothing else: what reads `wall::his` does not take them. A change to a guarded file needs his own request or
his signature, so one that he did not ask for does not land.
