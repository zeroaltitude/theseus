use super::*;
use crate::policy::Posture;

/// Consideration 5 of review 2: `~` and `$VAR` without `shellexpand`. What
/// does not resolve is left as written.
#[test]
fn a_path_expands_home_and_variables_as_a_shell_would() {
    let env = |name: &str| match name {
        "HOME" => Some("/home/invented".to_string()),
        "XDG_STATE" => Some("/var/invented".to_string()),
        "EMPTY" => Some(String::new()),
        _ => None,
    };
    for (p, want) in [
        ("~", "/home/invented"),
        ("~/.theseus", "/home/invented/.theseus"),
        ("~other/x", "~other/x"),
        ("a/~/b", "a/~/b"),
        ("$XDG_STATE/theseus", "/var/invented/theseus"),
        ("${XDG_STATE}x/y", "/var/inventedx/y"),
        ("~/$XDG_STATE", "/home/invented//var/invented"),
        ("$UNSET/x", "$UNSET/x"),
        ("${UNSET}/x", "${UNSET}/x"),
        ("x$EMPTY/y", "x/y"),
        ("cost: $5 and $", "cost: $5 and $"),
        ("${unclosed", "${unclosed"),
        ("${}", "${}"),
        ("$$HOME", "$/home/invented"),
        ("/plain/path", "/plain/path"),
        ("é$HOME/中", "é/home/invented/中"),
    ] {
        assert_eq!(expand_with(p, env), want, "{p}");
    }
    assert_eq!(
        expand_with("~/x", |_| None),
        "~/x",
        "no HOME: left as written"
    );
    assert_eq!(
        expand_with("~/x", |_| Some(String::new())),
        "~/x",
        "an empty HOME: left as written"
    );
}

#[test]
fn example_template_parses_and_validates() {
    let cfg = Config::example();
    cfg.validate().unwrap();
    assert_eq!(cfg.model.live, "sonnet");
    assert!(cfg.profiles.contains_key("glm"));
    assert!(cfg.providers.contains_key("zai"));
    assert_eq!(cfg.telemetry.otlp_endpoint, None);
}

/// theseus-0hufe: the template's three caps of a response's calls are the
/// defaults a config without them gets, so neither drifts from the other
/// (a planted default of 8 for `parallel_runs` passed every test before).
#[test]
fn the_templates_parallel_caps_are_the_defaults() {
    let t = Config::example().tools;
    assert_eq!(t.parallel_runs, default_parallel_runs());
    assert_eq!(t.parallel_reads, default_parallel_reads());
    assert_eq!(t.parallel_writes, default_parallel_writes());
    let d = ToolsConfig::default();
    assert_eq!(
        (d.parallel_runs, d.parallel_reads, d.parallel_writes),
        (t.parallel_runs, t.parallel_reads, t.parallel_writes)
    );
}

/// theseus-7m7w.3: `[tools] job_wait_max_secs` is 1,800 in the template and
/// by default, at least `proc_sync_secs` and at most the tool's own deadline.
#[test]
fn job_wait_max_secs_has_a_default_and_a_range() {
    let t = Config::example().tools;
    assert_eq!(t.job_wait_max_secs, default_job_wait_max_secs());
    assert_eq!(t.job_wait_max_secs, 1800);
    assert_eq!(ToolsConfig::default().job_wait_max_secs, 1800);
    let mut cfg = Config::example();
    for (secs, sync, ok) in [
        (60, 60, true),
        (3600, 60, true),
        (59, 60, false),
        (3601, 60, false),
        (1800, 3000, false),
        (3000, 3000, true),
    ] {
        cfg.tools.job_wait_max_secs = secs;
        cfg.tools.proc_sync_secs = sync;
        let r = cfg.validate();
        assert_eq!(r.is_ok(), ok, "{secs} with sync {sync}: {r:?}");
        if let Err(e) = r {
            assert!(format!("{e:#}").contains("job_wait_max_secs"), "{e:#}");
        }
    }
}

/// theseus-53ujg.6: `[tools] job_wait_beat_secs` is 600 in the template and by
/// default; 0 is off, else it is at most the tool's deadline, whatever
/// `proc_sync_secs` and `job_wait_max_secs` say (a beat past the longest wait
/// never fires).
#[test]
fn job_wait_beat_secs_has_a_default_and_a_range() {
    let t = Config::example().tools;
    assert_eq!(t.job_wait_beat_secs, default_job_wait_beat_secs());
    assert_eq!(t.job_wait_beat_secs, 600);
    assert_eq!(ToolsConfig::default().job_wait_beat_secs, 600);
    let mut cfg = Config::example();
    for (beat, ok) in [(0, true), (1, true), (3600, true), (3601, false)] {
        cfg.tools.job_wait_beat_secs = beat;
        let r = cfg.validate();
        assert_eq!(r.is_ok(), ok, "beat {beat}: {r:?}");
        if let Err(e) = r {
            assert!(format!("{e:#}").contains("job_wait_beat_secs"), "{e:#}");
        }
    }
    // The default is valid beside the bench's 900 s foreground run and a short cap.
    cfg.tools.job_wait_beat_secs = default_job_wait_beat_secs();
    (cfg.tools.proc_sync_secs, cfg.tools.job_wait_max_secs) = (900, 1800);
    cfg.validate().unwrap();
    (cfg.tools.proc_sync_secs, cfg.tools.job_wait_max_secs) = (60, 60);
    cfg.validate().unwrap();
}

/// theseus-n88g.1 (D6): a secret may come from outside the vault, from
/// the daemon's environment or a private file, and a malformed entry is
/// refused by its name.
#[test]
fn a_secret_may_come_from_the_environment_or_a_file() {
    let mut cfg = Config::example();
    cfg.secrets
        .insert("anthropic_api_key".into(), "env:ANTHROPIC_API_KEY".into());
    cfg.secrets
        .insert("zai_api_key".into(), "file:~/.config/invented/zai".into());
    cfg.validate().unwrap();
    for (bad, why) in [
        ("file:zai.txt", "absolute path"),
        ("env:", "variable's name"),
        ("env:ZAI-KEY", "variable's name"),
        (
            "vault:zai",
            "not a valid op:// reference, env:NAME, or file:PATH",
        ),
    ] {
        cfg.secrets.insert("zai_api_key".into(), bad.into());
        let e = format!("{:#}", cfg.validate().unwrap_err());
        assert!(
            e.contains("secrets.zai_api_key") && e.contains(why),
            "{bad}: {e}"
        );
    }
}

/// Every commented-out parameter must be a real parameter with a valid
/// value: un-comment them all and the result must still parse under
/// deny_unknown_fields. This is what stops the template from lying.
#[test]
#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
fn example_template_uncommented_still_parses() {
    let out = uncommented(Config::EXAMPLE_TOML);
    let cfg = Config::from_toml(&out).unwrap_or_else(|e| {
            panic!("un-commented template must parse (a documented key is stale or its value invalid): {e}\n{out}")
        });
    assert_eq!(
        cfg.telemetry.otlp_endpoint.as_deref(),
        Some("http://127.0.0.1:4318")
    );
    assert!(cfg.providers["zai"].timeouts.is_some());
    assert!(cfg.model.system.is_some());
    // The secrets from outside the vault (theseus-n88g.1) are real entries.
    assert_eq!(cfg.secrets["ci_runner_key"], "env:CI_RUNNER_KEY");
    assert_eq!(
        cfg.secrets["ci_deploy_key"],
        "file:~/.config/theseus/deploy-key"
    );
    // The 1-hour cache TTL (theseus-ev1), on the implicit profile and on
    // the Sonnet one; the GLM one says none, so inherits it (theseus-ezeg).
    assert_eq!(cfg.cache.ttl, CacheTtl::OneHour);
    assert_eq!(cfg.profiles["sonnet"].cache_ttl, Some(CacheTtl::OneHour));
    assert_eq!(cfg.profile("glm").unwrap().ttl(), CacheTtl::OneHour);
    let new = &cfg.catalog["some-new-model"];
    assert_eq!(
        (new.cache_write_1h_per_mtok, new.caches),
        (Some(6.0), Some(true))
    );
    // The commented tool lines and the [policy.mcp] example are real too.
    assert_eq!(cfg.policy.tools["proc.run"], Posture::Approve);
    assert_eq!(cfg.policy.tools["http.fetch"], Posture::Notify);
    assert_eq!(cfg.policy.tools["task.create"], Posture::Notify);
    assert_eq!(cfg.policy.tools["wake.at"], Posture::Notify);
    assert_eq!(cfg.policy.tools["aws.call"], Posture::Approve);
    assert_eq!(cfg.policy.tools["aws.stack.apply"], Posture::Approve);
    assert_eq!(cfg.policy.tools["extend.propose"], Posture::Notify);
    assert_eq!(cfg.policy.tools["channel.post"], Posture::Notify);
    // wake.move and wake.cancel (theseus-lherl), one (pw1q.8), routine.create (theseus-pvm5c),
    // `watch` (f2r2b), project.attach (theseus-n5ui2), google.call (batvg.1), gmail.* (five,
    // batvg.2), drive.* (four, batvg.3), sheets.* and slides.* (three, batvg.4) and calendar.*
    // (two, batvg.5), task.wait (theseus-z9mze.2) and task.fan_out (theseus-z9mze.3), and the
    // tag tool-let family: aws.tag.list, .set and .clear (three, theseus-mgw.15); channel.read
    // went (issue 46), and memory.lookup (D6 step 6); proc.sudo's line (lane D); and fs.stat, git.status,
    // git.show and time.wait (issue 72, the amendment to #230); and mcp.restart (issue 70); and
    // code.read and code.replace, lsp.implementations and lsp.calls (issue 136); and the five Rex
    // tools (issue 138: the acts' lines are the owner's own, approve or notify); and task.message and task.panel
    // (issue 148); and partner.ask and partner.tell (374).
    assert_eq!(cfg.policy.tools.len(), 95);
    assert_eq!(cfg.policy.tools["rex.type"], Posture::Approve);
    assert_eq!(cfg.policy.tools["rex.read"], Posture::Notify);
    assert_eq!(cfg.policy.tools["proc.sudo"], Posture::Notify);
    assert_eq!(cfg.policy.tools["aws.tag.list"], Posture::Approve);
    assert_eq!(cfg.policy.tools["aws.tag.set"], Posture::Approve);
    assert_eq!(cfg.policy.tools["aws.tag.clear"], Posture::Approve);
    // The AWS account's table, and [policy.aws]'s lines (rows 29 and 30, C1 and C2).
    let a = &cfg.aws.accounts["111122223333"];
    assert_eq!(a.credentials, AwsCredentialNames::default());
    assert_eq!(a.region, "us-west-2");
    assert_eq!(a.allowed_regions(), ["us-west-2", "us-east-1"]);
    assert_eq!(a.endpoint.as_deref(), Some("http://127.0.0.1:4566"));
    assert_eq!(a.owner_role.as_deref(), Some("theseus-owner"));
    assert_eq!(a.deployment(), "theseus-desktop");
    assert_eq!(a.monthly_budget_usd, Some(50));
    let net = a
        .hands_network
        .as_ref()
        .expect("the template's existing network");
    assert_eq!((net.subnets.len(), net.security_group.is_some()), (2, true));
    assert_eq!(
        cfg.broker.programs["aws"].aws_account.as_deref(),
        Some("111122223333")
    );
    assert_eq!(cfg.policy.aws["write"], Posture::Notify);
    assert_eq!(cfg.policy.aws["run"], Posture::Notify);
    assert_eq!(cfg.policy.aws["read"], Posture::Open);
    assert_eq!(cfg.policy.aws["ec2"], Posture::Notify);
    assert_eq!(cfg.policy.aws["s3:ListBuckets"], Posture::Approve);
    assert_eq!(cfg.policy.mcp["some-server"], Posture::Notify);
    assert_eq!(cfg.policy.mcp["some-server/read-only-tool"], Posture::Open);
    assert_eq!(
        cfg.policy.mcp["some-server/dangerous-tool"],
        Posture::Approve
    );
    // The broker's example grant and posture are real (theseus-dcy).
    assert_eq!(cfg.broker.programs["gh"].env["GH_TOKEN"], "github_token");
    assert_eq!(cfg.broker.secrets["github_token"].posture, Posture::Notify);
    // [voice] and its key's line are real too (rows 77 and 78).
    assert!(cfg.voice.enabled && cfg.secrets.contains_key(&cfg.voice.key_secret));
    // [mcp_server] and its key's line are real too (step 41b).
    assert!(cfg.mcp_server.enabled && cfg.secrets.contains_key(&cfg.mcp_server.key_secret));
    assert_eq!(cfg.mcp_server.posture_floor, Posture::Approve);
    // [sudo] and its password's line are real too (lane D).
    let sudo = cfg
        .sudo
        .password
        .as_deref()
        .expect("the template's [sudo] password");
    assert!(cfg.secrets.contains_key(sudo));
    crate::sandbox::the_templates_sandbox_section(&cfg.sandbox);
    memory::the_templates_memory_section(&cfg.memory);
    judge::the_templates_judge_section(&cfg);
    routing::the_templates_routing_section(&cfg);
    lsp::the_templates_lsp_section(&cfg.lsp);
    crate::broker::the_templates_broker_section(&cfg);
    crate::broker::the_templates_harness_only_keys(&cfg);
    mcp::the_templates_mcp_section(&cfg);
}

/// A key written where its reference belongs is in no error of the loader, whichever check meets it: the error names the
/// setting, and says what a reference looks like (the journal keeps what a start says).
#[test]
fn no_error_of_the_loader_shows_a_secrets_value() {
    let ok = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n";
    let server = "[mcp.servers.n]\ncommand = [\"n\"]\n";
    let key = "hunter2-tide-\\u0041-table";
    let bare = "ghp_0Example1Example2Example3";
    for (text, names, form) in [
        // Under [secrets]: plain, behind a prefix, a number, not closed, not quoted, twice.
        (format!("k = \"{key}\""), "secrets.k", true),
        (format!("k = \"env:{bare}!\""), "secrets.k", true),
        (format!("k = \"file:{bare}\""), "secrets.k", true),
        ("k = 7700112233".into(), "`k`", true),
        (format!("k = \"{bare}"), "`k`", false),
        (format!("k = {bare}"), "`k`", false),
        (format!("k = \"a\"\nk = \"{bare}\""), "`k`", false),
        // Where the name of a secret belongs.
        (
            format!("[model]\napi_key_secret = \"{bare}\""),
            "model.api_key_secret",
            true,
        ),
        (
            format!("[sudo]\npassword = \"{key}\""),
            "sudo.password",
            true,
        ),
        ("[sudo]\npassword = 7700112233".into(), "`password`", true),
        (format!("{server}env = \"T={bare}\""), "`env`", true),
        (
            format!("{server}env = {{ T = \"{bare}\" }}"),
            "mcp.servers.n.env.T",
            true,
        ),
        (format!("{server}token = \"{bare}\""), "`token`", false),
        // An address with a sign-in in it.
        (
            format!("[mcp.servers.n]\nurl = \"ftp://me:{bare}@n.example\""),
            "mcp.servers.n.url",
            true,
        ),
    ] {
        let said = format!("{:#}", Config::parse(&format!("{ok}{text}\n")).unwrap_err());
        for v in ["hunter2", "tide-", bare, "7700112233"] {
            assert!(!said.contains(v), "{said}");
        }
        assert!(said.contains(names), "{names}: {said}");
        assert!(
            !form || said.contains("op://<vault>/<item>/<field>"),
            "{said}"
        );
    }
    // What is no secret is still said as it is.
    let said = Config::parse(&format!("{ok}[model]\nmax_loops = \"many\"\n")).unwrap_err();
    let said = format!("{said:#}");
    assert!(
        said.contains("line 4, column 13 (`max_loops`)") && said.contains("many"),
        "{said}"
    );
}

/// No setting of the template, each one set, is taken for a secret's value by the copy of the settings that leaves the
/// machine: what it would take out is lost to a restore.
#[test]
fn nothing_in_the_template_is_taken_for_a_secrets_value() {
    let scrubber = crate::scrub::Scrubber::default();
    let text = uncommented(Config::EXAMPLE_TOML);
    let held = crate::aws::durable::settings::held(&text, &scrubber).unwrap();
    // The one name of a secret that the template's own `[secrets]` does not have.
    let only = (
        "telemetry.headers_secret".to_string(),
        "otlp_headers".to_string(),
    );
    assert_eq!(held, [only]);
    // As a person has it who began with the template: nothing is left out, in no comment either.
    let whole = Config::EXAMPLE_TOML.to_string();
    let (text, left) = crate::aws::durable::settings::fit(whole, true, &scrubber).unwrap();
    assert!(left.is_empty() && text == Config::EXAMPLE_TOML, "{left:?}");
}

/// The template with every commented-out parameter un-commented: each `# `
/// line that reads as a table header or a `key = value` is kept as TOML.
pub(super) fn uncommented(template: &str) -> String {
    let mut out = String::new();
    for line in template.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("# ") {
            let looks_like_toml = rest.starts_with('[')
                || rest
                    .split_once('=')
                    .map(|(k, _)| {
                        let k = k.trim();
                        // A quoted key: `"proc.run" = …`, `"server/tool" = …`.
                        let quoted = k.len() > 2
                            && k.starts_with('"')
                            && k.ends_with('"')
                            && !k[1..k.len() - 1].contains('"');
                        quoted
                            || (!k.is_empty()
                                && k.chars()
                                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                    })
                    .unwrap_or(false);
            if looks_like_toml {
                out.push_str(rest);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// theseus-8d1b: the template and the default config name no one's
/// vault. Every `op://` reference the template holds, in a value or a
/// comment, names its vault and item by placeholders (`<your vault>`),
/// and the default config is a local file.
#[test]
fn the_template_and_the_default_name_no_ones_vault() {
    assert!(!DEFAULT_CONFIG.contains("op://"), "{DEFAULT_CONFIG}");
    let placeholder = |s: &str| s.starts_with('<') && s.ends_with('>');
    let mut refs = 0;
    for (at, _) in Config::EXAMPLE_TOML.match_indices("op://") {
        let rest = &Config::EXAMPLE_TOML[at + "op://".len()..];
        // Prose that names the scheme ("an op:// reference").
        if rest.starts_with(char::is_whitespace) {
            continue;
        }
        let mut parts = rest.split('/');
        let (vault, item) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        assert!(
            placeholder(vault) && placeholder(item),
            "a reference that names a vault or an item: op://{vault}/{item}/…"
        );
        refs += 1;
    }
    assert!(refs >= 8, "{refs} references");
    for (name, r) in &Config::example().secrets {
        let r = SecretRef::parse(r).unwrap();
        assert_eq!(r.vault, "<your vault>", "{name}");
    }
}

/// The template's [policy.tools] names every tool in the registry, one
/// line each (set or commented), and nothing else, so it cannot drift
/// from the tools as they are added.
#[test]
fn example_template_lists_every_tool_under_policy_tools() {
    let listed: Vec<String> = Config::EXAMPLE_TOML
        .lines()
        .skip_while(|l| l.trim() != "[policy.tools]")
        .skip(1)
        .take_while(|l| !l.starts_with('[') && !l.starts_with("# ["))
        .filter_map(|l| {
            let l = l.strip_prefix("# ").unwrap_or(l).trim_start();
            let (name, rest) = l.strip_prefix('"')?.split_once('"')?;
            rest.trim_start().starts_with('=').then(|| name.to_string())
        })
        .collect();
    let tools: Vec<String> = theseus_tools::default_registry()
        .all()
        .map(|t| t.name().to_string())
        .chain(crate::web::NAMES.map(String::from))
        .chain(crate::task::NAMES.map(String::from))
        .chain(crate::task_graph::tools::NAMES.map(String::from))
        .chain(crate::wake::NAMES.map(String::from))
        .chain(crate::routine_tool::NAMES.map(String::from))
        .chain(crate::project_tool::NAMES.map(String::from))
        .chain(crate::glide::NAMES.map(String::from))
        .chain(crate::extend::NAMES.map(String::from))
        .chain(crate::aws::NAMES.map(String::from))
        .chain(crate::google::NAMES.map(String::from))
        .chain(crate::term::NAMES.map(String::from))
        .chain(crate::lsp::NAMES.map(String::from))
        .chain(crate::sudo::NAMES.map(String::from))
        .chain(crate::mcp::restart::NAMES.map(String::from))
        .chain(crate::partner_tools::NAMES.map(String::from))
        .chain(crate::rex::NAMES.map(String::from))
        .collect();
    for t in &tools {
        assert!(
            listed.contains(t),
            "the template's [policy.tools] must list `{t}`: {listed:?}"
        );
    }
    for l in &listed {
        assert!(tools.contains(l), "[policy.tools] lists `{l}`, not a tool");
    }
    assert_eq!(listed.len(), tools.len(), "one line per tool: {listed:?}");
    // Reads stay quiet out of the box; everything else inherits (an AWS
    // call's posture is [policy.aws]'s).
    let set = Config::example().policy.tools;
    let reads = [
        "fs.read",
        "fs.glob",
        "fs.grep",
        "fs.list",
        "fs.stat",
        "git.diff",
        "git.log",
        "git.status",
        "git.show",
        "text.diff",
        "aws.describe",
        "term.read",
        "term.close",
        "job.read",
        "job.wait",
        "time.wait",
    ];
    for r in reads {
        assert_eq!(set.get(r), Some(&Posture::Open), "{r}");
    }
    assert_eq!(set.len(), reads.len(), "{set:?}");
}

/// The template's [policy] is the config to set (theseus-8az): notify
/// everywhere, reads open, no retired keys (the argv lists among them), a
/// commented [policy.mcp], and no word of a deny.
#[test]
fn example_template_is_the_policy_to_set() {
    let (cfg, warnings) = Config::parse(Config::EXAMPLE_TOML).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(cfg.policy.enforcement, Posture::Notify);
    assert!(!Config::EXAMPLE_TOML.contains("allow_argv ="));
    assert!(!Config::EXAMPLE_TOML.contains("notify_argv ="));
    // The retired keys are named nowhere in the template, so it warns of none
    // (the `warnings.is_empty()` above is the assertion; this pins the text).
    assert!(
        !Config::EXAMPLE_TOML.contains("\napprove_paths =")
            && !Config::EXAMPLE_TOML.contains("\napprove_argv ="),
        "the template still sets a retired approve list"
    );
    assert!(cfg.policy.mcp.is_empty(), "[policy.mcp] stays commented");
    assert!(cfg.mcp.is_empty(), "[mcp.servers] stays commented");
    let section: Vec<&str> = Config::EXAMPLE_TOML
        .lines()
        .skip_while(|l| !l.contains("------ policy"))
        .take_while(|l| !l.contains("------ catalog"))
        .collect();
    assert!(section.contains(&"[policy]") && section.contains(&"# [policy.mcp]"));
    for l in &section {
        assert!(!l.to_lowercase().contains("refuse"), "{l}");
    }
    assert!(
        !Config::EXAMPLE_TOML.to_lowercase().contains("deny"),
        "the template never speaks of a deny"
    );
}

fn policy_only(policy: &str) -> Result<Config> {
    Ok(parse_policy(policy)?.0)
}

fn parse_policy(policy: &str) -> Result<(Config, Vec<String>)> {
    Config::parse(&format!(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[policy]\n{policy}\n"
    ))
}

#[test]
fn a_policy_with_only_enforcement_loads_and_every_tool_inherits_it() {
    let (cfg, warnings) = parse_policy("enforcement = \"notify\"").unwrap();
    assert_eq!(cfg.policy.enforcement, Posture::Notify);
    assert!(cfg.policy.tools.is_empty() && cfg.policy.mcp.is_empty());
    assert!(warnings.is_empty());
    assert_eq!(policy_only("").unwrap().policy.enforcement, Posture::Open);
}

/// The spellings the loader once accepted with a warning, which no
/// deployment still uses (the owner's note checked by key name, 2026-09-29),
/// now fail to load like any unknown key (theseus-0g4): the renamed lists,
/// the policy class keys, the hook spans, and the old output-cap name.
#[test]
fn the_retired_spellings_fail_to_load() {
    for (section, key) in [
        ("tools", "deny_paths = [\"~/.ssh\"]"),
        ("policy", "deny_argv = [[\"sudo\"]]"),
        ("policy", "read = \"allow\""),
        ("policy", "run = \"confirm\""),
        ("telemetry", "hook_spans = false"),
        ("model", "max_tokens = 1000"),
    ] {
        let doc = format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[{section}]\n{key}\n");
        let e = format!("{:#}", Config::parse(&doc).unwrap_err());
        assert!(e.contains("unknown field"), "{section}.{key}: {e}");
    }
}

/// `effort`, `thinking_display`, and a provider's `kind` are enums: a
/// value outside them fails to load and the error lists the ones there are.
#[test]
fn enum_keys_name_their_values_when_one_is_wrong() {
    for (doc, values) in [
        (
            "[model]\neffort = \"huge\"",
            "`low`, `medium`, `high`, `xhigh`, `max`",
        ),
        (
            "[profiles.p]\nmodel = \"m\"\nthinking_display = \"full\"",
            "`summarized`, `omitted`, `updates`",
        ),
        (
            "[providers.p]\napi_base = \"https://x\"\napi_key_secret = \"anthropic_api_key\"\n\
                 kind = \"openai\"",
            "`anthropic_messages`",
        ),
    ] {
        let text = format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n{doc}\n");
        let e = format!("{:#}", Config::parse(&text).unwrap_err());
        assert!(e.contains("unknown variant") && e.contains(values), "{e}");
    }
    let (cfg, _) = Config::parse(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[model]\neffort = \"xhigh\"\n\
             thinking_display = \"omitted\"\n",
    )
    .unwrap();
    let d = &cfg.all_profiles()["default"];
    assert_eq!(
        (d.effort, d.thinking_display),
        (Some(Effort::Xhigh), ThinkingDisplay::Omitted)
    );
}

/// `[telemetry]` keeps its five keys (theseus-hee), and the exporter is
/// in every build, so an endpoint loads with no warning (until then a
/// build without the `otel` feature warned once). A blank endpoint counts
/// as unset.
#[test]
fn an_otlp_endpoint_loads_quietly_now_that_every_build_exports() {
    let base = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\notlp_headers = \"op://v/h/f\"\n\n[telemetry]\n";
    let (cfg, warnings) = Config::parse(&format!(
        "{base}otlp_endpoint = \"http://127.0.0.1:4318\"\nheaders_secret = \"otlp_headers\"\n\
             service_name = \"theseus-x\"\nmetrics_interval_secs = 5\nexport_timeout_secs = 3\n"
    ))
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let t = &cfg.telemetry;
    assert_eq!(t.endpoint(), Some("http://127.0.0.1:4318"));
    assert_eq!(t.headers_secret.as_deref(), Some("otlp_headers"));
    assert_eq!(
        (
            t.service_name.as_str(),
            t.metrics_interval_secs,
            t.export_timeout_secs
        ),
        ("theseus-x", 5, 3)
    );
    for quiet in ["", "otlp_endpoint = \"  \"\n"] {
        let (c, w) = Config::parse(&format!("{base}service_name = \"theseus\"\n{quiet}")).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.telemetry.endpoint(), None);
    }
}

/// The owner's vault config (its [kernel] keys checked 2026-09-29, by name
/// only) loads with no warning; a job's default is from the $100 default and a
/// conversation has no limit (329); and
/// `theseusd config` shows `spend_limit_usd`.
#[test]
fn the_vault_config_loads_with_the_default_spend_limit() {
    let text = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n\
                    [kernel]\nadmission_ceiling = 8\nheartbeat_secs = 60\n\
                    default_deadline_secs = 600\nconfirm_ttl_secs = 900\n";
    let (cfg, warnings) = Config::parse(text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(cfg.kernel.spend_limit_usd, 100.0);
    let k = cfg.kernel.to_kernel_config();
    assert_eq!((k.job_pool_micros, k.spend_limit_micros), (100_000_000, 0));
    let shown = toml::to_string(&cfg.kernel).unwrap();
    assert!(shown.contains("spend_limit_usd = 100.0"), "{shown}");
    let (t, w) = Config::parse(Config::EXAMPLE_TOML).unwrap();
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(t.kernel.spend_limit_usd, 100.0);
    for bad in ["0.0", "-5.0", "nan"] {
        let doc = format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[kernel]\nspend_limit_usd = {bad}\n"
        );
        assert!(Config::parse(&doc).is_err(), "{bad}");
        let doc = doc.replace("spend_limit_usd", "session_limit_usd");
        assert!(Config::parse(&doc).is_err(), "{bad}");
    }
}

/// The owner's vault config (its [discord] keys checked 2026-09-29, by name
/// only) has no `notice_embeds` (theseus-w4f) and sets `edit_interval_ms`. It
/// loads, the interval named once as retired and still 1200 (issue 46); a
/// `notice_embeds` of either value loads, named retired too, and the template
/// names neither.
#[test]
fn the_vault_discord_section_loads_with_notice_embeds_off() {
    let text = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n\
                    [discord]\nenabled = true\ntoken_secret = \"discord_bot_token\"\n\
                    bindings_file = \"bindings.toml\"\nedit_interval_ms = 1200\n";
    let (cfg, warnings) = Config::parse(text).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("discord.edit_interval_ms is retired: "));
    assert_eq!(cfg.discord.edit_interval_ms, 1200);
    assert_eq!(DiscordConfig::default().edit_interval_ms, 1200);
    for on in [true, false] {
        let doc = text.replace("1200\n", &format!("1200\nnotice_embeds = {on}\n"));
        assert_eq!(Config::parse(&doc).unwrap().0.ignored_keys.len(), 2, "{on}");
    }
    assert!(Config::example().ignored_keys.is_empty());
}

/// Context files in two levels (theseus-c48): `[context] files`, which
/// every session gets, then the files of the persona in play,
/// `[personas.<name>] files`, chosen by `[context] default_persona`. Every
/// path must be absolute or start with `~/`, and the key is named when one
/// is not. Loading checks spelling only: nothing is read.
/// The context paths a config's own `[personas]` would carry, as (path, persona).
fn paths_of(cfg: &Config, persona: Option<&str>) -> Vec<(String, Option<String>)> {
    let book = crate::personas::Book::of_config(cfg);
    cfg.context_paths(&book, persona, book.engaging())
        .into_iter()
        .map(|p| (p.path.clone(), p.persona()))
        .collect()
}

#[test]
fn context_files_come_in_two_levels_and_must_be_absolute_or_home_paths() {
    let base = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n\
                    [context]\nfiles = [\"~/w/USER.md\", \"/nowhere/RULES.md\"]\n\
                    default_persona = \"theseus\"\n\n\
                    [personas.theseus]\nfiles = [\"~/w/persona.md\"]\n\n\
                    [personas.quiet]\n";
    let (cfg, warnings) = Config::parse(base).unwrap();
    // The tables are read once, by the migration: the only thing the config
    // says of them now is that they do nothing.
    assert_eq!(warnings, cfg.persona_warnings());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(
        crate::personas::Book::of_config(&cfg).default_key(),
        Some("theseus")
    );
    let paths = |persona: Option<&str>| paths_of(&cfg, persona);
    let system = |p: &str| (p.to_string(), None);
    // With two or more personas every persona's files are in the request
    // whoever is in play (theseus-c1uz), the system level first.
    let all = [
        system("~/w/USER.md"),
        system("/nowhere/RULES.md"),
        ("~/w/persona.md".to_string(), Some("theseus".to_string())),
    ];
    assert_eq!(
        paths(Some("theseus")),
        all,
        "the system level first, then every persona's"
    );
    assert_eq!(
        paths(Some("quiet")),
        all,
        "a persona that names no files adds none of its own"
    );
    assert_eq!(paths(None), paths(Some("quiet")));
    // With one persona, the persona in play's files only, as before.
    let (one, _) = Config::parse(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n\
         [context]\nfiles = [\"~/w/USER.md\"]\ndefault_persona = \"theseus\"\n\n\
         [personas.theseus]\nfiles = [\"~/w/persona.md\"]\n",
    )
    .unwrap();
    let one_paths = |persona: Option<&str>| paths_of(&one, persona);
    assert_eq!(
        one_paths(Some("theseus")),
        [system("~/w/USER.md"), all[2].clone()]
    );
    assert_eq!(
        one_paths(None),
        [system("~/w/USER.md")],
        "no persona in play, none of its files"
    );
    for (bad, key) in [
        ("[context]\nfiles = [\"USER.md\"]", "context.files"),
        ("[personas.p]\nfiles = [\"~other/x\"]", "personas.p.files"),
        ("[context]\nfiles = [\"\"]", "context.files"),
    ] {
        let doc = format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n{bad}\n");
        let e = format!("{:#}", Config::parse(&doc).unwrap_err());
        assert!(e.contains(key) && e.contains("absolute path"), "{e}");
    }
    // A profile no longer names context files, and neither does [model].
    for old in [
        "[model]\ncontext_files = []",
        "[profiles.p]\nmodel = \"m\"\ncontext_files = []",
    ] {
        let doc = format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n{old}\n");
        let e = format!("{:#}", Config::parse(&doc).unwrap_err());
        assert!(e.contains("unknown field `context_files`"), "{e}");
    }
    // A config that never names context files has none and says nothing new; `theseusd config` shows the system level's
    // table with nothing in it (issue 170), and no persona.
    let (plain, w) = Config::parse("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n").unwrap();
    assert!(w.is_empty(), "{w:?}");
    assert!(plain
        .context_paths(
            &crate::personas::Book::of_config(&plain),
            crate::personas::Book::of_config(&plain).default_key(),
            false
        )
        .is_empty());
    let shown = toml::to_string_pretty(&plain).unwrap();
    assert!(
        shown.contains("[context]\n\n") && !shown.contains("personas"),
        "{shown}"
    );
    let shown = toml::to_string_pretty(&cfg).unwrap();
    assert!(
        shown.contains("[context]") && shown.contains("[personas.theseus]"),
        "{shown}"
    );
    // The template: an empty system level, and the persona commented.
    let t = Config::example();
    assert!(t.context.is_empty() && t.personas.is_empty() && t.tools.roots.is_empty());
    let has = |line: &str| Config::EXAMPLE_TOML.lines().any(|l| l.starts_with(line));
    assert!(has("[context]"));
    assert!(has("files = []"));
    assert!(has("# default_persona = \"theseus\""));
    assert!(has("# [personas.theseus]"));
    assert!(has("# roots = [\"/home/zeroaltitude/reports\"]"));
    assert!(!Config::EXAMPLE_TOML.contains("context_files"));
}

/// `[context] default_persona` must name a persona the config defines,
/// and the loader says which ones it does. Personas with no default are
/// never in play before Jev, and loading says so.
#[test]
fn an_unknown_default_persona_is_refused_naming_the_known_ones() {
    let doc = |rest: &str| format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n{rest}\n");
    let e = format!(
        "{:#}",
        Config::parse(&doc(
            "[context]\ndefault_persona = \"thesues\"\n\n[personas.theseus]\n\n[personas.quiet]"
        ))
        .unwrap_err()
    );
    assert!(
            e.contains("context.default_persona = \"thesues\" is not a persona: the personas are quiet, theseus"),
            "{e}"
        );
    let e = format!(
        "{:#}",
        Config::parse(&doc("[context]\ndefault_persona = \"theseus\"")).unwrap_err()
    );
    assert!(e.contains("no [personas.<name>] table is defined"), "{e}");
    let (cfg, w) = Config::parse(&doc("[personas.theseus]\nfiles = [\"~/p.md\"]")).unwrap();
    assert_eq!(crate::personas::Book::of_config(&cfg).default_key(), None);
    assert!(
        w.len() == 1 && w[0].starts_with("[personas] and [context] default_persona are read once"),
        "{w:?}"
    );
}

/// There is no deny posture: `deny`, wherever a posture goes, fails to
/// load, and the error names open, notify, and approve (theseus-8az).
#[test]
fn deny_and_the_old_words_fail_to_load_naming_the_three_postures() {
    let three = |e: &str| e.contains("open") && e.contains("notify") && e.contains("approve");
    for doc in [
        "enforcement = \"deny\"",
        "[policy.tools]\n\"proc.run\" = \"deny\"",
        "[policy.mcp]\n\"x\" = \"deny\"",
    ] {
        let e = format!("{:#}", policy_only(doc).unwrap_err());
        assert!(
            e.contains("unknown variant `deny`") && three(&e),
            "{doc}: {e}"
        );
    }
    for old in ["strict", "ask", "allow", "confirm"] {
        let e = format!(
            "{:#}",
            policy_only(&format!("enforcement = \"{old}\"")).unwrap_err()
        );
        assert!(three(&e), "{old}: {e}");
    }
    assert!(
        policy_only("[policy.overrides]\n\"fs.edit\" = \"allow\"").is_err(),
        "the old overrides table is [policy.tools] now"
    );
}

#[test]
fn an_unknown_tool_name_still_fails_to_load() {
    let e = format!(
        "{:#}",
        policy_only("[policy.tools]\n\"proc.rum\" = \"approve\"").unwrap_err()
    );
    assert!(e.contains("\"proc.rum\" is not a tool"), "{e}");
    policy_only("[policy.tools]\n\"mcp:x/y\" = \"approve\"").unwrap();
    assert!(policy_only("[policy.tools]\n\"mcp:x\" = \"approve\"").is_err());
    assert!(policy_only("[policy.mcp]\n\"a/b/c\" = \"approve\"").is_err());
}

/// The template holds no copy of the prices (theseus-vwar): its one
/// [catalog] table is the commented new model, so a config from it runs
/// every model at the code's figures, which `theseus catalog` lists, and
/// the code's next fix of a price reaches it.
#[test]
fn the_template_holds_no_price_table() {
    use crate::catalog::Catalog;
    let cfg = Config::example();
    assert!(cfg.catalog.is_empty(), "{:?}", cfg.catalog.keys());
    let (c, code) = (Catalog::with_overrides(&cfg.catalog), Catalog::builtin());
    assert_eq!((c.version, c.entries), (code.version, code.entries));
}

/// A [catalog] table over a built-in model may name one price; a model
/// the built-in table lacks must name every figure; a price is dollars.
#[test]
fn a_catalog_table_names_what_it_changes_and_a_new_model_names_everything() {
    let base = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n";
    let (cfg, _) = Config::parse(&format!(
        "{base}[catalog.\"claude-sonnet-5-5\"]\ncache_read_per_mtok = 0.3\n"
    ))
    .unwrap();
    let c = crate::catalog::Catalog::with_overrides(&cfg.catalog);
    let s = c.get("claude-sonnet-5-5").unwrap();
    assert_eq!((s.cache_read_per_mtok, s.output_per_mtok), (0.3, 10.0));
    let e = format!(
        "{:#}",
        Config::parse(&format!(
            "{base}[catalog.\"mystery\"]\ninput_per_mtok = 1.0\n"
        ))
        .unwrap_err()
    );
    assert!(
        e.contains("catalog.\"mystery\" is not a built-in model")
            && e.contains("provider, context_window, max_output_tokens, output_per_mtok"),
        "{e}"
    );
    let e = format!(
        "{:#}",
        Config::parse(&format!(
            "{base}[catalog.\"glm-5.3\"]\noutput_per_mtok = -1.0\n"
        ))
        .unwrap_err()
    );
    assert!(e.contains("catalog.\"glm-5.3\".output_per_mtok"), "{e}");
    assert!(Config::parse(&format!("{base}[catalog.\"glm-5.3\"]\nprice = 1.0\n")).is_err());
}

/// `[approval]` was retired (theseus-zmgb) and its key is gone: a config that
/// still has the section fails to load, and the error names it. That is
/// deliberate, and so it is for the other keys retired with it (`[labels]`,
/// `kernel.default_budget`, `kernel.control_reserve`, `sandbox.memory_mb`).
/// The owner's vault config without it loads with no warning, and the template
/// has none.
#[test]
fn a_retired_approval_section_fails_to_load() {
    let vault = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n\
                     [kernel]\nadmission_ceiling = 8\nheartbeat_secs = 60\n\n\
                     [discord]\nenabled = true\ntoken_secret = \"discord_bot_token\"\n\
                     bindings_file = \"bindings.toml\"\nedit_interval_ms = 1200\n\n\
                     [web]\nenabled = true\nbind = \"127.0.0.1\"\nport = 7433\n";
    let (_, warnings) = Config::parse(vault).unwrap();
    assert!(
        warnings.len() == 1 && warnings[0].starts_with("discord.edit_interval_ms is retired: "),
        "{warnings:?}"
    );
    assert!(
        !Config::EXAMPLE_TOML.contains("[approval]"),
        "the template has no section"
    );
    let e = format!(
        "{:#}",
        Config::parse(&format!("{vault}\n[approval]\nchannels = [\"cli\"]\n")).unwrap_err()
    );
    assert!(e.contains("unknown field `approval`"), "{e}");
}

/// `[web] bind` is a loopback address or the config fails to load, since
/// the web UI has no auth yet (theseus-2fo). The owner's `127.0.0.1` and the
/// template's load unchanged.
#[test]
fn a_web_bind_off_loopback_fails_to_load() {
    let doc = |bind: &str| {
        format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[web]\nenabled = false\n\
                 bind = \"{bind}\"\nport = 7433\n"
        )
    };
    for ok in ["127.0.0.1", "127.0.0.2", "::1"] {
        Config::parse(&doc(ok)).unwrap_or_else(|e| panic!("{ok}: {e:#}"));
    }
    for bad in [
        "0.0.0.0",
        "192.168.1.20",
        "::",
        "localhost",
        "example.com",
        "",
    ] {
        let e = format!("{:#}", Config::parse(&doc(bad)).unwrap_err());
        assert!(
            e.contains(&format!("web.bind = {bad:?} is not a loopback address"))
                && e.contains("the web UI has no auth yet"),
            "{bad}: {e}"
        );
    }
    assert_eq!(Config::example().web.bind, "127.0.0.1");
}

/// `[web] dev_origin` (theseus-zab) is off unless set, and when set it is
/// a dev page on this machine or the config fails to load. A config
/// without it, as the owner's is, loads unchanged.
#[test]
fn a_dev_origin_is_off_by_default_and_a_page_on_this_machine() {
    let doc = |line: &str| {
        format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[web]\nenabled = true\n\
                 bind = \"127.0.0.1\"\nport = 7433\n{line}\n"
        )
    };
    assert_eq!(Config::parse(&doc("")).unwrap().0.web.dev_origin, None);
    assert_eq!(Config::example().web.dev_origin, None);
    assert_eq!(WebConfig::default().dev_origin, None);
    for ok in [
        "http://localhost:5173",
        "http://LocalHost:5173",
        "http://127.0.0.1:5173",
        "http://127.0.0.2:4173",
        "http://[::1]:5173",
    ] {
        let (cfg, _) = Config::parse(&doc(&format!("dev_origin = \"{ok}\"")))
            .unwrap_or_else(|e| panic!("{ok}: {e:#}"));
        assert_eq!(cfg.web.dev_origin.as_deref(), Some(ok));
    }
    for bad in [
        "https://localhost:5173",
        "http://localhost",
        "http://localhost:",
        "http://localhost:0",
        "http://localhost:70000",
        "http://localhost:5173/",
        "http://localhost:5173/ws",
        "http://user@localhost:5173",
        "http://evil.example:5173",
        "http://localhost.evil.example:5173",
        "http://0.0.0.0:5173",
        "http://192.168.1.20:5173",
        "http://::1:5173",
        "http://[::]:5173",
        "localhost:5173",
        "null",
        "",
    ] {
        let e = format!(
            "{:#}",
            Config::parse(&doc(&format!("dev_origin = \"{bad}\""))).unwrap_err()
        );
        // An address with a sign-in in it is not repeated.
        let said = match bad.contains('@') {
            true => "(a value, not shown)".to_string(),
            false => format!("{bad:?}"),
        };
        assert!(
            e.contains(&format!(
                "web.dev_origin = {said} is not a dev page's origin"
            )),
            "{bad}: {e}"
        );
    }
}

/// The fields that could carry a credential are the URLs: a user, a
/// password, or a query in one names its field, and such a note is never
/// kept as a copy (theseus-2fo). The template has none.
#[test]
fn a_url_that_could_carry_a_credential_is_named() {
    assert_eq!(Config::example().credential_in_url(), None);
    let with = |f: &dyn Fn(&mut Config)| {
        let mut c = Config::example();
        f(&mut c);
        c.credential_in_url()
    };
    assert_eq!(
        with(&|c| c.model.api_base = "https://user:pw@api.example.com".into()),
        Some("model.api_base".into())
    );
    assert_eq!(
        with(&|c| {
            c.providers.get_mut("zai").unwrap().api_base =
                "https://api.z.ai/api/anthropic?key=x".into()
        }),
        Some("providers.zai.api_base".into())
    );
    assert_eq!(
        with(&|c| c.telemetry.otlp_endpoint = Some("http://tok@127.0.0.1:4318".into())),
        Some("telemetry.otlp_endpoint".into())
    );
    assert_eq!(
        with(&|c| c.model.api_base = "https://api.anthropic.com/v1".into()),
        None
    );
}

/// `cache_ttl` (theseus-ev1) is "5m" or "1h", on a profile and on
/// `[model]`, whose implicit profile carries it. A profile that says
/// none inherits `[cache]`'s (theseus-ezeg): the raw profile keeps
/// none, and serializes none; any other value is refused.
#[test]
fn cache_ttl_is_five_minutes_or_an_hour_per_profile() {
    let on_sonnet =
        Config::EXAMPLE_TOML.replace("\n[profiles.glm]", "\ncache_ttl = \"1h\"\n\n[profiles.glm]");
    let (cfg, _) = Config::parse(&on_sonnet).unwrap();
    assert_eq!(cfg.profile("sonnet").unwrap().ttl(), CacheTtl::OneHour);
    assert_eq!(cfg.profile("glm").unwrap().ttl(), CacheTtl::FiveMinutes);
    assert_eq!(cfg.profile("default").unwrap().ttl(), CacheTtl::FiveMinutes);
    let text = toml::to_string(&cfg.profiles["glm"]).unwrap();
    assert!(!text.contains("cache_ttl"), "{text}");
    let text = toml::to_string(&cfg.profiles["sonnet"]).unwrap();
    assert!(text.contains("cache_ttl = \"1h\""), "{text}");

    // A 1-hour `[cache] ttl`: the default profile and every profile that
    // says none, sonnet's and glm's, cache for an hour.
    let on_model = Config::EXAMPLE_TOML.replace("\n[cache]\n", "\n[cache]\nttl = \"1h\"\n");
    let (cfg, _) = Config::parse(&on_model).unwrap();
    assert_eq!(cfg.profile("default").unwrap().ttl(), CacheTtl::OneHour);
    assert_eq!(cfg.profile("sonnet").unwrap().ttl(), CacheTtl::OneHour);
    assert_eq!(cfg.ttl_of("glm"), Some((CacheTtl::OneHour, "cache")));
    let wrong = Config::EXAMPLE_TOML.replace(
        "\n[profiles.glm]",
        "\ncache_ttl = \"10m\"\n\n[profiles.glm]",
    );
    let e = format!("{:#}", Config::parse(&wrong).unwrap_err());
    assert!(e.contains("cache_ttl") || e.contains("10m"), "{e}");
    assert_eq!(
        (CacheTtl::FiveMinutes.marker(), CacheTtl::OneHour.marker()),
        (
            serde_json::json!({"type": "ephemeral"}),
            serde_json::json!({"type": "ephemeral", "ttl": "1h"})
        )
    );
    assert!(CacheTtl::FiveMinutes < CacheTtl::OneHour);
}

/// `[aws.accounts.<id>]` (row 29, C1): an account is its 12 digits, its
/// key's two `[secrets]` entries, a region, and the regions a call may
/// name; a stand-in endpoint only on this machine. Anything else fails to
/// load, and the error says which. The template binds none.
#[test]
fn an_aws_account_names_its_id_its_key_and_its_regions() {
    assert!(
        Config::example().aws.is_empty(),
        "the template binds no account"
    );
    let with = |aws: &str| {
        Config::parse(&format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\
                 aws_access_key_id = \"op://v/k/notesPlain#AWS_ACCESS_KEY_ID\"\n\
                 aws_secret_access_key = \"op://v/k/notesPlain#AWS_SECRET_ACCESS_KEY\"\n\
                 other_key = \"op://v/o/f\"\n\n{aws}\n"
        ))
        .map(|(c, _)| c)
    };
    let ok = with("[aws.accounts.111122223333]\nregion = \"us-west-2\"").unwrap();
    let a = &ok.aws.accounts["111122223333"];
    assert_eq!(a.credentials, AwsCredentialNames::default());
    assert_eq!(a.allowed_regions(), ["us-west-2"]);
    assert_eq!(a.endpoint, None);
    let named = with(
        "[aws.accounts.444455556666]\nregion = \"eu-central-1\"\n\
             regions = [\"eu-central-1\", \"us-east-1\"]\n\
             credentials = { access_key_id = \"other_key\", secret_access_key = \"other_key\" }\n\
             endpoint = \"http://127.0.0.1:4566\"",
    )
    .unwrap();
    let a = &named.aws.accounts["444455556666"];
    assert_eq!(a.credentials.access_key_id, "other_key");
    assert_eq!(a.allowed_regions(), ["eu-central-1", "us-east-1"]);
    for (bad, says) in [
        ("[aws.accounts.home]\nregion = \"us-west-2\"", "12 digits"),
        (
            "[aws.accounts.11112222333]\nregion = \"us-west-2\"",
            "12 digits",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"us-west-2\"\n\
                 credentials = { access_key_id = \"nope\" }",
            "credentials.access_key_id = (a value, not shown) has no matching entry under [secrets]",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"US-West-2\"",
            "not a region's name",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"west\"",
            "not a region's name",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"us-west-2\"\nregions = [\"us-east-1\"]",
            "is not one of its regions: us-east-1",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"us-west-2\"\n\
                 endpoint = \"https://sts.us-west-2.amazonaws.com\"",
            "is not a stand-in on this machine",
        ),
        (
            "[aws.accounts.111122223333]\nregion = \"us-west-2\"\nprofile = \"default\"",
            "unknown field `profile`",
        ),
        ("[aws.accounts.111122223333]", "missing field `region`"),
        ("[aws]\nregion = \"us-west-2\"", "unknown field `region`"),
    ] {
        let e = format!("{:#}", with(bad).unwrap_err());
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// `[policy.aws]` (AWS design §3.9): a class (`read`, `write`, `run`), a
/// service, or a service and an operation, as aws.describe names them.
#[test]
fn policy_aws_takes_read_a_service_or_an_operation() {
    let cfg = policy_only(
        "[policy.aws]\nread = \"open\"\nwrite = \"notify\"\nrun = \"approve\"\nec2 = \"notify\"\n\
             \"s3:ListBuckets\" = \"approve\"\nresource-groups = \"open\"",
    )
    .unwrap();
    assert_eq!(cfg.policy.aws["read"], Posture::Open);
    assert_eq!(cfg.policy.aws["write"], Posture::Notify);
    assert_eq!(cfg.policy.aws["run"], Posture::Approve);
    assert_eq!(cfg.policy.aws["ec2"], Posture::Notify);
    assert_eq!(cfg.policy.aws["s3:ListBuckets"], Posture::Approve);
    assert!(policy_only("").unwrap().policy.aws.is_empty());
    for (bad, says) in [
        (
            "\"EC2\" = \"open\"",
            "is not a class (`read`, `write`, `run`), a service",
        ),
        ("\"s3:listBuckets\" = \"open\"", "is not a class"),
        ("\"s3:\" = \"open\"", "is not a class"),
        ("read = \"never\"", "open"),
    ] {
        let e = format!(
            "{:#}",
            policy_only(&format!("[policy.aws]\n{bad}")).unwrap_err()
        );
        assert!(e.contains(says), "{bad}: {e}");
    }
}

/// A `[policy.tools]` line loads for every tool: the toollets', and the
/// core's own, the web's, a task's, a wake's, and AWS's. Until row 29 a
/// config with the template's `task.create` or `wake.at` line uncommented
/// failed to load.
#[test]
fn a_policy_tools_line_loads_for_every_tool() {
    let names: Vec<String> = theseus_tools::default_registry()
        .all()
        .map(|t| t.name().to_string())
        .chain(crate::web::NAMES.map(String::from))
        .chain(crate::task::NAMES.map(String::from))
        .chain(crate::task_graph::tools::NAMES.map(String::from))
        .chain(crate::wake::NAMES.map(String::from))
        .chain(crate::routine_tool::NAMES.map(String::from))
        .chain(crate::project_tool::NAMES.map(String::from))
        .chain(crate::glide::NAMES.map(String::from))
        .chain(crate::extend::NAMES.map(String::from))
        .chain(crate::aws::NAMES.map(String::from))
        .chain(crate::google::NAMES.map(String::from))
        .chain(crate::sudo::NAMES.map(String::from))
        .collect();
    for n in &names {
        policy_only(&format!("[policy.tools]\n\"{n}\" = \"approve\""))
            .unwrap_or_else(|e| panic!("{n}: {e:#}"));
    }
    let e = format!(
        "{:#}",
        policy_only("[policy.tools]\n\"aws.nope\" = \"open\"").unwrap_err()
    );
    assert!(
        e.contains("is not a tool") && e.contains("aws.s3.list"),
        "{e}"
    );
}

/// Every key the code can read appears in the template (set or commented),
/// so a new field cannot be added without documenting it.
#[test]
fn example_template_mentions_every_key() {
    let built = toml::Value::try_from(Config::example()).unwrap();
    let mut missing = Vec::new();
    walk(&built, "", "", &mut |path, key| {
        // A map key such as `"fs.read"` appears quoted.
        if !Config::EXAMPLE_TOML.contains(&format!("{key} ="))
            && !Config::EXAMPLE_TOML.contains(&format!("\"{key}\""))
        {
            missing.push(path.to_string());
        }
    });
    // Optional fields that serialize as absent still need a commented line.
    for must in [
        "system =",
        "otlp_endpoint =",
        "headers_secret =",
        "[sudo]",
        "password = \"sudo_password\"",
        "[policy.mcp]",
        "default_persona =",
        "[personas.",
        "[broker.programs.",
        "[broker.secrets.",
        "posture =",
        "cache_ttl =",
        "caches =",
        "[aws.accounts.",
        "credentials =",
        "access_key_id =",
        "secret_access_key =",
        "region =",
        "regions =",
        "endpoint =",
        "[policy.aws]",
    ] {
        assert!(
            Config::EXAMPLE_TOML.contains(must),
            "template must document `{must}`"
        );
    }
    assert!(missing.is_empty(), "undocumented config keys: {missing:?}");
}

fn walk(v: &toml::Value, path: &str, key: &str, f: &mut dyn FnMut(&str, &str)) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let p = format!("{path}.{k}");
                walk(v, p.trim_start_matches('.'), k, f);
            }
        }
        _ => f(path, key),
    }
}

/// An origin is the operator's word on a catalog row or a provider, and no
/// word is refused for a model's or a host's own origin since the
/// restricted-origin rule went (2026-11-21); a word that is none of the four
/// still fails the load.
#[test]
fn any_origin_word_loads_on_a_row_or_a_provider() {
    use crate::catalog::{CatalogRow, ModelOrigin};
    for origin in [
        ModelOrigin::Us,
        ModelOrigin::Eu,
        ModelOrigin::Cn,
        ModelOrigin::Unknown,
    ] {
        let mut cfg = Config::example();
        cfg.catalog.insert(
            "glm-5.3".into(),
            CatalogRow {
                origin: Some(origin),
                ..Default::default()
            },
        );
        cfg.providers.insert(
            "dsproxy".into(),
            ProviderConfig {
                api_base: "https://api.deepseek.com/anthropic".into(),
                api_key_secret: "zai_api_key".into(),
                kind: ProviderKind::AnthropicMessages,
                timeouts: None,
                origin: Some(origin),
                plan: None,
                plans: Default::default(),
            },
        );
        cfg.validate()
            .unwrap_or_else(|e| panic!("{origin:?}: {e:#}"));
    }
    let toml = format!(
        "{}\n[catalog.\"glm-5.3\"]\norigin = \"china\"\n",
        Config::EXAMPLE_TOML
    );
    assert!(Config::from_toml(&toml).is_err());
}

#[test]
fn a_profiles_origin_reads_its_provider_its_model_and_the_catalog() {
    use crate::catalog::{Catalog, ModelOrigin};
    let toml = format!(
        "{}\n[profiles.disguised]\nprovider = \"zai\"\nmodel = \"claude-sonnet-5-5\"\n\
         [profiles.proxied]\nprovider = \"acme\"\nmodel = \"claude-sonnet-5-5\"\n\
         [profiles.vouched]\nprovider = \"acmeus\"\nmodel = \"claude-sonnet-5-5\"\n\
         [providers.acme]\napi_base = \"https://llm.acme.example/anthropic\"\n\
         api_key_secret = \"zai_api_key\"\n\
         [providers.acmeus]\napi_base = \"https://llm.acme.example/anthropic\"\n\
         api_key_secret = \"zai_api_key\"\norigin = \"us\"\n",
        Config::EXAMPLE_TOML
    );
    let cfg = Config::from_toml(&toml).unwrap();
    let catalog = Catalog::builtin();
    let o = |p: &str| cfg.profile_origin(p, &catalog);
    assert_eq!(o("sonnet"), ModelOrigin::Us);
    assert_eq!(o("glm"), ModelOrigin::Cn);
    // A Claude id on a host Theseus does not vouch for: nothing is guessed.
    assert_eq!(o("disguised"), ModelOrigin::Unknown);
    assert_eq!(o("proxied"), ModelOrigin::Unknown);
    assert_eq!(o("vouched"), ModelOrigin::Us);
    assert_eq!(o("nonesuch"), ModelOrigin::Unknown);
}

/// `max_wakes` is 20 in the default, the template and the kernel's limits; an
/// explicit value wins, and 0 is floored at 1 (theseus-o1h3f.8).
#[test]
fn max_wakes_defaults_to_twenty_everywhere() {
    let (t, w) = Config::parse(Config::EXAMPLE_TOML).unwrap();
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(t.kernel.max_wakes, 20);
    assert_eq!(t.kernel.to_kernel_config().wakes.max_wakes, 20);
    assert!(
        Config::EXAMPLE_TOML.contains("\nmax_wakes = 20 "),
        "the template names the default"
    );
    let with = |n: u32| {
        let doc =
            format!("[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\n[kernel]\nmax_wakes = {n}\n");
        Config::parse(&doc)
            .unwrap()
            .0
            .kernel
            .to_kernel_config()
            .wakes
            .max_wakes
    };
    assert_eq!(with(3), 3);
    assert_eq!(with(0), 1);
}

/// R6 (theseus-gyjyo.8): `[policy] external_text` and `[policy] external_programs` are gone, and
/// a config that names either fails to load, with a message that says what an item that seems to
/// steer brings now. A document with neither loads, and so does the template.
#[test]
fn external_text_and_external_programs_fail_to_load_saying_what_took_their_place() {
    for line in [
        "external_text = \"notify\"",
        "external_text = \"ask\"",
        "external_programs = [\"gh\"]",
    ] {
        let e = format!("{:#}", policy_only(line).unwrap_err());
        let key = line.split(' ').next().unwrap();
        assert!(
            e.contains(key) && e.contains("is told once, by its own name"),
            "{line}: {e}"
        );
    }
    policy_only("enforcement = \"notify\"").unwrap();
    // No *setting* of either key, commented or not. The template may still name
    // them in prose, and R10's upgrade note does: an operator who has one in his
    // config needs to read what replaced it (theseus-gyjyo.12).
    for l in Config::EXAMPLE_TOML.lines() {
        let t = l.trim_start_matches('#').trim_start();
        assert!(
            !t.starts_with("external_text") && !t.starts_with("external_programs"),
            "the template still sets a retired key: {l}"
        );
    }
}

/// The keys Jev's choice retired (route.v10, theseus-h66v4, row 6) load with a
/// one-line warning each and do nothing: the live config named three of them
/// before the row, and a refusal at load would have stopped the daemon.
#[test]
fn the_retired_routing_and_draft_keys_load_and_warn() {
    let text = "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n\
                [server]\ndrafts_dir = \"~/.cache/theseus/drafts\"\n\
                [routing]\nhigh_effort_confidence = 0.40\nmax_wait_ms = 300\n\
                [routing.classes.deep_coding]\nprofiles = [\"sonnet\", \"opus\"]\n\
                [routing.classes.trivial]\nprofiles = [\"haiku\"]\n";
    let (cfg, warnings) = Config::parse(text).unwrap();
    assert_eq!(cfg.routing.max_wait_ms, 300, "what stays still loads");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    let routing = warnings.iter().find(|w| w.contains("routing")).unwrap();
    for key in [
        "routing.high_effort_confidence",
        "routing.classes.deep_coding",
        "routing.classes.trivial",
    ] {
        assert!(routing.contains(key), "{routing}");
    }
    assert!(routing.contains("remove them"), "{routing}");
    assert!(
        routing.contains("retired in 1.0.4"),
        "the release that retires them: {routing}"
    );
    assert!(warnings.iter().any(|w| w.contains("[server] drafts_dir")));
    let (_, none) = Config::parse(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n[routing]\nmax_wait_ms = 300\n",
    )
    .unwrap();
    assert!(
        none.is_empty(),
        "no warning for a config with none: {none:?}"
    );
}

/// The restricted-origin rule's keys (deleted on the owner's word of
/// 2026-11-21) load with one plain line naming them and do nothing: an owner's
/// settings file written before still loads, whatever it set them to, and with
/// the flags off beside `follow_flags`, which used to refuse to start.
#[test]
fn the_retired_restricted_origin_keys_load_and_warn() {
    for (table, named) in [
        (
            "cn_models = \"never\"\nwait_ms = 4000\n",
            &[
                "content_based_security.cn_models",
                "content_based_security.wait_ms",
            ][..],
        ),
        (
            "session_flags = false\ncn_models = \"follow_flags\"\n",
            &["content_based_security.cn_models"][..],
        ),
        ("wait_ms = 0\n", &["content_based_security.wait_ms"][..]),
    ] {
        let text = format!(
            "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n[content_based_security]\n{table}"
        );
        let (_, warnings) = Config::parse(&text).unwrap_or_else(|e| panic!("{table}: {e:#}"));
        assert_eq!(warnings.len(), 1, "one line: {warnings:?}");
        for key in named {
            assert!(warnings[0].contains(key), "{}", warnings[0]);
        }
        assert!(warnings[0].contains("read and ignored"), "{}", warnings[0]);
    }
}
