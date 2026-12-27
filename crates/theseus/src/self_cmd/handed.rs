//! `theseus self hand-in FILE|-` and `theseus self handed` (build 307): a builder's finished branch, put before the owner.

use anyhow::{Context as _, Result};
use theseus_client::Conn;
use theseus_protocol::handed::{
    HandedView, SelfHandInParams, SelfHandInResult, SelfHandedParams, SelfHandedResult,
};
use theseus_protocol::method;

use crate::cmd::output;

/// The file's words, or why it is not one.
pub(crate) fn read(text: &str) -> Result<SelfHandInParams> {
    serde_json::from_str(text).context("the file is not one that hands a branch in")
}

pub async fn hand_in(conn: &mut Conn, json: bool, file: &str) -> Result<()> {
    let text = match file {
        "-" => std::io::read_to_string(std::io::stdin())?,
        f => std::fs::read_to_string(f).with_context(|| format!("{f} could not be read"))?,
    };
    let p = SelfHandInParams {
        from_job: theseus_client::client::job_session(),
        ..read(&text)?
    };
    let v = conn
        .request(method::SELF_HAND_IN, serde_json::to_value(&p)?)
        .await?;
    output(json, v, |r: SelfHandInResult| {
        println!("{}", r.words);
        Ok(())
    })
}

pub async fn list(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn
        .request(
            method::SELF_HANDED,
            serde_json::to_value(SelfHandedParams::default())?,
        )
        .await?;
    output(json, v, |r: SelfHandedResult| {
        for l in lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

pub(crate) fn lines(r: &SelfHandedResult) -> Vec<String> {
    if r.handed.is_empty() {
        return vec!["No branch was handed in.".into()];
    }
    let line = |h: &HandedView| {
        // plain cut: a commit's first digits
        let commit: String = h.commit.chars().take(12).collect();
        format!(
            "{} at {commit} ({}): {}; {}",
            h.name, h.by, h.title, h.words
        )
    };
    r.handed.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_a_word_too_many_is_refused_and_a_list_says_how_each_stands() {
        let whole = r#"{"name": "reef", "commit": "a", "title": "Trim", "what": "w", "tests": "t", "review": "r", "report": "p"}"#;
        assert_eq!(read(whole).unwrap().name, "reef");
        assert!(read(&whole.replace("\"name\"", "\"nome\"")).is_err());
        assert_eq!(
            lines(&SelfHandedResult::default()),
            ["No branch was handed in."]
        );
        let h = HandedView {
            name: "reef".into(),
            commit: "a".repeat(40),
            title: "Trim".into(),
            by: "agent:claude".into(),
            at_ms: 1,
            state: "waits".into(),
            words: "its card waits for the owner".into(),
        };
        let said = lines(&SelfHandedResult { handed: vec![h] });
        assert_eq!(
            said,
            ["reef at aaaaaaaaaaaa (agent:claude): Trim; its card waits for the owner"]
        );
    }
}
