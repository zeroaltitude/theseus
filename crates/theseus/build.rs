//! The commit this program is built from, as `THESEUS_COMMIT` (the same script as `theseusd`'s): with
//! `THESEUS_CLI_STAMP` set the CLI prints it and exits, so a test that spawns the CLI can tell a stale copy from a
//! current one (issue 28). Nothing a person sees changes: no flag, no verb, no `--version` word.
//! What it is: `build_stamp.rs`.

include!("../build_stamp.rs");

fn main() {
    let commit = commit();
    // A file in `OUT_DIR` and not `rustc-env`: an environment value is part of every target's build, so the
    // library would recompile at each commit as the program does; a file only the program includes does not.
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(Path::new(&out).join("commit"), commit).expect("writing the commit");
}
