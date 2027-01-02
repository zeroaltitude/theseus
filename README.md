<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/theseus-logo.svg">
    <source srcset="docs/assets/theseus-logo-animated.svg" type="image/svg+xml">
    <img src="docs/assets/theseus-logo-animated.gif" alt="Theseus: a Greek ship on an old coin, sailing at night. Most of its planks are worn ivory; a few are new gold ones." width="200">
  </picture>
</p>

<h1 align="center">Theseus</h1>

<p align="center">
  <strong>A quirky, fun, deeply opinionated harness for durable, long-horizon tasking.</strong>
</p>

<p align="center">
  <img alt="Version 2.0.0" src="https://img.shields.io/badge/version-2.0.0-d6a548?style=flat-square">
  <img alt="Rust 1.98 or later" src="https://img.shields.io/badge/rust-1.98%2B-13314d?style=flat-square">
  <img alt="Runs on Linux" src="https://img.shields.io/badge/runs%20on-Linux-13314d?style=flat-square">
  <img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-13314d?style=flat-square">
</p>

<p align="center">
  <a href="#what-we-care-about">What we care about</a> ·
  <a href="#benchmarks-in-the-loop">Benchmarks in the loop</a> ·
  <a href="docs/proof.md">Proof points</a> ·
  <a href="#set-it-up">Set it up</a> ·
  <a href="docs/status.md">Status</a> ·
  <a href="#issues-ideas-and-questions">Issues</a> ·
  <a href="docs/spec/README.md">The design document</a>
</p>

---

## What Theseus is

Theseus is a personal AI agent that lives on your own Linux machine as one small service. You talk to it in Discord,
in a terminal, in your browser or out loud in a voice call, and it does real work with real tools: it edits code,
runs commands, reads the web, drives AWS and Google Workspace, and keeps long jobs running in the background. It
calls Anthropic's Claude models directly, and can add others that speak the same API, or OpenAI's.

It is built for work that outlives a conversation: the job you start on Monday and answer from your phone on
Wednesday, the check it runs every Friday, the fault it found in itself overnight. And it has opinions. It would
rather tell you than ask you, remember than be told twice, and be measured than be believed.

The claims on this page are measured wherever they can be, with their dates and with the places where Theseus
loses. Proof points are collected in **[Proof points](docs/proof.md)**, and the raw runs are in [the
benchmarks](docs/benchmarks/omnibus.md). The long ones were last run in October 2026, on earlier builds: read the dates.

It is one daemon (`theseusd`), the memory index it starts and looks after as a second process (`theseus-index`), a
thin command line (`theseus`), a terminal UI, and a web cockpit the daemon serves itself. Linux only, by design: it is built on cgroups, namespaces, seccomp and pidfds, with no portability layer.

<p align="center"><img src="docs/assets/planks.svg" alt="" width="100%"></p>

## What we care about

These are the things we care about most. They are also what sets Theseus apart from other attempts at a personal
agent. Every section ends with a page that says how it is built, what is still rough and what is coming.

### Work that outlives the conversation

Ask for something long and it becomes a task with a context of its own: a post in Discord with a live card, a
pinned board that moves from *working* to *needs you* to *done*, and the same task in the terminal, the cockpit and
a voice call. When a task has a question it appears on every surface at once, and one answer (a button, a key,
`theseus answer`, or a spoken "approve") clears it everywhere. Type into a running task and it takes your message
at its next step. Write while a conversation is at work, and you get an answer in seconds while the work goes on. Ask for
something to run every morning and each run is a fresh task. Ask to be reminded on Friday and it sets a wake for then.

Your own plans live in the same place. A thing you mention as something to do is written down for you, a project holds
its tasks in one order, and `theseus project take` has Theseus work through them by itself, for as much money as you say.

A task with nothing to do is a record on disk, not a process, and a task due later sleeps until then, so you can
hold thousands of them. Pull the plug and each one picks up where it was. [Durable
tasks](docs/features/durable-tasks.md).

<p align="center"><img src="docs/assets/readme/one-task-every-surface.svg" alt="One task in the middle, joined to Discord, the terminal, the cockpit and a voice call. A question is asked on every surface at once and one answer clears it everywhere. The task survives a kill, a reboot and an upgrade." width="820"></p>

### Fast as a testable feature

The prompt is ready in tens of milliseconds, the model's first words appear as it writes them, and restarting or
upgrading the daemon is something you can do in the middle of a sentence. We wrote the speed down as budgets, and
every change is checked against them before it lands, so Theseus cannot get slower by accident. [Fast, as a
contract](docs/features/fast-as-a-contract.md).

### Judgment in the loop

Before the model answers, Theseus asks [TypeSafe](https://typesafe.ai)'s Jev a handful of small typed questions:
what kind of message this is, which model should answer and with how much effort, and what the message carries. A
thank-you goes to a small model, most code to Claude Sonnet, and design to Claude Opus, and `theseus why` says which, and
why. Every judgment is recorded with its probabilities and can be replayed, so a new version of a question can be measured
on what was really asked. Jev takes a key of its own; when it is slow or down, the work goes on without its judgments. [Jev in the core](docs/features/jev-in-the-core.md).

### A prompt you can read

Each request is compiled from the store for that turn: the standing instructions and personas, your context files,
the guidance for the conversation's topics, the last exchanges here and in your other places, one line each for the older
ones, the notes recall found, and an attached project's slice at the end. Every request has a manifest, and `theseus why`
prints it: each block, its tokens, where it came from, and what was left out and why. [Context compiled for each
turn](docs/features/compiled-context.md).

### One memory

Something you said last week, in another channel, about another project, comes back when it matters, with a link to
the message it came from. Bring your history from Claude Code, Codex or OpenClaw with `theseus import`, and it
knows your past from the first day. Every persona, conversation and task draws on the same memory, so nothing has to be
told twice. That holds in shared channels too: put it only where you trust the people with what it knows
([privacy](docs/privacy.md)). [It remembers everything](docs/features/memory-across-sessions.md).

### A self-guided, expanding ontology

Theseus keeps its own map of the people, places and things it meets. The kinds of context are data, not code: a
table of twelve kinds, from where you are (a guild, a channel, a thread, a project, a person) to what it is about
(a topic, an event, a resource, a capability, an expertise, a culture, a persona), whose entries form a tree, and
any entry can carry guidance. Each conversation is placed in the entries it belongs to, and each prompt is compiled with
their guidance.

The map grows by itself. As you talk, Theseus files each private conversation under the entries it fits and starts
a new entry when nothing fits, and tells you with a one-line undo. An import's topics are filed with one command,
`theseus import topics`. Each night a sweep merges duplicates, lets a filing it made lapse after 30 days unless it
is renewed, renames what has drifted, and creates and names a new kind when the same unlisted answer keeps coming
up. New kinds and renames are in the morning note, and what the sweep does can be undone. A person is one record
with many handles, and it holds what they do and own.

The map is part of indexed memory: a note that shares an entry with the conversation ranks higher in recall.
Imported history is sorted onto seven shelves (a diary, an encyclopedia, a cookbook, procedures, a casebook, a
register and a dictionary), read from the memory index. A shelf is a sorted set of conversations; a book is what
Theseus will write from a shelf, and none is written yet (planned for 3.0.0). [The
ontology](docs/design/m4-boundaries.md#28-the-ontologys-first-slice).

### It learns from your corrections

When you correct a judgment or a choice of model, Theseus keeps it as a label. Each night it measures its judgments against those
labels, on cases it held back. `theseus learned` lists what it changed about itself that way, each with its undo.

It can mend its own code, too. Give it a clone of this repository that it may push to, and once a day it looks at its own records,
picks what went wrong most, and works on it in ordinary tasks, within a day's limit you can lower or switch off. Such a change
is tested and lands by the same steps as all work on Theseus, without asking first, and goes back by itself when the new build
is not healthy. [How it improves itself](docs/design/improve.md), and [from a commit to the running
program](docs/design/landing.md).

### Many characters, one mind

Give it more than one persona: a name, an emoji, a voice, and a file that describes its character. Start a message
with `@name` and that persona answers, in the same conversation, with the same memory. A task speaks as the persona that
started it. [Personas](docs/features/personas-and-threads.md).

### It trusts you, and asks only when it matters

Theseus is built for a machine its owner set up and trusts, so it does not nag. It notifies rather than blocks: a
task it started itself, a long turn, a chain of tasks ten deep, a command as root all run, and you hear about them. When
something it read seems to be steering it, it tells you once and goes on: a label, not a refusal.

What it does stop for is the thing that cannot be taken back. Before a tool acts, Theseus asks Jev whether the action
could be undone. If there is a safer way to do the same work, such as keeping a copy first, the model is sent back to
do it that way. What is final by its nature is raised to you as a question. Under that judgment is one rule no model can lower: a plain write, edit or patch to
a file whose current contents nothing else holds is held, whatever the model answered.

The stored record is raw and is never rewritten; secrets are swapped for their names only on the copies that leave
the machine. [It trusts its environment and keeps a true record](docs/features/trusted-environment.md).

### Talk to it where you are

Discord is a full surface: a lively chat with the tool lines small and grey so you can tell them from the answer, a
home for every task, and a voice channel where it listens, talks back and lets you interrupt. The terminal UI and
the web cockpit show the same conversations and tasks, live. We keep shrinking the list of things that need a command
line: answering a call that waits for your approval is a button or a spoken word, and trusting a project is a slash
command. What you write while it is away is read when it comes back. [Discord](docs/discord.md), [the command
line](docs/cli.md).

<p align="center"><img src="docs/assets/readme/work.png" alt="The cockpit's Work page, with made-up data. On the left what waits, the projects and the places. In the middle one project: its next date, what it has cost, its milestones on a line, and a panel of an architect, a writer and a reviewer whose second round passed. On the right one task, with buttons to have Theseus do it, be reminded, or mark it done." width="820"></p>

### A real coding agent underneath

It edits, builds, tests and fixes the way a good coding agent does, with language servers as tools and each edit's
new compiler errors in its result. Coding is the floor we hold ourselves to. On its own model it is level with the
field, in places it is behind, and [Proof points](docs/proof.md#a-real-coding-agent-underneath) says where.
[Coding](docs/features/coding.md).

<p align="center"><img src="docs/assets/planks.svg" alt="" width="100%"></p>

## Benchmarks in the loop

Measuring is part of how every change lands, and it runs at two speeds.

- **Fast benchmarks on everything that lands.** `main` moves only through a gate that
  runs the start, restart, upgrade, job and turn benchmarks against written budgets: 50 ms from start to answering,
  150 ms for a crash and restart, 200 ms for a binary swap under load. A missed budget stops the change exactly as
  a failed test does, and raising a budget needs the owner's own word.
- **Long benchmarks on every even major version.** Odd majors build and even majors measure. On an even major the
  long benchmarks run on the build that shipped, against the field: coding on Terminal-Bench 2.0, recall across
  conversations, kill and resume, and speed and memory beside other harnesses. `2.x` is the first of these. 2.0.0 opens it:
  its own long runs come after it, and until then every such number here is an older build's.
- **Improve, never tune.** After a run we ask what would make Theseus better for a person using it, and that
  becomes work. Nothing is tuned to a score. The losses are published beside the wins: [Proof
  points](docs/proof.md#where-theseus-loses) opens with them.

<p align="center"><img src="docs/assets/readme/benchmarks-in-the-loop.svg" alt="Two loops. Every change that lands passes a gate that holds the code to written budgets, and a missed budget stops it. On every even major version the long benchmarks run: odd majors build, even majors measure." width="820"></p>

## How releases are numbered

Theseus numbers releases `MAJOR.MINOR.PATCH`, but the fields do not do their usual jobs, because this project ships
one build to one machine rather than a library to the world.

- **The major number is the phase, and whether it is odd or even says which kind.** Odd majors build: `1` was the
  feature set that Part I of the design document specifies, from 2026-10-18. Even majors refine and measure: `2`
  is what daily use made of those features, and the phase in which the long benchmarks run again. `3` is the next phase of
  building.
- **The patch number is a themed release, not a bug-fix dribble.** Each release has a subject, is tagged
  `release-MAJOR.MINOR.PATCH` with its notes in the tag, and is built with the `release` profile. [The status
  page](docs/status.md) names each one's subject.
- **The minor number is unused so far.** Every release to date has been `1.0.N` or `2.0.N`.
- **The version is one number for the whole workspace**, but for the language-server service, which is installed apart and keeps its
  own. The store's format is a separate number: a build refuses a store written by a newer one, and moves an older one forward at
  its first write, for good.
- **Between two releases `main` moves every day.** `theseus health` names the commit a daemon was built from, which says
  more than the version.

## How it works

<p align="center"><img src="docs/assets/readme/a-turn.svg" alt="One turn: you say something; Jev judges what kind of message it is, which model and effort; the context is compiled for this turn with a manifest; the model works with real tools, and each call is first asked whether it can be undone; and all of it is written down before it is attempted." width="820"></p>

- **One agent over one graph.** Every message, tool call, result, task and summary is a node in one store. Personas
  are views of the same agent, and tasks are runs of their own, so nothing is copied between
  agents.
- **A durable kernel under the model.** Every action is written before it is attempted and its result when it
  settles, so a restart resumes and nothing runs twice. The write-ahead log of checksummed frames is the truth, and
  every index is a projection rebuilt from it.
- **Judgment in the loop.** Small typed judgments sit inside the control loop and steer each message, recorded with
  their probabilities and outcomes.
- **Context is compiled, not piled up.** Each prompt is built from the graph for that turn, with a manifest of what
  went in and what was left out.
- **Append-only.** The record only grows: setting right, forgetting and erasing are new records, not edits. What you
  erase is read and recalled no more; its bytes stay in the log on your disk.
- **Linux only, by design.** cgroups, namespaces, seccomp and pidfds, with no portability layer. A command can run
  in a sandbox with no network, no credentials and an empty home.

## The promises it keeps

These hold whatever the model does:

| | Promise | What it means |
|---|---|---|
| 💵 | **Money is a gate.** | Every model call reserves its worst-case cost before it runs. Limits warn you; a runaway stops. |
| 🌐 | **A label you can remove, not a refusal you can't.** | Each thing it reads is asked whether it tries to steer, and whether it shows a secret or something private. What is found is a label on that one thing. An attempt to steer is told to you, and to the model. Nothing is refused for a label, and you can clear it. |
| ⚓ | **The only copy is not overwritten on a model's say-so.** | A plain write, edit or patch to a file whose current contents nothing else holds (an untracked file, one outside a repository, or one with uncommitted changes) is held, whatever the model answers. It needs Jev's answer to act: while Jev is down, the write takes the ordinary route. |
| 🔑 | **Its own keys are replaced on the way out.** | Every value the vault gave Theseus is replaced by its name in each request to a model and each Discord post; what is stored is never rewritten. A value of a secret the daemon no longer holds, or one a size limit cut in two, is not recognised. |
| 📒 | **You can always ask why.** | Every turn, call, approval and dollar goes into a tamper-evident ledger, and `theseus why` reads it back. |
| 🧱 | **A check does not quietly get weaker.** | Raising a speed or spending limit, or touching the gate itself, fails the commit gate without the owner's own word. Every test that is removed or changed is named, for the reviewer to answer for. |

## Where it stands

Theseus is at **version 2.0.0**, runs on Linux, and has one daily user. **[The status page](docs/status.md)** says
what works today, what is still rough and what comes next, and [Proof points](docs/proof.md) says where it loses,
including the places it loses badly.

**About the name.** Plutarch's ship of Theseus was kept afloat by replacing its planks one at a time as they wore
out, until a philosopher could ask whether it was still the same ship. Theseus is built the same way: in small,
reviewed, tested steps, by AI agents working under one person's direction, each step gated and each one recorded.
Its [design document](docs/spec/README.md) is both the specification and the record of every plank replaced.

## Issues, ideas and questions

Theseus has one daily user so far, and we would like to hear from a second.

- **Something broke or surprised you.** Open an issue. Say what you asked for, what you expected and what happened,
  with the output of `theseus --version`. For a turn that went wrong, `theseus why` is the most useful thing you
  can attach; read it for anything private first.
- **An idea, or a question about how something works.** Open an issue for that too. There is no separate forum.
- **What happens to it.** We keep a small number of themed issues, each a checklist of related work labelled with
  the release it is planned for. A report that belongs with one of them is added to that list with a link back to
  yours, so one place shows everything planned for an area.
- **Before a large pull request,** open an issue and say what you have in mind. The project is built in small,
  reviewed, gated steps, and it helps to agree on the shape first.

## Dependencies

Theseus needs two keys and a Linux machine. What is optional adds something, in one particular way, and nothing breaks without it.
What is built in is part of the program: nothing to install and nothing to look after. There is no database server, no vector store
and no container system to run.

Where it says "Measured against", we ran both. What stands after "Instead" is our opinion, not a test of ours.
[How it is laid out, and what happens as it grows](docs/how-it-is-laid-out.md) has a page of its own.

**How it remembers**, all on your own disk

| Role | What it is, and what it does | What we use | Why it is good at this, and what else there is |
|---|---|---|---|
| **Write-ahead log** | A diary that is only ever added to. Every message, tool call, decision and cost goes in here first. One log for every place: there are no separate sessions, so what was said in one is known in all | **A file format of our own** ([byte by byte](docs/how-it-is-laid-out.md#the-log-byte-by-byte)) · built in | An entry is in the file before the next step is taken, and the disk confirms it a moment later. So a crash of Theseus loses nothing, and a power cut at most that moment. Each entry has a checksum, and one that was cut in half is taken off at the next start. [The indexes below can be thrown away and made again from it](docs/spec/02-part1-s0.md); [pictures and files lie beside it](docs/how-it-is-laid-out.md#what-lies-beside-the-log)<br>**Without it:** no memory at all, and nothing to copy elsewhere.<br>**Instead:** letting a database be the truth; then a fault in it costs the data and not only an index. |
| **Exact lookup** | The card catalogue of the log: how does this task stand, show me this conversation, what happened on Tuesday. It says where in the log to look | **redb**, a database in one file (Rust) · built in | It finds one thing among millions at once, reading never waits for writing, and there is no server.<br>**Without it:** the whole log is read to answer anything.<br>**Measured against** [fjall](docs/spec/02-part1-s0.md): redb opens 2 times faster and is 10 to 17 times faster at "the latest of everything". fjall writes 1.7 times faster, but there the disk sets the pace.<br>**Instead:** SQLite, RocksDB. |
| **Search by words** | Like the index at the back of a book, for every word ever said. Good when you know the word: a ticket number, a name | **tantivy**, a search library (Rust) · built in | The best match comes first, because rare words count for more. It is [pure Rust](docs/design/m6-memory.md) and runs in a process of our own.<br>**Without it:** exact words and numbers are hard to find; meaning alone is poor at those.<br>**Instead:** Elasticsearch (a server to look after), the text search of SQLite. |
| **Search by meaning** | Turns a text into a list of numbers; texts that mean nearly the same get nearly the same numbers. Ask for "the load balancer decision" and it finds the talk where nobody used those words | **nomic-embed-text-v1.5**, an open model of 550 MB · optional | It runs on your own processor. On hard questions it [found 22 of 34 notes, and words found 14](docs/benchmarks/omnibus.md). Its numbers still work when they are cut short: a fast look with the short ones, then the best 100 again with the long ones.<br>**Without it:** search goes by words alone, and health says so.<br>**Instead:** OpenAI's or Cohere's service; then all you say is sent to them. |
| **Running that model** | Does the model's arithmetic | **candle**, a library from Hugging Face (Rust) · built in | No Python and no model server.<br>**Without it:** no search by meaning.<br>**Measured against** [tract](docs/benchmarks/omnibus.md): candle is about 1.3 to 1.4 times faster, and 1.6 MB in the program instead of 22.<br>**Instead:** ONNX Runtime, or a server such as Ollama. |
| **Finding the nearest meanings** | Compares your question's numbers with the stored ones. Before each answer it looks at what is recent, often used and important, and at the nearest part of the rest; when you search on purpose it looks at every one | **A scan of our own** · built in | Simple, and fast enough. Reading everything before each message [took up to 1.5 seconds, and a quarter of one is allowed](docs/design/index-hot-cold.md); hence the two ways.<br>**Without it:** no search by meaning.<br>**Instead:** a vector database such as Qdrant, Pinecone or LanceDB; one more system to run. |

**How it thinks and works**

| Role | What it is, and what it does | What we use | Why it is good at this, and what else there is |
|---|---|---|---|
| **Thinking** | Reads, reasons, writes, and decides which tool to use | **Claude**, a service of Anthropic · required | Strong at long work with many tools. It is [called directly](docs/spec/02-part1-s0.md), with no middleman.<br>**Without it:** Theseus starts, and answers nothing but how to add the key.<br>**Instead:** GPT, GLM and others, which you can use beside Claude (optional). |
| **Quick judgment** | The small questions around every message: which model fits it, can this action be undone, does text from outside look wrong | **Jev**, a service of TypeSafe · required | It judges, where a list of words only matches. 300 judgments a day cost under a dollar a month, so it can be asked all the time.<br>**Without it:** as without Claude.<br>**Instead:** asking a large model each time (slow and dear), or fixed rules (blind). |
| **A safe room for commands** | Gives a risky command files and a network of its own and takes its powers away. The system also starts Theseus and watches files for it | **Linux**, with systemd · required | It [uses what the kernel offers](docs/spec/02-part1-s0.md): it starts without root and without anything to install.<br>**Without it:** Theseus does not run.<br>**Instead:** Docker or a virtual machine; heavier, and one more thing to run. |
| **Doing many things at once** | Keeps conversations, tasks, timers and connections going side by side | **tokio** (Rust) · built in | Thousands of things can wait without holding each other up, and most network libraries in Rust expect it.<br>**Without it:** one long task holds up everything else.<br>**Instead:** smol, or plain threads. |
| **Knowing code** | Knows code as a compiler does: where a thing is defined, and who uses it | **Language servers**, one for each language · optional | One takes up to two and a half minutes to warm up and then answers in milliseconds, so it is [a service of the machine](docs/design/language-servers.md) that stays.<br>**Without it:** code is read and searched as text. |
| **Landing finished work** | Puts finished work on a branch | **git**, the program · optional | It is what the repositories are kept with.<br>**Without it:** a repository's history and changes are still read, with code of our own. |
| **Looking into a video** | Takes the sound and a strip of pictures out of it | **ffmpeg**, a program · optional | It reads nearly every format.<br>**Without it:** a recording is still written out; of a video no pictures are seen. |
| **Web page** | Tasks, costs, the log and the Ship in your browser | **axum** (Rust) and **React**, with ECharts and three.js · built in | Theseus serves it itself, so there is no web server to set up.<br>**Without it:** the terminal, and Discord if you have it.<br>**Instead:** nginx and a second program. |
| **Terminal** | The full screen in a terminal | **ratatui** (Rust) · built in | A real app in plain text, also over SSH.<br>**Without it:** typed commands only. |

**How it reaches the world**

| Role | What it is, and what it does | What we use | Why it is good at this, and what else there is |
|---|---|---|---|
| **Reaching your phone** | Messages, buttons for a yes or a no, threads and voice calls | **Discord**, a service; through twilight and songbird (Rust) · optional | It is on every device, and an answer is one press of a button.<br>**Without it:** you talk to Theseus in the terminal and on its web page; its questions are asked there, and its notices are in a conversation called Notices.<br>**Instead:** Slack, Telegram, or an app of our own. |
| **Web search** | Looks things up | **Brave Search**, a service · optional | It has an index of the web of its own, and gives ranked results with their titles and a few lines of text.<br>**Without it:** there is no search; an address you give is still read.<br>**Instead:** Google, Bing, Exa, Tavily. |
| **Ears and voice** | Turns speech into text and text into speech | **Deepgram**, a service · optional | [Both directions with one key](docs/design/m7-surface.md).<br>**Without it:** no voice; a recording is kept, and Theseus says that it can't write it out.<br>**Instead:** Whisper, ElevenLabs. |
| **Keeping keys** | The settings only say where a key is; the key stays in the vault | **1Password**, a service · optional | A key is changed or cut off in one place. Theseus never writes one into the settings. Before something goes to a model or to Discord, keys that came from the vault are taken out of it. But a command that prints a key does put it into the log, and so into the copy elsewhere.<br>**Without it:** keys are in files only you can read, or in the environment.<br>**Instead:** HashiCorp Vault, AWS Secrets Manager. |
| **A copy elsewhere** | A live copy of the log, seconds behind, in your own account | **Amazon S3**, a service · optional | It hardly ever loses anything and costs little. If the machine is lost, Theseus [comes back on another](docs/back-up-and-restore.md).<br>**Without it:** the only copy is on your own disk.<br>**Instead:** another disk, or another cloud. |
| **Mail, calendar, files and code** | Works in your accounts there | **Google** and **GitHub**, services · optional | They are where these things already are.<br>**Without it:** Theseus can't work in those accounts. |
| **Being known to another Theseus** | A pair of keys made at the first start. What it signs shows that it is the same Theseus as before. Two servers whose owners [paired them](docs/design/partners.md) prove themselves with it on the line between them | **aws-lc-rs**, the cryptography of AWS (Rust around C) · built in | It has both kinds of key that are used together: Ed25519, and ML-DSA-87, which still holds if a quantum computer breaks the first.<br>**Without it:** no other server could tell whom it talks to.<br>**Instead:** ring, which the rest of the program uses, has no ML-DSA. |
| **Encrypted connections** | Carries everything that goes to a service | **reqwest** and **rustls** (Rust) · built in | Both are in the program, so there is no OpenSSL to install.<br>**Without it:** no service is reached.<br>**Instead:** OpenSSL. |

To build it you also need Rust, a C compiler, `cmake` and Node. A finished build runs without them.

## Set it up

On Linux with systemd (WSL2 included). Two things only you can get. Get them while it builds:

<!-- the needs of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Claude** | the model that thinks and answers | <https://platform.claude.com/keys/api-keys>: make an account, buy credit under Billing, then press Create key | A card and prepaid credit. Roughly $2 to $60 a month for 40 messages a day, by the models it uses, and more when it works with tools |
| **Jev** | the judge that picks a model for each message and checks whether an action can be undone, from TypeSafe | <https://console.typesafe.ai/keys>: sign in, add credit under Settings, Billing, then make a key | A card and prepaid credit; there is no free amount. Less than $1 a month for 300 judgments a day |
<!-- its end -->

Worth adding, now or later; `theseus init` offers both:

<!-- the additions of crates/theseus-protocol/src/setup.rs: a test writes it -->
| | What it is | Where, and what to do there | What it asks and costs |
|---|---|---|---|
| **Web search** | so that it can look things up, with Brave | <https://api-dashboard.search.brave.com/app/keys>: make an account, take the Search plan, then press Add API Key | A card. The first 1,000 searches each month are free, the next 1,000 cost $5 |
| **Discord** | where you talk to it from anywhere, and where it tells you what it did | <https://discord.com/developers/applications?new_application=true>: give your bot a name and press Create; on its Bot page turn on Message Content Intent and save, then press Reset Token and copy the token | A Discord account. No payment is asked for |
<!-- its end -->

**You already have an agent?** Say this to it:

> Set up Theseus on this machine for me: https://github.com/zeroaltitude/theseus

It follows [docs/agent-setup.md](docs/agent-setup.md): it does the steps and asks you for two things in your own terminal,
your password once, for a compiler, and the two above. It is told which of them are there, never a key.

**Yourself**, it is a few commands from a checkout:

```bash
git clone https://github.com/zeroaltitude/theseus && cd theseus
scripts/setup.sh --plan           # what this machine lacks, and what it would do; it changes nothing
scripts/setup.sh --apply ID       # Rust and Node for you alone, the build, the programs: 20 to 30 minutes, in the background
scripts/setup.sh --wait           # wait for its end, and hear how it ended
~/.local/bin/theseus init         # asks for the two, tries each, offers the rest, and starts it
```

It is safe to run again, and after a `git pull` it installs what changed. Keys can also stay in
[1Password](https://1password.com/). [docs/setup.md](docs/setup.md) walks through each step.

Then talk to it: `theseus ask "Hello! What can you do?"`, `theseus tui`, or the cockpit at
<http://127.0.0.1:7433/>.

- **The service, day to day:** `scripts/user-service.sh status`, `logs` and `restart`
  ([docs/user-service.md](docs/user-service.md)).
- **Change a key:** `theseus init --keys`, then `systemctl --user restart theseusd`. `theseusd example-bindings` prints the format of the file that says where on Discord
  it answers.
- **Learn the command line:** `theseus --help`. A good first look at a session is `theseus watch`.

## Documentation

- **[docs/README.md](docs/README.md)**: where to start, and what each document is for.
- **[Proof points](docs/proof.md)**: the measurements behind this page, with their dates, and where Theseus loses.
- **[The features](docs/features/README.md)**: one page each, with how it is built, what is rough, and what is
  coming.
- **[The killer features](docs/design/killer-features.md)**: the short pitch for each, and where it stands.
- **[Status and roadmap](docs/status.md)**: what works today and what comes next.
- **[Benchmarks](docs/benchmarks/omnibus.md)**: every run, its numbers, and what it changed.
- **[The Ship of Theseus](docs/spec/README.md)**: the design document, in chapters: specification, plan and the
  as-built record.
- **[Technical overview](docs/technical-overview.md)**: the store, the kernel, the tool loop, the protocol and the
  command line, with a command to see each part work.
- **[Design documents](docs/design/)** and **[research](docs/research/)**: how each part was designed, and what it
  was measured against.
- **[CONTRIBUTING.md](CONTRIBUTING.md)**: how to send a fix or report a fault, and what is taken and what is not.
- **[AGENTS.md](AGENTS.md)**: the guide an AI agent reads before it changes this repository, and
  **[the working agreement](docs/working-agreement.md)**: how the work is tracked, reviewed, landed and installed.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you,
as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
