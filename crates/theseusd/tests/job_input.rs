//! A job's input (lane D, the sudo tool): the real `theseusd job-wrapper`,
//! started by `spawn_detached_fed` as the daemon starts a `proc.sudo` job,
//! hands its command the bytes it was given and then the end of input; it
//! keeps no copy of them once the command has them; and a job given nothing
//! reads /dev/null, as every job always has. The bytes are on no command line
//! and in no spool file.

use std::path::Path;
use std::time::{Duration, Instant};

use theseus_kernel::job::{self, WrapperArgs};
use theseus_kernel::Spool;

/// What marks the bytes a job is given, so a scan finds any copy of them.
const MARK: &str = "fed-7f3a9c-value";

fn args(spool: &Spool, id: &str, argv: &[&str]) -> WrapperArgs {
    WrapperArgs {
        spool_dir: spool.dir().to_path_buf(),
        correlation_id: id.into(),
        deadline_ms: 60_000,
        notify_socket: None,
        argv: argv.iter().map(|a| a.to_string()).collect(),
        cwd: Some(spool.dir().to_path_buf()),
        env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
        umask: None,
        redact: vec![],
        output_max_bytes: job::DEFAULT_OUTPUT_MAX_BYTES,
        sandbox: None,
        cgroup: None,
        mask: None,
    }
}

fn start(spool: &Spool, id: &str, argv: &[&str], stdin: Option<&[u8]>) -> u32 {
    job::spawn_detached_fed(
        Path::new(env!("CARGO_BIN_EXE_theseusd")),
        &[job::WRAPPER_MODE],
        spool,
        &args(spool, id, argv),
        stdin,
    )
    .unwrap()
}

/// What a job did: its exit code and its output.
fn ended(spool: &Spool, id: &str) -> (i64, String) {
    let t0 = Instant::now();
    let c = loop {
        if let Some(c) = spool.read_completion(id).unwrap() {
            break c;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "{id}: no completion"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let code = c.detail.as_ref().and_then(|d| d["exit_code"].as_i64());
    let out = std::fs::read_to_string(spool.result_path(id)).unwrap_or_default();
    (code.unwrap_or(-1), out)
}

/// Every file at or under `at` whose bytes hold `needle`.
fn holding(at: &Path, needle: &[u8]) -> Vec<std::path::PathBuf> {
    let mut found = vec![];
    let mut dirs = vec![at.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if std::fs::read(&p).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle))
            {
                found.push(p);
            }
        }
    }
    found
}

#[test]
fn a_fed_job_reads_its_bytes_then_the_end_and_no_file_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let spool = Spool::open(&dir.path().join("spool")).unwrap();
    let value = format!("{MARK}\n");
    start(
        &spool,
        "act_fed",
        &[
            "sh",
            "-c",
            "IFS= read -r x; printf 'read %s bytes\\n' \"${#x}\"; cat; echo end",
        ],
        Some(value.as_bytes()),
    );
    // The command read the line, and then the end of its input at once.
    assert_eq!(
        ended(&spool, "act_fed"),
        (0, format!("read {} bytes\nend\n", MARK.len()))
    );
    // The job printed only the length, so no file of the spool holds the bytes:
    // not the argv file, the pid file, the completion or the output.
    assert_eq!(
        holding(dir.path(), MARK.as_bytes()),
        Vec::<std::path::PathBuf>::new()
    );
    // A positive control: the scan reads what a job printed.
    start(
        &spool,
        "act_control",
        &["sh", "-c", "IFS= read -r x; echo \"$x\""],
        Some(value.as_bytes()),
    );
    assert_eq!(ended(&spool, "act_control"), (0, value));
    assert!(!holding(dir.path(), MARK.as_bytes()).is_empty());
}

#[test]
fn a_job_given_nothing_reads_dev_null_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let spool = Spool::open(&dir.path().join("spool")).unwrap();
    start(
        &spool,
        "act_none",
        &["sh", "-c", "cat; echo after-stdin"],
        None,
    );
    assert_eq!(ended(&spool, "act_none"), (0, "after-stdin\n".into()));
}

#[test]
fn the_wrapper_keeps_no_copy_of_a_fed_input_once_its_command_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let spool = Spool::open(&dir.path().join("spool")).unwrap();
    let value = format!("{MARK}\n");
    // The command takes its line and then waits on a file the test writes.
    let go = dir.path().join("go");
    let script = format!(
        "IFS= read -r x; while [ ! -e '{}' ]; do sleep 0.02; done; echo done",
        go.display()
    );
    let wrapper = start(
        &spool,
        "act_keep",
        &["sh", "-c", &script],
        Some(value.as_bytes()),
    );
    // While the command runs, the wrapper's own input is /dev/null.
    let t0 = Instant::now();
    let own = loop {
        let fd0 = std::fs::read_link(format!("/proc/{wrapper}/fd/0")).ok();
        if fd0.as_deref() == Some(Path::new("/dev/null")) {
            break fd0;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "the wrapper's input is still {fd0:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(own.as_deref(), Some(Path::new("/dev/null")));
    std::fs::write(&go, "").unwrap();
    assert_eq!(ended(&spool, "act_keep"), (0, "done\n".into()));
}

#[test]
fn too_much_input_and_an_l1_jobs_input_are_refused_before_anything_starts() {
    let dir = tempfile::tempdir().unwrap();
    let spool = Spool::open(&dir.path().join("spool")).unwrap();
    let theseusd = Path::new(env!("CARGO_BIN_EXE_theseusd"));
    let big = vec![b'x'; job::FED_MAX + 1];
    let too_much = job::spawn_detached_fed(
        theseusd,
        &[job::WRAPPER_MODE],
        &spool,
        &args(&spool, "act_big", &["true"]),
        Some(&big),
    )
    .unwrap_err();
    assert!(
        format!("{too_much:#}").contains("at most 4096 bytes"),
        "{too_much:#}"
    );
    let mut l1 = args(&spool, "act_l1", &["true"]);
    l1.sandbox = Some(job::L1::default());
    let sandboxed =
        job::spawn_detached_fed(theseusd, &[job::WRAPPER_MODE], &spool, &l1, Some(b"x\n"))
            .unwrap_err();
    assert!(
        format!("{sandboxed:#}").contains("L0 job only"),
        "{sandboxed:#}"
    );
    // Neither started: no pid was written for either.
    assert_eq!(spool.read_pid("act_big"), None);
    assert_eq!(spool.read_pid("act_l1"), None);
}
