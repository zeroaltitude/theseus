# STATS

The size of Theseus's code and of what it builds. Written by `scripts/stats.py`; do not edit it by hand.

Counted at the merge of cad7d04f into 54343afc, over every file git tracks:

- **Code**: a line that is not blank and not only comment (code with a comment after it is code). **Test code**: a file in a directory, or with a name (before its first dot), that is `test`, `tests`, `fixtures`, `benches`, `test_…`, `tests_…`, `…_test` or `…_tests`; files named `*.test.*`; and Rust's `#[cfg(test)] mod … { … }` blocks.
- **Comments**: `//`, `///`, `//!` and `/* … */` (nested, in Rust) in Rust, TypeScript, JavaScript, C and CSS; in Python, comment tokens and triple-quoted strings that begin a statement (read with Python's own tokenizer); in shell, a `#` that begins a word outside quotes. A marker inside a string literal is not a comment.
- **Not counted**: blank lines, and files that are not code (Markdown, TOML, JSON, data). `vendor/` is third-party and kept out of the total.

## Lines

| Where | Code | Test code | Comments |
|---|---:|---:|---:|
| bench/ | 68,934 | 58,761 | 16,608 |
| cockpit/ | 53,061 | 18,892 | 23,647 |
| crates/ (in no crate) | 125 | 62 | 168 |
| crates/theseus | 39,290 | 32,543 | 8,552 |
| crates/theseus-aws | 3,179 | 2,303 | 549 |
| crates/theseus-aws-catalog | 5,996 | 1,394 | 644 |
| crates/theseus-aws-guard | 2,861 | 1,522 | 323 |
| crates/theseus-core | 345,786 | 389,334 | 117,489 |
| crates/theseus-discord | 41,126 | 54,908 | 13,487 |
| crates/theseus-exam | 5,409 | 3,236 | 1,248 |
| crates/theseus-files | 2,377 | 682 | 297 |
| crates/theseus-follow | 657 | 875 | 283 |
| crates/theseus-google | 3,700 | 903 | 342 |
| crates/theseus-index | 12,447 | 6,578 | 3,028 |
| crates/theseus-judge | 14,141 | 13,617 | 5,176 |
| crates/theseus-kernel | 15,460 | 16,369 | 6,560 |
| crates/theseus-lsp | 4,198 | 1,919 | 955 |
| crates/theseus-lspd | 7,875 | 4,318 | 1,194 |
| crates/theseus-mcp | 6,375 | 2,998 | 1,175 |
| crates/theseus-memory | 729 | 806 | 380 |
| crates/theseus-ontology | 3,618 | 4,160 | 960 |
| crates/theseus-protocol | 25,656 | 10,102 | 9,786 |
| crates/theseus-root-install | 844 | 640 | 179 |
| crates/theseus-sandbox | 2,891 | 3,616 | 1,645 |
| crates/theseus-sim | 19,424 | 3,991 | 4,152 |
| crates/theseus-store | 5,844 | 6,054 | 2,700 |
| crates/theseus-tools | 8,785 | 6,931 | 2,032 |
| crates/theseus-tui | 15,289 | 14,727 | 3,574 |
| crates/theseus-voice | 6,144 | 6,651 | 2,023 |
| crates/theseusd | 9,356 | 37,937 | 6,630 |
| deploy/ | 34 | 0 | 7 |
| infra/ | 554 | 1,432 | 193 |
| scripts/ | 10,428 | 9,472 | 3,748 |
| **Total** | **742,593** | **717,733** | **239,734** |
| vendor/ (third-party, not in the total) | 12,719 | 1,166 | 3,154 |

## Build sizes

### What each crate builds

From the `release` build of 060dbfcd (an optimised build; a library's newest `.rlib` when the build directory holds several). An `.rlib` carries metadata and code for link-time optimisation, so it is far larger than what its crate adds to an executable: `scripts/size-breakdown.py` gives that.

| Crate | Library (.rlib) | Executables |
|---|---:|---|
| crates/theseus | 6.67 MB | theseus 11.41 MB |
| crates/theseus-aws | 1.75 MB |  |
| crates/theseus-aws-catalog | 8.26 MB |  |
| crates/theseus-aws-guard | 4.68 MB |  |
| crates/theseus-core | 290.19 MB |  |
| crates/theseus-discord | 71.13 MB |  |
| crates/theseus-exam | not built |  |
| crates/theseus-files | 3.62 MB |  |
| crates/theseus-follow | 0.26 MB |  |
| crates/theseus-google | 1.53 MB |  |
| crates/theseus-index | 9.46 MB | theseus-index 7.64 MB |
| crates/theseus-judge | 24.66 MB |  |
| crates/theseus-kernel | 13.19 MB |  |
| crates/theseus-lsp | 5.06 MB |  |
| crates/theseus-mcp | 6.54 MB |  |
| crates/theseus-memory | 1.05 MB |  |
| crates/theseus-ontology | 4.31 MB |  |
| crates/theseus-protocol | 74.57 MB |  |
| crates/theseus-root-install | 0.22 MB | theseus-root-install 0.36 MB |
| crates/theseus-sandbox | 2.61 MB |  |
| crates/theseus-sim | 4.97 MB | theseus-sim 41.27 MB |
| crates/theseus-store | 5.11 MB |  |
| crates/theseus-tools | 6.31 MB |  |
| crates/theseus-tui | — | theseus-tui 5.07 MB |
| crates/theseus-voice | 5.35 MB |  |
| crates/theseusd | — | theseusd 84.44 MB |

### Executables that are installed and run

| Executable | Size | Installed from |
|---|---:|---|
| theseus | 11.53 MB | 9840525d |
| theseus-index | 7.64 MB | 9840525d |
| theseus-tui | 5.27 MB | 9840525d |
| theseusd | 79.54 MB | 9840525d |
| theseus-root-install | 0.36 MB | an unrecorded commit |
| **Total** | **104.34 MB** | |
