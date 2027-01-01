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

## The day

1. **The figures** (`records.rs`), with no model: what failed and how often, what the owner corrected, finished work that did not go
   live, what has stood still for two days, and which tasks cost most.
2. **The look:** one call of a model over them, in a task without tools. It names at most five causes, the most useful first. One that
   was named before counts up and is not kept twice. Where the clone has a remote `upstream` that has gone on, taking in its main is a
   cause as well.
3. **The work:** the first open cause gets a task. There is one at a time, and none is begun while anything of the owner's waits to run
   or to land, or once the day's money is spent.
4. **The end:** a cause is mended once its landing is live, or on main where nothing is installed. It is given up after two tries
   without that, after an install that did not come about, and where it needs a guarded file. What is given up is not begun again.

The morning note has one line: what was found, mended and given up, and what it cost. "Pause everything" holds all of it.

## Whose word it is

The owner's standing wish. `exchange/cause.rs` keeps it as `Given`, as it does for the work of a project that he gave. Both are his
word for landing and for nothing else: what reads `wall::his` does not take them. A change to a guarded file needs his own request or
his signature, so one that he did not ask for does not land.
