//! The hub takes over from itself in place (issue 161): its program's file replaced, it goes on as the new one in the same
//! process, on the same socket, once it holds no server; a new program that is no use is not taken.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::Value;
use theseus_lsp::broker::{hub_request, HubAsk, HUB_SERVE, HUB_STATUS};

const LSPD: &str = env!("CARGO_BIN_EXE_theseus-lspd");

struct Hub {
    dir: tempfile::TempDir,
    child: Child,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Hub {
    /// One that looks every second, and starts its brokers itself. Its one language's server is `server`.
    fn start(server: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("projects/one")).unwrap();
        std::fs::copy(LSPD, d.join("theseus-lspd")).unwrap();
        let text = format!(
            "socket = \"{d}/run/hub.sock\"\nserves = [\"{d}/projects\"]\nmemory_budget_mib = 100\nidle_secs = 2\n\
             look_secs = 1\nlaunch = \"direct\"\n[languages.fake]\ncommand = [\"{server}\"]\nmemory_max_mib = 50\n\
             extensions = [\"fake\"]\n",
            d = d.display()
        );
        std::fs::write(d.join("hub.toml"), text).unwrap();
        let child = Command::new(d.join("theseus-lspd"))
            .args(["--hub", "--config"])
            .arg(d.join("hub.toml"))
            .env("HOME", d)
            .stdin(Stdio::null())
            .stderr(std::fs::File::create(d.join("log")).unwrap())
            .spawn()
            .unwrap();
        Self { dir, child }
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.at("log")).unwrap()
    }

    /// The program its process runs now, and the file at its place.
    fn runs(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        let ino = |p: &Path| std::fs::metadata(p).ok().map(|m| m.ino());
        ino(Path::new(&format!("/proc/{}/exe", self.child.id()))) == ino(&self.at("theseus-lspd"))
    }

    /// Another file in its program's place, as an update puts one there.
    fn replace(&self, bytes: &[u8]) {
        use std::os::unix::fs::PermissionsExt;
        let new = self.at("new");
        std::fs::write(&new, bytes).unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&new, self.at("theseus-lspd")).unwrap();
    }

    async fn asked(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, (i64, String)>, String> {
        hub_request(
            &self.at("run/hub.sock"),
            method,
            params,
            Duration::from_secs(20),
        )
        .await
    }

    /// Until `is`, for half a minute, asking the hub how it is all the while: it always answers.
    async fn until(&self, what: &str, is: impl Fn(&Self) -> bool) {
        for _ in 0..600 {
            if is(self) {
                return;
            }
            let got = self.asked(HUB_STATUS, Value::Null).await;
            assert!(matches!(got, Ok(Ok(_))), "{what}: {got:?}\n{}", self.log());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("not in half a minute: {what}\n{}", self.log());
    }

    async fn up(&self) {
        for _ in 0..600 {
            if self.asked(HUB_STATUS, Value::Null).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no hub: {}", self.log());
    }
}

#[tokio::test]
async fn a_new_program_takes_over_in_place_and_every_question_is_answered() {
    let mut h = Hub::start("/nowhere/server");
    h.up().await;
    assert!(h.runs());
    h.replace(&std::fs::read(LSPD).unwrap());
    h.until("the new program", Hub::runs).await;
    assert!(h.child.try_wait().unwrap().is_none(), "the same process");
    // It is a hub like the first: it starts, refuses and says.
    let ask = HubAsk {
        language: "fake".into(),
        root: h.at("projects/one"),
    };
    let got = h.asked(HUB_SERVE, serde_json::json!(ask)).await.unwrap();
    assert!(got.unwrap_err().1.contains("did not start"), "{}", h.log());
    // And so again: the socket is handed on each time.
    h.replace(&std::fs::read(LSPD).unwrap());
    h.until("the third program", Hub::runs).await;
}

#[tokio::test]
async fn a_new_program_that_is_no_use_is_said_once_and_not_taken() {
    let h = Hub::start("/nowhere/server");
    h.up().await;
    h.replace(b"#!/bin/sh\nexit 3\n");
    h.until("its word on it", |h| h.log().contains("is not used"))
        .await;
    assert!(!h.runs());
    // Another that is no use, once it is said, was a later look: the first was not tried again.
    h.replace(b"#!/bin/sh\nexit 4\n");
    h.until("its word on the second", |h| {
        h.log().contains("exit status: 4")
    })
    .await;
    let said = h.log();
    let of = |n: &str| {
        said.matches(&format!("ended with exit status: {n}"))
            .count()
    };
    assert_eq!((of("3"), of("4")), (1, 1), "{said}");
    h.asked(HUB_STATUS, Value::Null).await.unwrap().unwrap();
    // A good one after it is taken.
    h.replace(&std::fs::read(LSPD).unwrap());
    h.until("the good program", Hub::runs).await;
}
