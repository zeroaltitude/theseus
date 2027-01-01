//! `lsp.diagnostics` of a file its server cannot be given (another checkout's, not the same as the served one): the
//! call is answered, saying the errors are not known and why, rather than failed. A file that is not there still fails.

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;

use crate::tests_lsp_edits::{rig, Rig};

/// `served/` and `mine/`, another checkout of it: `b` was edited there, `e` is only there, `gone` is only served.
fn mirrored() -> Rig {
    rig(vec![], FakeConfig::default(), |cfg, w| {
        for (file, text) in [
            ("served/b.fake", "use total here\n"),
            ("served/gone.fake", "use total\n"),
            ("mine/b.fake", "use total there\n"),
            ("mine/e.fake", "only here\n"),
        ] {
            let file = w.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [\"fake\"]\nroot = \"{w}/served\"\n\
             connect = \"{run}\"\nmirrors = [\"{w}/mine\"]\n",
            run = crate::tests_lsp::address(w, "a").display(),
            w = w.display()
        ))
        .unwrap();
    })
}

async fn diagnostics(r: &Rig, path: &std::path::Path) -> Result<(String, Value), String> {
    let tool = r
        .core
        .tools
        .registry
        .get("lsp.diagnostics")
        .unwrap()
        .clone();
    let input = json!({"path": path});
    tool.plan(&input, &r.core.tools.ctx)?;
    tool.run_async(&input, &r.core.tools.ctx)
        .await
        .map(|(o, _)| (o.text, o.meta))
        .map_err(|f| f.message)
}

#[tokio::test]
async fn a_file_the_server_cannot_be_given_is_answered_as_not_known() {
    let r = mirrored();
    let mine = r.work.join("mine");
    for f in ["b.fake", "e.fake"] {
        let path = mine.join(f);
        let got = diagnostics(&r, &path).await;
        assert!(got.is_ok(), "{f}: {got:?}");
        let (text, meta) = got.unwrap();
        assert!(
            text.starts_with(&format!("{}: errors not known", path.display()))
                && text.contains("is not the same file as in")
                && !text.contains("no errors"),
            "{text}"
        );
        assert_eq!(meta["unanswered"], true, "{meta}");
        assert_eq!(meta["files"], json!([]), "{meta}");
    }
    let gone = diagnostics(&r, &mine.join("gone.fake")).await;
    assert!(gone.is_err(), "{gone:?}");
}
