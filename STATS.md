# STATS

The size of Theseus's code and of what it builds. Written by `scripts/stats.py`; do not edit it by hand.

Counted at the merge of 3686be34 into c82a4875, over every file git tracks:

- **Code**: a line that is not blank and not only comment (code with a comment after it is code). **Test code**: a file in a directory, or with a name (before its first dot), that is `test`, `tests`, `fixtures`, `benches`, `test_…`, `tests_…`, `…_test` or `…_tests`; files named `*.test.*`; and Rust's `#[cfg(test)] mod … { … }` blocks.
- **Comments**: `//`, `///`, `//!` and `/* … */` (nested, in Rust) in Rust, TypeScript, JavaScript, C and CSS; in Python, comment tokens and triple-quoted strings that begin a statement (read with Python's own tokenizer); in shell, a `#` that begins a word outside quotes. A marker inside a string literal is not a comment.
- **Not counted**: blank lines, and files that are not code (Markdown, TOML, JSON, data). `vendor/` is third-party and kept out of the total.

## Lines

| Where | Code | Test code | Comments |
|---|---:|---:|---:|
| bench/ | 67,992 | 58,000 | 16,443 |
| cockpit/ | 52,868 | 19,287 | 23,077 |
| crates/ (in no crate) | 125 | 62 | 168 |
| crates/theseus | 38,143 | 31,676 | 8,323 |
| crates/theseus-aws | 3,179 | 2,303 | 549 |
| crates/theseus-aws-catalog | 5,996 | 1,394 | 644 |
| crates/theseus-aws-guard | 2,861 | 1,522 | 323 |
| crates/theseus-core | 311,786 | 355,867 | 105,387 |
| crates/theseus-discord | 44,565 | 58,601 | 14,340 |
| crates/theseus-exam | 5,349 | 3,136 | 1,182 |
| crates/theseus-files | 2,377 | 682 | 297 |
| crates/theseus-follow | 657 | 875 | 283 |
| crates/theseus-google | 3,700 | 903 | 342 |
| crates/theseus-index | 12,447 | 6,585 | 3,036 |
| crates/theseus-judge | 14,288 | 13,872 | 5,253 |
| crates/theseus-kernel | 16,225 | 17,084 | 6,850 |
| crates/theseus-lsp | 4,197 | 1,932 | 956 |
| crates/theseus-lspd | 7,875 | 4,318 | 1,194 |
| crates/theseus-mcp | 6,375 | 2,998 | 1,175 |
| crates/theseus-memory | 729 | 806 | 380 |
| crates/theseus-ontology | 3,618 | 4,160 | 960 |
| crates/theseus-protocol | 25,328 | 10,639 | 9,575 |
| crates/theseus-root-install | 844 | 640 | 179 |
| crates/theseus-sandbox | 2,902 | 3,616 | 1,648 |
| crates/theseus-sim | 19,673 | 4,026 | 4,195 |
| crates/theseus-store | 5,858 | 6,125 | 2,733 |
| crates/theseus-tools | 8,890 | 7,011 | 2,047 |
| crates/theseus-tui | 14,910 | 14,351 | 3,487 |
| crates/theseus-voice | 6,138 | 6,651 | 2,021 |
| crates/theseusd | 7,344 | 37,660 | 6,463 |
| deploy/ | 34 | 0 | 7 |
| infra/ | 554 | 1,432 | 193 |
| scripts/ | 10,773 | 9,667 | 3,851 |
| **Total** | **708,600** | **687,881** | **227,561** |
| vendor/ (third-party, not in the total) | 12,719 | 1,166 | 3,154 |

## Build sizes

### What each crate builds

From the `release` build of 19ccffe9 (an optimised build; a library's newest `.rlib` when the build directory holds several). An `.rlib` carries metadata and code for link-time optimisation, so it is far larger than what its crate adds to an executable: `scripts/size-breakdown.py` gives that.

| Crate | Library (.rlib) | Executables |
|---|---:|---|
| crates/theseus | 7.46 MB | theseus 12.87 MB |
| crates/theseus-aws | 1.75 MB |  |
| crates/theseus-aws-catalog | 8.26 MB |  |
| crates/theseus-aws-guard | 4.68 MB |  |
| crates/theseus-core | 387.56 MB |  |
| crates/theseus-discord | 57.36 MB |  |
| crates/theseus-exam | not built |  |
| crates/theseus-files | 3.63 MB |  |
| crates/theseus-follow | 0.26 MB |  |
| crates/theseus-google | 1.53 MB |  |
| crates/theseus-index | 9.46 MB | theseus-index 7.65 MB |
| crates/theseus-judge | 35.52 MB |  |
| crates/theseus-kernel | 14.45 MB |  |
| crates/theseus-lsp | 6.67 MB |  |
| crates/theseus-lspd | 7.96 MB | theseus-lspd 4.36 MB |
| crates/theseus-mcp | 6.59 MB |  |
| crates/theseus-memory | 1.05 MB |  |
| crates/theseus-ontology | 4.31 MB |  |
| crates/theseus-protocol | 84.66 MB |  |
| crates/theseus-root-install | not built |  |
| crates/theseus-sandbox | 2.61 MB |  |
| crates/theseus-sim | 5.06 MB | theseus-sim 50.34 MB |
| crates/theseus-store | 5.12 MB |  |
| crates/theseus-tools | 8.58 MB |  |
| crates/theseus-tui | — | theseus-tui 5.76 MB |
| crates/theseus-voice | 5.35 MB |  |
| crates/theseusd | — | theseusd 93.85 MB |

### Executables that are installed and run

| Executable | Size | Installed from |
|---|---:|---|
| theseus | 11.53 MB | 9840525d |
| theseus-index | 7.64 MB | 9840525d |
| theseus-tui | 5.27 MB | 9840525d |
| theseusd | 79.54 MB | 9840525d |
| theseus-root-install | 0.36 MB | an unrecorded commit |
| **Total** | **104.34 MB** | |
