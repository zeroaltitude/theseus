# cockpit

The cockpit (spec §3.14): the daemon's web UI, a Vite app served by `theseusd` at `/`. React, Tailwind, ECharts, React Flow, TanStack.
Its build, `crates/theseusd/cockpit/dist`, is not committed.

- `src/simple/`: the front door: Ops, Work, Bench, Telemetry, Config, Memories (`docs/design/web-frame.md`, `docs/design/the-day.md`).
- `src/views/`, `src/components/`: the instrument pages and their parts. `src/ops/`: the Operations page. `src/ship/`: the Ship.
- `src/lib/`: pure halves, each with a test in `test/`. `src/protocol.gen/` is generated: never edit it.

## Reading

- **Read only what is on screen, and never poll.** A panel reads while it is open and re-reads on the daemon's pushes: two closed
  inspectors once read 5,000 rows every 3 seconds.
- **One copy of the ledger**: `useHistoryRows()`, or `onNewRows` for a hook that only acts on new rows. Never a second `ledger.tail` loop.
- **One work set a page** (`simple/ops/workset.ts`, `useWorkBoard`): a page that joins the lists again shows another number.
- **What the daemon has worded or decided is shown, never worked out here**: an answer's options, a stage, what waits
  (`task.list {needs:true}`), a notice's policy, a panel's groups (`lib/panel.ts` mirrors the protocol's rule on its fixture).
- **A number that counts things opens exactly those things.** Take it from the list. One that opens nothing is no button.

## Acting

- **Every act is a protocol method with its posture in the verb table** (`ops/verbs.ts`, `simple/config/verbs.ts`: done, armed or asked first). It goes
  through `useOpsAct` or `ActButton`: a bare `call` forgets the confirmation and the time machine.
- **Acts are off while a page shows the past** (`useWorld()` is not null).
- **Unsent words belong to the session** (`lib/composing.ts`), never to a composer's state: a box moves between columns, and his words
  are gone.
- **The one mark of having reviewed is `list.clear`.** Never add a second.
- **A new key** is a row of `ops/keys.ts`'s `KEYS` with a handler, and a verdict in `SIMPLE_VERBS`.
- **Never delete a row of the parity table to make its test pass**: it is what an old page showed and a new one must.

## Showing

- **Every view keeps its state in the address**, so it deep-links. A hosted view's own keys must not be `v`.
- **Every panel has its `help`, every chart its table view** (`?table=`).
- **No page has a width of its own**: `simple/frame/arrange.ts` picks the arrangement, and what is in a column answers to the column. A
  new page takes a rule for each arrangement and a row in `test/stand-in/pages.ts`.
- **The look is tokens and shared components**: restyle in `index.css`, not view by view. A new brass class needs its plain step in
  `simple/simple.css`.
- **A colour outside an ECharts option follows the mode** (`mode.ts`); inside the Ship's night island it is the CSS token.
- **No kind's colour near a state's**: colour carries state.
- **The past is folded, never invented**: a new kind of row that changes a view needs its step in `lib/timemachine.ts`.
- **A scrub redraws under 100 ms**: the fold keeps an unchanged entry the same object, and a heavy view defers.

## The Ship

- **It shows only the daemon's data and moves only when something happens.** A motion is a row of `ship/motion.ts`, with the event
  that starts it. An idle Ship is a few composites a second; Calm draws no frame: an idle page once took three cores.
- **Endless decorations stop when nothing changes** (`lib/stir.ts`).
- **Sound is off until the operator turns it on, and off again at each load.** The Ship stays at night in either mode.
- Keep the post's targets 8-bit and its composite at four reads a pixel: that is what costs a CPU rasteriser.

## Building and checking

- `npm ci`, then `npm run lint`, `npm test`, `npm run build` (`tsc -b && vite build`, stricter than the type check alone).
- A tested module is pure: it imports the protocol's types with `import type` and names its own imports with `.ts`, since node strips
  the types and bundles nothing.
- **Look at your change**: `npm run build && npm run look` draws the pages at eleven sizes on made-up data.
- After a change, load every view from a scratch daemon and read the console.
- **The synthetic fleet never ships**: a production dist has no `ses_synth` in it.
- Measure the Ship on a quiet CPU with `?bench=1`, `?scale=1`, `?swell=0`; headless Chrome never hides a page by itself.

## Traps

- **The dev server connects straight to a scratch daemon** (`THESEUS_DEV_DAEMON`, never the operator's 7433), whose `[web] dev_origin`
  names it. **Never add a `/ws` proxy**: it relays other pages and users to the daemon from your socket.
- A GLSL comment inside a template literal must not contain a backtick: it ends the string, and the error names the wrong cause.
- The first load after adding a dependency can fail while Vite re-optimizes. Load it again.
