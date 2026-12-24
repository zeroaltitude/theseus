//! A program the setup installs after a yes, read over TLS and held against the sum its maker publishes beside it
//! (issue 160). Nothing that fails the sum is ever given back.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

/// The bytes at `url`, when `<url>.sha256` says so.
pub async fn checked(url: &str) -> Result<Vec<u8>> {
    let http = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .build()?;
    let get = |u: String| {
        let http = http.clone();
        async move {
            let r = http.get(&u).send().await?.error_for_status()?;
            anyhow::Ok(r.bytes().await?.to_vec())
        }
    };
    let sum = get(format!("{url}.sha256"))
        .await
        .with_context(|| format!("reading the sum of {url}"))?;
    let bytes = get(url.to_string())
        .await
        .with_context(|| format!("reading {url}"))?;
    match sums_match(&String::from_utf8_lossy(&sum), &bytes) {
        true => Ok(bytes),
        false => bail!("{url} is not what its published sum says: nothing of it was used"),
    }
}

/// Whether `bytes` are what `sum`, a `sha256sum` line, names.
fn sums_match(sum: &str, bytes: &[u8]) -> bool {
    let want = sum.split_whitespace().next().unwrap_or("");
    want.len() == 64 && want.eq_ignore_ascii_case(&hex::encode(Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use super::sums_match;

    #[test]
    fn only_the_bytes_the_sum_names_pass() {
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad *./abc";
        assert!(sums_match(sum, b"abc"));
        assert!(!sums_match(sum, b"abd"));
        assert!(!sums_match("", b"abc") && !sums_match("ba7816bf", b"abc"));
    }
}
