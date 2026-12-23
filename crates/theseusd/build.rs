//! The commit this binary is built from (theseus-9o5n), as `THESEUS_COMMIT`:
//! a constant in the binary, so a start computes nothing to name its build.
//! What it is: `build_stamp.rs`.

include!("../build_stamp.rs");

fn main() {
    println!("cargo:rustc-env=THESEUS_COMMIT={}", commit());
}
