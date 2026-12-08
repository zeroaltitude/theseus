//! `[work_hosts]` and `[policy.hosts]` (issue 87, slice 2): what loads, what is refused and why,
//! and that a config with no host listed is exactly what it was.

use super::work_hosts::{is_address, is_fingerprint, is_host_name, Fallback, Holds, Reach};
use super::Config;

const SECRET: &str = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\
                      work_host_key = \"op://v/hosts/private key\"\n";

const FP: &str = "SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ";

fn build_box() -> String {
    format!(
        "[work_hosts.buildbox]\nlabel = \"the M1 Max build box\"\nreach = \"ssh\"\n\
         address = \"build.example.test\"\nuser = \"builder\"\nhost_key = \"{FP}\"\n\
         credential = \"work_host_key\"\narch = \"aarch64\"\nholds = \"dedicated\"\n\
         kinds = [\"build\", \"test\", \"clippy\", \"gate\", \"run\"]\ncpus = 10\nram_gb = 30\n\
         plan_share = 0.85\ndisk_floor_gb = 120\nmonthly_budget_usd = 100\nrunaway_factor = 10.0\n"
    )
}

const WORKSTATION: &str = "[work_hosts.workstation]\nlabel = \"the workstation\"\nreach = \"local\"\n\
                           holds = \"personal\"\nkinds = [\"build\", \"test\"]\ncpus = 16\nram_gb = 23\n";

fn load(extra: &str) -> anyhow::Result<Config> {
    Config::parse(&format!("{SECRET}{extra}")).map(|(c, _)| c)
}

fn refused(extra: &str) -> String {
    format!("{:#}", load(extra).expect_err("refused"))
}

#[test]
fn no_host_listed_is_the_default_and_changes_nothing() {
    let c = load("").unwrap();
    assert!(c.work_hosts.is_empty());
    assert!(c.policy.hosts.is_empty());
    let v = serde_json::to_value(&c).unwrap();
    assert!(
        v.get("work_hosts")
            .is_none_or(|w| w.as_object().is_some_and(|m| m.is_empty())),
        "{v}"
    );
}

#[test]
fn the_two_hosts_of_the_design_load_with_their_order_and_postures() {
    let text = format!(
        "[work_hosts]\norder = [\"buildbox\", \"workstation\"]\n\n{}\n{WORKSTATION}\n\
         [policy.hosts]\nbuild = \"open\"\nrun = \"notify\"\n\"buildbox:run\" = \"approve\"\n",
        build_box()
    );
    let c = load(&text).unwrap();
    assert_eq!(c.work_hosts.order, ["buildbox", "workstation"]);
    let b = &c.work_hosts.hosts["buildbox"];
    assert_eq!(
        (b.reach, b.holds, b.fallback),
        (Reach::Ssh, Holds::Dedicated, Fallback::Next)
    );
    assert_eq!(b.plan_share(), 0.85);
    assert!(b.money_inert(), "cost 0 by default");
    let w = &c.work_hosts.hosts["workstation"];
    assert_eq!((w.reach, w.plan_share()), (Reach::Local, 0.6));
    assert_eq!(c.policy.hosts.len(), 3);
}

#[test]
fn an_unknown_field_in_a_host_is_refused() {
    let e = refused(&format!("{}shell = \"/bin/sh\"\n", build_box()));
    assert!(e.contains("shell"), "{e}");
}

#[test]
fn an_ssh_host_needs_its_address_login_pinned_key_and_vault_credential() {
    for (cut, word) in [
        ("address = ", "address"),
        ("user = ", "user"),
        ("host_key = ", "host_key"),
        ("credential = ", "credential"),
    ] {
        let text: String = build_box()
            .lines()
            .filter(|l| !l.starts_with(cut))
            .map(|l| format!("{l}\n"))
            .collect();
        let e = refused(&text);
        assert!(e.contains(word), "{cut}: {e}");
    }
}

#[test]
fn an_address_or_login_that_reads_as_an_option_is_refused() {
    for (from, to) in [
        ("build.example.test", "-oProxyCommand=x"),
        ("build.example.test", "a b"),
        ("\"builder\"", "\"-l\""),
    ] {
        let e = refused(&build_box().replacen(from, to, 1));
        assert!(
            e.contains("not starting with -") || e.contains("address"),
            "{to}: {e}"
        );
    }
    assert!(!is_address("-x") && !is_address("a;b") && is_address("10.0.0.2"));
}

#[test]
fn the_host_key_is_a_whole_sha256_fingerprint() {
    assert!(is_fingerprint(FP));
    assert!(!is_fingerprint("SHA256:short") && !is_fingerprint("MD5:aa:bb"));
    let e = refused(&build_box().replace(FP, "SHA256:short"));
    assert!(e.contains("host_key"), "{e}");
}

#[test]
fn the_credential_names_a_secret_never_a_file_in_an_ssh_dir_and_no_grant_hands_it() {
    let e = refused(&build_box().replace("\"work_host_key\"", "\"nothing_here\""));
    assert!(e.contains("names no [secrets] entry"), "{e}");
    let in_ssh = Config::parse(&format!(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\nwork_host_key = \"file:~/.ssh/id_ed25519\"\n{}",
        build_box()
    ))
    .expect_err("refused");
    assert!(
        format!("{in_ssh:#}").contains("ssh directory"),
        "{in_ssh:#}"
    );
    let e = refused(&format!(
        "{}\n[broker.programs.deploy]\nenv = {{ DEPLOY_KEY = \"work_host_key\" }}\n",
        build_box()
    ));
    assert!(e.contains("[broker] names the work host key"), "{e}");
}

#[test]
fn a_local_host_is_this_machine_personal_and_has_no_ssh_fields() {
    let e = refused(&WORKSTATION.replace("personal", "dedicated"));
    assert!(e.contains("personal"), "{e}");
    let e = refused(&format!("{WORKSTATION}user = \"me\"\n"));
    assert!(e.contains("remove user"), "{e}");
    let two = format!(
        "{WORKSTATION}\n{}",
        WORKSTATION.replace("workstation]", "other]")
    );
    assert!(refused(&two).contains("this machine is one host"));
}

#[test]
fn kinds_order_and_postures_name_only_what_exists() {
    let e = refused(&WORKSTATION.replace("[\"build\", \"test\"]", "[\"deploy\"]"));
    assert!(e.contains("not a kind of job"), "{e}");
    let e = refused(&WORKSTATION.replace("[\"build\", \"test\"]", "[]"));
    assert!(e.contains("kinds"), "{e}");
    let e = refused(&format!(
        "[work_hosts]\norder = [\"nowhere\"]\n\n{WORKSTATION}"
    ));
    assert!(e.contains("nowhere"), "{e}");
    let e = refused(&format!(
        "[work_hosts]\norder = [\"workstation\", \"workstation\"]\n\n{WORKSTATION}"
    ));
    assert!(e.contains("twice"), "{e}");
    let e = refused(&format!(
        "{WORKSTATION}\n[policy.hosts]\ndeploy = \"open\"\n"
    ));
    assert!(e.contains("not a kind of job"), "{e}");
    let e = refused(&format!(
        "{WORKSTATION}\n[policy.hosts]\n\"elsewhere:run\" = \"open\"\n"
    ));
    assert!(e.contains("not listed"), "{e}");
}

#[test]
fn the_ceilings_and_money_lines_are_numbers_in_range() {
    for (from, to) in [
        ("plan_share = 0.85", "plan_share = 1.5"),
        ("plan_share = 0.85", "plan_share = 0.0"),
        ("cpus = 10", "cpus = 0"),
        ("runaway_factor = 10.0", "runaway_factor = 0.5"),
        ("monthly_budget_usd = 100", "monthly_budget_usd = -1"),
    ] {
        let text = build_box().replace(from, to);
        assert!(load(&text).is_err(), "{to} must be refused");
    }
    let e = refused(&format!("{}max_job_hours = 1000\n", build_box()));
    assert!(e.contains("max_job_hours"), "{e}");
}

#[test]
fn a_host_name_is_a_plain_slug_and_never_order() {
    assert!(is_host_name("m1max") && is_host_name("work-station_2"));
    for bad in ["order", "Upper", "-x", "a.b", "", &"x".repeat(40)] {
        assert!(!is_host_name(bad), "{bad}");
    }
    let e = refused(&WORKSTATION.replace("workstation]", "Work]"));
    assert!(e.contains("lower-case"), "{e}");
}
