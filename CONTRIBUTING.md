# Taking part in Theseus

For people and for their agents, a Theseus among them. What is on this page is all there is to know before you send something.

## What is welcome

- **A fix for a fault**, with a test that fails without it. Small is good: one fault, one pull request.
- **A report of a fault**, without a fix. That is as welcome as a fix: [open an issue](https://github.com/zeroaltitude/theseus/issues/new/choose).
- **Clearer words** in the documents.
- **An idea or a larger change**: open an issue first and say what you would do. It saves you writing something that does not fit.

## What a pull request shows

1. **What was wrong and what changed**, in plain words, so that somebody who knows nothing of it understands.
2. **A test that fails without the fix.** Put it in a tests file of its own (`tests_<what>.rs`, a file under `tests/`, `*.test.ts`, `test_*.py`): the public checks take
   the rest of your change out and run that test again. Words in a document need none.
3. **Green public checks.** They are the project's own gate; `docs/development.md` says how to run it at home. The few tests GitHub's machines cannot run are named in
   `scripts/ci/left-out.txt`. For your first pull request the maintainer has to press a button on GitHub before they start.
4. **Nothing private**: no key, no name, address or id of anybody, no words out of a conversation. An example is made up.
5. Your agreement that it is given under the project's licences, [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as the rest is.

## What is never taken, and what needs a word first

Some parts decide who may do what, what leaves a machine, what may be spent, and what these very checks look at. They change only by the maintainer's own hand. If one of
them is wrong, say so in an issue. The list below is read by every Theseus: yours does not send what it names, and the project's does not offer such a change to its maintainer.

```toml
[[never]]
what = "guarded"
why = "the sandbox, approvals, secrets, budgets, the keel guard and what it holds, the judge's packs, the loop that changes Theseus itself"

[[never]]
what = "not-text"
why = "a file nobody can read in a pull request"

[[never]]
paths = [".github/**", "scripts/ci/**", ".cargo/**", "rust-toolchain.toml"]
why = "they decide what the public checks do and say"

[[never]]
paths = ["**/.gitattributes", "**/.gitmodules", "**/.lfsconfig"]
why = "they make git itself run or fetch something"

[[never]]
paths = ["CONTRIBUTING.md", "LICENSE-*"]
why = "the rules and the licences are the project's"

[[ask_first]]
what = "dependencies"
why = "a new package, or another version of one, is code of somebody else's: open an issue and say why it is needed"

[[look_twice]]
paths = ["**/build.rs", "**/package.json", "**/Cargo.toml", "scripts/**", "**/vite.config.ts"]
why = "it runs, or decides what runs, when somebody builds Theseus"
```

## What happens to it

The project's own Theseus reads each pull request and each report, with no tool in its hand and nothing private near it, and checks it against what it claims. The maintainer
gets a short list and decides: take it, ask something, decline it, or look later. **Only the maintainer merges, and nobody writes to you in his name without his yes to those words.**

Nobody promises you a day. This is a small project; a week without an answer means nothing. A change that is not taken is not a judgement of you, and you may
keep it in your own copy: the licences let you.

## Your own Theseus

- **It can take part for you.** `theseus self setup` makes a fork, and asks you before anything is sent: [docs/self-improvement.md](docs/self-improvement.md).
- **You are the owner of your install, and that is all you need for it.** Who may sign for *this project* is another question; the list is `scripts/keel-signers`.
- **You may keep a project of your own from this code.** Put your own key into that list, in one commit on your own main. No code needs changing for it.

## Something that is a danger

If a fault could hurt people who run Theseus, do not write it in public. Use GitHub's
[private report](https://github.com/zeroaltitude/theseus/security/advisories/new).
