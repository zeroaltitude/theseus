# STATS

The size of Theseus's code and of what it builds. Written by `scripts/stats.py`; do not edit it by hand.

Counted at the merge of fabdbb04 into 4a0abb9b, over every file git tracks:

- **Code**: a line that is not blank and not only comment (code with a comment after it is code). **Test code**: a file in a directory, or with a name (before its first dot), that is `test`, `tests`, `fixtures`, `benches`, `test_…`, `tests_…`, `…_test` or `…_tests`; files named `*.test.*`; and Rust's `#[cfg(test)] mod … { … }` blocks.
- **Comments**: `//`, `///`, `//!` and `/* … */` (nested, in Rust) in Rust, TypeScript, JavaScript, C and CSS; in Python, comment tokens and triple-quoted strings that begin a statement (read with Python's own tokenizer); in shell, a `#` that begins a word outside quotes. A marker inside a string literal is not a comment.
- **Not counted**: blank lines, and files that are not code (Markdown, TOML, JSON, data). `vendor/` is third-party and kept out of the total.

## Lines

| Where | Code | Test code | Comments |
|---|---:|---:|---:|
| bench/ | 68,934 | 58,761 | 16,608 |
| cockpit/ | 53,072 | 18,912 | 23,666 |
| crates/ (in no crate) | 125 | 62 | 168 |
| crates/theseus | 39,354 | 32,613 | 8,567 |
| crates/theseus-aws | 3,179 | 2,303 | 549 |
| crates/theseus-aws-catalog | 5,996 | 1,394 | 644 |
| crates/theseus-aws-guard | 2,861 | 1,522 | 323 |
| crates/theseus-core | 352,886 | 395,986 | 119,020 |
| crates/theseus-discord | 42,585 | 57,173 | 13,912 |
| crates/theseus-exam | 5,409 | 3,236 | 1,248 |
| crates/theseus-files | 2,377 | 682 | 297 |
| crates/theseus-follow | 657 | 875 | 283 |
| crates/theseus-google | 3,700 | 903 | 342 |
| crates/theseus-index | 12,447 | 6,585 | 3,036 |
| crates/theseus-judge | 14,147 | 13,617 | 5,177 |
| crates/theseus-kernel | 15,789 | 16,705 | 6,654 |
| crates/theseus-lsp | 4,198 | 1,932 | 956 |
| crates/theseus-lspd | 7,875 | 4,318 | 1,194 |
| crates/theseus-mcp | 6,375 | 2,998 | 1,175 |
| crates/theseus-memory | 729 | 806 | 380 |
| crates/theseus-ontology | 3,618 | 4,160 | 960 |
| crates/theseus-protocol | 25,734 | 10,144 | 9,808 |
| crates/theseus-root-install | 844 | 640 | 179 |
| crates/theseus-sandbox | 2,891 | 3,616 | 1,645 |
| crates/theseus-sim | 19,427 | 3,991 | 4,154 |
| crates/theseus-store | 5,844 | 6,054 | 2,700 |
| crates/theseus-tools | 8,858 | 6,967 | 2,045 |
| crates/theseus-tui | 15,316 | 14,762 | 3,578 |
| crates/theseus-voice | 6,144 | 6,651 | 2,023 |
| crates/theseusd | 9,356 | 38,183 | 6,670 |
| deploy/ | 34 | 0 | 7 |
| infra/ | 554 | 1,432 | 193 |
| scripts/ | 10,737 | 9,606 | 3,840 |
| **Total** | **752,052** | **727,589** | **242,001** |
| vendor/ (third-party, not in the total) | 12,719 | 1,166 | 3,154 |

## Build sizes

### What each crate builds

From the `release` build of ca7bffe7 (an optimised build; a library's newest `.rlib` when the build directory holds several). An `.rlib` carries metadata and code for link-time optimisation, so it is far larger than what its crate adds to an executable: `scripts/size-breakdown.py` gives that.

| Crate | Library (.rlib) | Executables |
|---|---:|---|
| crates/theseus | 7.46 MB | theseus 12.82 MB |
| crates/theseus-aws | 1.75 MB |  |
| crates/theseus-aws-catalog | 8.26 MB |  |
| crates/theseus-aws-guard | 4.68 MB |  |
| crates/theseus-core | 384.68 MB |  |
| crates/theseus-discord | 57.35 MB |  |
| crates/theseus-exam | not built |  |
| crates/theseus-files | 3.63 MB |  |
| crates/theseus-follow | 0.26 MB |  |
| crates/theseus-google | 1.53 MB |  |
| crates/theseus-index | 9.46 MB | theseus-index 7.65 MB |
| crates/theseus-judge | 35.52 MB |  |
| crates/theseus-kernel | 14.44 MB |  |
| crates/theseus-lsp | 6.67 MB |  |
| crates/theseus-lspd | 7.96 MB | theseus-lspd 4.36 MB |
| crates/theseus-mcp | 6.59 MB |  |
| crates/theseus-memory | 1.05 MB |  |
| crates/theseus-ontology | 4.31 MB |  |
| crates/theseus-protocol | 84.31 MB |  |
| crates/theseus-root-install | not built |  |
| crates/theseus-sandbox | 2.61 MB |  |
| crates/theseus-sim | 5.06 MB | theseus-sim 50.05 MB |
| crates/theseus-store | 5.12 MB |  |
| crates/theseus-tools | 8.57 MB |  |
| crates/theseus-tui | — | theseus-tui 5.76 MB |
| crates/theseus-voice | 5.35 MB |  |
| crates/theseusd | — | theseusd 93.53 MB |

### Executables that are installed and run

| Executable | Size | Installed from |
|---|---:|---|
| theseus | 11.53 MB | 9840525d |
| theseus-index | 7.64 MB | 9840525d |
| theseus-tui | 5.27 MB | 9840525d |
| theseusd | 79.54 MB | 9840525d |
| theseus-root-install | 0.36 MB | an unrecorded commit |
| **Total** | **104.34 MB** | |
