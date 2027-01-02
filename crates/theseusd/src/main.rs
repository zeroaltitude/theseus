//! `theseusd`: the Theseus server.
//!
//! Startup order (serve first, theseus-qa0): read the service-account token,
//! load config, start resolving the secrets in the background, open the
//! store, run the kernel's startup, then serve the protocol on stdio
//! (`--stdio`) or a Unix socket (default). Nothing on that path waits for a
//! secret: each consumer waits for its own, and one that fails to resolve
//! never runs without it.
//!
//! The config is a file, or a note in the vault: `--config`, else
//! `THESEUS_CONFIG`, else `~/.theseus/theseus.toml` if it exists, else
//! `/etc/theseus/theseus.toml` (theseus-5aqz). A start whose config is in
//! the vault serves from the note's last-known-good copy and acts on it, when
//! the copy's digest is the one the daemon recorded in the store as it wrote
//! it (theseus-zmgb), and reads the vault once behind the socket, beside the
//! secrets (theseus-2fo); a changed note restarts the daemon onto the vault's
//! version. A start with no copy, or one edited since, reads the vault first,
//! and keeps the copy after serving.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::json;
use theseus_core::approval::{Client, Surface};
use theseus_core::aws::durable;
use theseus_core::config::{Lookup, NO_CONFIG};
use theseus_core::config_change::restart;
use theseus_core::config_copy::{self, Compared};
use theseus_core::config_gate::{self, ConfigGate};
use theseus_core::identity;
use theseus_core::secrets::{OpReader, Secret, SecretBoard, Waited};
use theseus_core::startup::{stop_phase, StartupLog};
use theseus_core::store::Store;
use theseus_core::{Config, Core};
use tokio::net::UnixListener;

use ending::Ended;

mod change_back;
mod ending;
mod init;
mod install;
mod logq;
mod mcp;
mod stdio;
mod stop_wait;
mod systemd;
mod web;

const AFTER_HELP: &str = "\
Running it:
  With no COMMAND, theseusd serves: it loads config, opens the store, and listens on the Unix
  socket and the web UI (http://127.0.0.1:7433/) while the secrets resolve from 1Password in
  the background. `theseus health` says whether they are resolving, ready, or failed; a turn,
  the Discord binding, and the GitHub check each wait for their own, and never run without it.
  It stays in the foreground; Ctrl-C stops it.

  export OP_SERVICE_ACCOUNT_TOKEN=...   the only secret allowed outside 1Password
  theseusd check                        prove the vault wiring, then exit
  theseusd config                       show the config actually loaded, and from where
  theseusd restore --from <wal dir>     rebuild the store from a WAL copy (daemon stopped)
  theseusd restore --from s3://<bucket>/durability/<deployment>/   ...or from what it shipped
  theseusd example-bindings             the Discord bindings file format
  theseusd                              serve (foreground); add & to background it
  THESEUS_LOG=debug theseusd            more detail (tracing filter syntax)
  theseusd --scratch --socket /tmp/dbg.sock --state-dir /tmp/dbg   a scratch instance beside a running one

Config source: --config, else THESEUS_CONFIG: a local TOML file, or the op:// reference of a
1Password note that holds it. With neither, the default lookup: ~/.theseus/theseus.toml if it
exists, else /etc/theseus/theseus.toml (scripts/setup.sh writes it). `theseusd check` and
`theseusd config` name the one in use. `theseusd example-config` prints a template; it is not
what the server runs with.";

#[derive(Parser, Debug)]
#[command(
    name = "theseusd",
    version,
    about = "Theseus server: config and secrets from 1Password, the turn kernel, the protocol on a Unix socket or stdio, and the localhost web UI.",
    after_help = AFTER_HELP
)]
struct Cli {
    /// Config source: a file path, or an op:// reference. With neither this nor THESEUS_CONFIG,
    /// ~/.theseus/theseus.toml if it exists, else /etc/theseus/theseus.toml.
    #[arg(long, env = "THESEUS_CONFIG")]
    config: Option<String>,

    /// File holding the 1Password service-account token (used when OP_SERVICE_ACCOUNT_TOKEN is unset).
    // Global, so `theseusd install --user --op-token-file F` works as well as
    // `theseusd --op-token-file F install --user` (theseus-w1nf): the install plan's hint
    // names the first.
    #[arg(long, env = "THESEUS_OP_TOKEN_FILE", global = true)]
    op_token_file: Option<String>,

    /// Speak the protocol on stdin/stdout instead of a socket (spawned by a client).
    #[arg(long)]
    stdio: bool,

    /// With --stdio: serve one run (`theseus --spawn ask`), whose client follows its later turns
    /// for at most SECS after its turn. Each result names what its turn left for later, and a wake
    /// due past that is said not to fire here.
    #[arg(long, value_name = "SECS", requires = "stdio")]
    one_shot: Option<u64>,

    /// Unix socket path; overrides [server].socket in config.
    #[arg(long, env = "THESEUS_SOCKET")]
    socket: Option<PathBuf>,

    /// State directory (store, spool); overrides [server].state_dir. Use with --socket
    /// to run a scratch instance beside a live daemon (the store is single-process).
    #[arg(long, env = "THESEUS_STATE_DIR")]
    state_dir: Option<PathBuf>,

    /// A scratch instance, for a try or a test beside a running one: it works with the keys it has, and stays off Discord. Without this, one that lacks a
    /// key Theseus needs answers nothing but which one, and how to give it (`theseus init --keys`).
    #[arg(long, env = "THESEUS_SCRATCH")]
    scratch: bool,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

impl Cli {
    /// What the flags every command takes name, for a program of the person's own that serves nothing.
    fn named(&self) -> init::steps::Named<'_> {
        init::steps::Named {
            config: self.config.as_deref(),
            token_file: self.op_token_file.as_deref(),
            state_dir: self.state_dir.as_deref(),
            socket: self.socket.as_deref(),
        }
    }
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Print the annotated config template (every parameter, set or commented with its default) and exit.
    ExampleConfig {
        /// For a new install: the same template, with the sandbox as the default only where this host can run it
        /// (the self-test runs a job here); a line on stderr says which and why. Existing installs are untouched.
        #[arg(long)]
        for_this_host: bool,
    },
    /// Load config, resolve every secret, report, and exit without serving.
    Check,
    /// Print the loaded config (TOML, secret references only, never values) and its source.
    Config {
        /// Print the config as a note of only what differs from the defaults: the secrets'
        /// references, every value that differs, and nothing else. It loads to the same config
        /// (theseus-vwar).
        #[arg(long)]
        sparse: bool,
        /// Print only what the settings lack of what Theseus needs, and how that is mended: nothing where they have it, or with
        /// --scratch. No secret is read. scripts/setup.sh asks it before it replaces an older Theseus.
        #[arg(long, conflicts_with = "sparse")]
        lacks: bool,
    },
    /// Print an annotated bindings file (the Discord guild, channel, and who may drive it) and exit.
    ExampleBindings,
    /// A guided first setup (issue 121): the bot's token as a reference, your name, a one-time code you send the bot
    /// in a direct message to bind you as the owner, then a config and a bindings file, checked. `theseus init` runs it.
    Init(Box<init::InitArgs>),
    /// Rebuild the store from a local WAL directory (or another store's directory) and exit.
    /// The source is only read; a store already in place is moved aside with --force, never deleted.
    Restore {
        /// A WAL directory (holding *.seg files), a store directory (holding wal/), or
        /// s3://<bucket>/durability/<deployment>/: what the durability tender shipped there.
        #[arg(long)]
        from: PathBuf,
        /// Move the existing store aside instead of refusing.
        #[arg(long)]
        force: bool,
        /// Repair the store in place instead: take each frame of its WAL that does not check
        /// whole from the copy at --from, keep every other byte, and keep the store it repairs
        /// aside (theseus-15g).
        #[arg(long, conflicts_with = "force")]
        repair: bool,
        /// From s3:// alone: bring back the settings and not the store, as they were at this time
        /// ("2026-12-31 19:00", an RFC 3339 time, or "now"). A file that is there is never written
        /// over: the copy's lies beside it, so the daemon may go on running.
        #[arg(long, value_name = "WHEN", conflicts_with_all = ["force", "repair"])]
        settings_at: Option<String>,
    },
    /// Install the daemon as a systemd service: --user (yours), or --separate (as its own
    /// user; needs root). Prints a plan; --apply performs it, --check compares, --remove undoes.
    Install(install::InstallArgs),
    /// Internal: the detached job wrapper (spawned by the kernel, never by hand).
    #[command(hide = true, disable_help_flag = true)]
    JobWrapper {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Internal: a hand, the job wrapper inside AWS (AWS design §3.3): run in the hand image, as
    /// Lambda's bootstrap or a Fargate task's command, never by hand.
    #[command(hide = true)]
    Hand,
}

/// In the environment of a start that must read the vault before serving,
/// whatever copy it finds (theseus-2fo): why, in words.
const VAULT_FIRST_ENV: &str = "THESEUS_CONFIG_VAULT_FIRST";

/// How a serving daemon ends.
enum Exit {
    Done,
    /// Become the same binary image with the same arguments, and this
    /// variable set: a restart onto the vault's changed note, or a start
    /// that must read the vault first.
    Exec(&'static str, String),
}

/// The commit this binary was built from, as a stamp in its own bytes: `theseus-root-install` reads it from a copy of
/// the program (and never runs it) to check a build is the one it was asked for (issue 22). The text is
/// `theseus-build-stamp:<commit>:`, and it is the **only** place that text is in this program: a second copy of the
/// prefix would be read as a malformed stamp. A test reads it back out of the built program with the helper's scanner.
#[used]
static BUILD_STAMP: &str = concat!("theseus-build-stamp:", env!("THESEUS_COMMIT"), ":");
/// The length of `theseus-build-stamp:`, so [`build_commit`] names no second copy of it (a test holds the number).
const STAMP_PREFIX_LEN: usize = 20;

/// The commit [`BUILD_STAMP`] names, which is `THESEUS_COMMIT` (empty outside a checkout).
fn build_commit() -> &'static str {
    &BUILD_STAMP[STAMP_PREFIX_LEN..BUILD_STAMP.len() - 1]
}

/// `example-config`: the template, or for a new install the template with the sandbox as this host can run it.
fn example_config(for_this_host: bool) -> Result<()> {
    if !for_this_host {
        return out(Config::EXAMPLE_TOML);
    }
    let (template, said) = theseus_core::sandbox::new_install::this_host();
    eprintln!("{said}");
    out(&template)
}

/// `config --lacks`: nothing for a scratch Theseus.
fn config_lacks(cli: &Cli) -> Result<()> {
    let lacks = init::lacks(&cli.named()).filter(|_| !cli.scratch);
    out(&lacks.unwrap_or_default())
}

fn main() -> Result<()> {
    let ended = run();
    // What was logged reaches stderr before an error that ends the start is printed, and before the process ends.
    logq::flush(logq::STOP_WAIT);
    ended
}

fn run() -> Result<()> {
    // An L1 job's init (17b): pid 1 of the job, started by its wrapper with
    // its spec on fd 3. First, before anything else: it stays one thread,
    // its stderr is the job's, and it keeps the umask its wrapper gave it.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == theseus_sandbox::INIT_ROLE)
    {
        theseus_sandbox::init_main();
    }
    // An MCP server in L1 (M7 43a): the board spawns this role, which holds
    // the server's init. As the init does, before anything else: it spawns
    // the init from this, its main thread, which lives as long as the server.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == theseus_kernel::mcp_l1::ROLE)
    {
        std::process::exit(theseus_kernel::mcp_l1::role_main());
    }
    // A file's conversion (theseus-c9l6): one request on stdin, its answer on
    // stdout, under the caps its parent set before the exec. First, before
    // anything else: no config, no runtime, one thread.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == theseus_files::convert::ROLE)
    {
        std::process::exit(theseus_files::convert::role_main());
    }
    // The start of every startup phase's clock (theseus-qa0).
    let origin = Instant::now();
    // The commit this binary was built from, a constant (theseus-9o5n):
    // health and `server.started` name it.
    theseus_core::set_commit(build_commit());
    // Before anything is created (theseus-wz2): the store, the spool and raw
    // job output, the config copy, and the socket are the operator's alone.
    // The operator's own umask is kept for a job's command and a tool's new
    // files in the workspace.
    theseus_kernel::umask::private();
    let cli = Cli::parse();
    // Logs go to stderr always; stdout may be the protocol stream. A daemon that serves hands each line to a queue
    // that a thread of its own writes (`logq`): the log never blocks the daemon, whatever stderr is. The commands
    // that run and end write it themselves, as they did.
    let logs = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("THESEUS_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .with_target(false);
    match cli
        .cmd
        .is_none()
        .then(logq::start_on_stderr)
        .and_then(Result::ok)
    {
        Some(queue) => logs.with_writer(queue).init(),
        None => logs.with_writer(std::io::stderr).init(),
    }

    // The commands that print or set up and end: no config is read (`init` writes one), no store, no daemon.
    match &cli.cmd {
        Some(Cmd::ExampleConfig { for_this_host }) => return example_config(*for_this_host),
        Some(Cmd::ExampleBindings) => return out(theseus_discord::EXAMPLE_BINDINGS),
        Some(Cmd::Init(args)) => init::main(args, &cli.named()),
        Some(Cmd::Config { lacks: true, .. }) => return config_lacks(&cli),
        _ => {}
    }
    if let Some(Cmd::JobWrapper { args }) = cli.cmd {
        // No config, no `op`, no runtime: the wrapper runs a command,
        // spools its result, and waits for what the command left running.
        // A broker's grant is in its environment, the job's, and a thread
        // copies the output to the spool with each granted value withheld
        // (theseus-l0d).
        let wa = theseus_kernel::job::parse_wrapper_args(args)?;
        return theseus_kernel::job::run_wrapper_process(&wa);
    }
    if let Some(Cmd::Hand) = cli.cmd {
        // No config, no store, no secrets: its spec is its whole input.
        std::process::exit(theseus_core::aws::hands::hand::main());
    }
    // Where the config comes from: `--config`, `THESEUS_CONFIG`, then the
    // operator's own file if it exists, then the machine's (theseus-5aqz).
    let lookup = theseus_core::config::find_config(cli.config.as_deref());
    if let Some(Cmd::Install(args)) = &cli.cmd {
        // No config, no secrets, no runtime: never on the start path. The
        // unit names the config the lookup found, so it reads that one
        // whatever the files are later.
        let globals = install::Globals {
            config: lookup.or_default().to_string(),
            op_token_file: cli.op_token_file.clone(),
            state_dir: cli.state_dir.clone(),
            socket: cli.socket.clone(),
            scratch: cli.scratch,
        };
        std::process::exit(install::run(args, &globals)?);
    }
    keep_name();
    if cli.cmd.is_none() {
        adopt_children();
        // Every file's conversion runs in a capped child of this very image
        // (theseus-c9l6), registered as the daemon's own: nothing runs now.
        theseus_files::convert::use_child(
            "/proc/self/exe".into(),
            spawn_owned,
            theseus_files::convert::Limits::DEFAULT,
        );
    }
    let stdio = cli.stdio;
    // Socket activation and sd_notify (theseus-r8yj): read once, here, while
    // this is still one thread and before any child exists, so the five
    // variables reach no job and nothing else can take the passed socket.
    // An init system set none of them for a start from a shell, and then
    // nothing below reports anything.
    let sd = systemd::Systemd::from_env()?;
    let restart = sd.for_restart()?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let exit = rt.block_on(daemon(cli, lookup, origin, sd));
    // The clean shutdown path has run, for a stop and a restart in place
    // alike (theseus-jo7f). The runtime's tasks go, and with them the store,
    // which closes (redb's close, logged by the index): each timed
    // (theseus-26r). A `--stdio` daemon's pipes are relayed by threads
    // outside the runtime (theseus-xbtr), so its drop waits for no read of
    // stdin, and the store closes before the process ends or the exec. A
    // restart used to shut the runtime down with a 500 ms bound instead: a
    // task that held the core past it kept the store open into the exec,
    // the stop's last checkpoint was lost, and the next image replayed the
    // run. A run of the daemon's own in L1 on the blocking pool (a self
    // build's gate) is ended once the tasks are gone, and the pool is waited
    // for at most `stop_wait::BOUND` (issue 63): the drop waited for it with
    // no bound.
    // An error ends the runtime through the same bounded end, then is returned.
    let exit = stop_wait::end_runtime(rt, exit)?;
    stop_phase("runtime dropped");
    // A thread outside the runtime that upgrades a `Weak` to the core for a
    // unit of work can be mid-unit now, and holds the store until the unit
    // ends (theseus-q0re4: nine handles, 2.5 ms after the drop, under load).
    // The stop waits for the store's close itself, bounded, instead of racing
    // that thread: it returns at once when nothing holds the store.
    theseus_store::leak::wait_closed(STORE_CLOSE_WAIT);
    let held = theseus_store::leak::holders();
    if held > 0 {
        // The stop's checkpoint is durable by itself, so the next start still
        // replays nothing; but redb never closes, and the holder should join.
        tracing::warn!(
            held,
            core = CORE.get().map_or(0, std::sync::Weak::strong_count),
            threads = %live_threads(),
            "stop: handles on the store outlived the runtime, so it is not closed (the stop's checkpoint was durable by itself)"
        );
    }
    if stdio {
        // What the core wrote last, the stop's answer included, reaches
        // stdout, before the process ends or the exec cuts a line short.
        stdio::flush(Duration::from_millis(500));
    }
    match exit {
        Exit::Done => Ok(()),
        // The same image, which serves the same pipes or socket.
        Exit::Exec(var, value) => exec_self(var, &value, &restart),
    }
}

/// How this start got its config.
enum Start {
    /// A file's text.
    File(String),
    /// The vault's note, read before serving: kept as the copy once serving.
    Vault(String),
    /// The last-known-good copy's text. The vault is read behind the
    /// socket: this read began at `began`, beside the secrets' `op inject`.
    Copy {
        text: String,
        first: tokio::task::JoinHandle<Result<String, String>>,
        began: Instant,
    },
}

#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
#[expect(clippy::too_many_lines, reason = "shape budget: split it")]
async fn daemon(cli: Cli, lookup: Lookup, origin: Instant, sd: systemd::Systemd) -> Result<Exit> {
    theseus_mcp::link::others_stay_with_ring();
    // Nothing named a config, and the lookup found neither file: the start
    // says where a config comes from (theseus-8d1b, theseus-5aqz).
    let Some(source) = lookup.source().map(str::to_string) else {
        anyhow::bail!(NO_CONFIG);
    };
    if cli.cmd.is_none() {
        // The socket daemon and `--stdio` both spawn job wrappers.
        tokio::spawn(reap_children());
    }
    let op = Arc::new(match OpReader::from_env(cli.op_token_file.as_deref()) {
        Ok(op) => op,
        // No vault (a container, CI, or anyone without 1Password;
        // theseus-n88g.1): a file config whose secrets are `env:` or `file:`
        // entries needs none, and any `op://` entry fails with this reason,
        // one consumer at a time, as `theseusd check` and health say.
        Err(e) if !source.starts_with("op://") => {
            tracing::info!(why = %format!("{e:#}"), "no 1Password access: only env: and file: secrets resolve");
            OpReader::absent(format!("{e:#}"))
        }
        Err(e) => {
            return Err(
                e.context("refusing to start without 1Password access: the config is in the vault")
            )
        }
    });
    let startup = Arc::new(StartupLog::new(origin));
    let in_vault = source.starts_with("op://");
    // A restart onto a change the owner approved left a marker (issue 22):
    // a start that serves reads it, before it reads the settings.
    let (mut watch, mut told) = (None, None);
    let config_file = theseus_core::config::expand(&source);
    if cli.cmd.is_none() && !cli.stdio && !in_vault {
        if let Some(change_back::Found { marker, begin }) =
            change_back::find(cli.state_dir.as_deref(), &config_file)
        {
            match begin {
                restart::Begin::Watch(p) => watch = Some((marker, p)),
                restart::Begin::Tell(p) => told = Some((marker, p)),
                restart::Begin::RollBackNow(p) if p.restart_only => {
                    anyhow::bail!("the approved plain restart never confirmed; leaving staged settings untouched. Review the pending restart before starting again.");
                }
                restart::Begin::RollBackNow(p) => {
                    let why = "the start onto the change never became healthy";
                    if let Some(exit) = change_back::go_back(&marker, p, why, &config_file) {
                        return Ok(exit);
                    }
                }
                restart::Begin::Refuse => anyhow::bail!(
                    "cannot read the pending restart record; refusing to load staged settings"
                ),
                restart::Begin::Normal => {}
            }
        }
    }
    // The copy is found before any config is read: in `--state-dir`, else ~/.theseus.
    let copy_path = in_vault.then(|| config_copy::path(cli.state_dir.as_deref()));
    let t = Instant::now();
    // A start that serves (the socket or `--stdio`) serves from the copy,
    // once the store says it is the daemon's (below); `check`, `config`, and
    // `restore` read the vault itself, as before.
    let vault_first = std::env::var(VAULT_FIRST_ENV).ok();
    let mut why_vault = vault_first.clone();
    let copy = match (&copy_path, &cli.cmd, &vault_first) {
        (Some(p), None, None) => match config_copy::read(p, &source) {
            Ok(c) => c,
            Err(why) => {
                tracing::warn!(copy = %p.display(), why = %why, "the config copy cannot serve this start; reading the vault first");
                why_vault = Some(format!("the copy was not used: {why}"));
                None
            }
        },
        _ => None,
    };
    let (mut cfg, start) = match copy {
        Some(c) => {
            for w in &c.warnings {
                tracing::warn!("{w}");
            }
            // The vault's word on the copy, read now, beside the secrets.
            let (reader, reference) = (op.clone(), source.clone());
            let began = Instant::now();
            let first = tokio::spawn(async move {
                config_gate::ReadNote::read_note(reader.as_ref(), &reference).await
            });
            (
                c.config,
                Start::Copy {
                    text: c.text,
                    first,
                    began,
                },
            )
        }
        None => {
            let loaded = Config::load_text(&source, &op).await;
            // The new settings do not load: go back to the ones before the change.
            // Taken only on a failure: a start that loads still watches for health.
            if let Err(e) = &loaded {
                if let Some((marker, p)) = watch.take() {
                    let why = format!("the new settings do not load: {e:#}");
                    if let Some(exit) = change_back::go_back(&marker, p, &why, &config_file) {
                        return Ok(exit);
                    }
                }
            }
            let (cfg, text) = loaded?;
            (
                cfg,
                if in_vault {
                    Start::Vault(text)
                } else {
                    Start::File(text)
                },
            )
        }
    };
    let from = match &start {
        Start::File(_) => "file",
        Start::Vault(_) => "vault",
        Start::Copy { .. } => "copy",
    };
    startup.record(
        "config",
        false,
        t,
        json!({"source": if in_vault { "vault" } else { "file" }, "from": from}),
    );
    // The floor keeps the token file, whether the flag or the environment
    // named it, the config's copy, and the config file itself: an `op://`
    // config has no file of its own, its copy is already here (theseus-3i6d1).
    cfg.op_token_file = op.token_file().map(std::path::Path::to_path_buf);
    cfg.config_copy = copy_path.clone();
    // `~` expanded here; the floor canonicalises it, as it does the other two.
    cfg.config_file = (!in_vault).then(|| theseus_core::config::expand(&source));
    // What `theseus lsp setup` left in the state folder, where the settings say nothing of language servers (issue 161).
    let settings = match &start {
        Start::File(t) | Start::Vault(t) | Start::Copy { text: t, .. } => t,
    };
    let in_use = state_dir_in_use(cli.state_dir.as_deref(), &mut cfg.clone());
    let servers = lsp_of_the_setup(settings, &in_use, &mut cfg);
    if let Some(Cmd::Config { sparse, .. }) = &cli.cmd {
        if *sparse {
            // A note of only what differs (theseus-vwar), cut from the text
            // this config was read from: `config` reads its source itself,
            // never the copy (above).
            let (Start::File(text) | Start::Vault(text)) = &start else {
                anyhow::bail!("config --sparse reads the config's source, never its copy");
            };
            out(&theseus_core::config::sparse_note(text)?)?;
            return Ok(Exit::Done);
        }
        let mut text = format!("# source: {source}{}\n", lookup.how());
        if let (Some(p), Start::Vault(note)) = (&copy_path, &start) {
            text.push_str(&format!("# copy: {}\n", copy_line(p, &source, note)));
        }
        if let Some(p) = servers {
            text.push_str(&format!(
                "# [lsp]: {}, from `theseus lsp setup`\n",
                p.display()
            ));
        }
        text.push_str(&toml::to_string_pretty(&cfg)?);
        out(&text)?;
        return Ok(Exit::Done);
    }
    // Resolved once, here, for the commands below that take the state dir:
    // `restore` writes the directory a start would read, so it must be the
    // directory a start would name, `~` and `$NAME` expanded.
    let state_dir = state_dir_in_use(cli.state_dir.as_deref(), &mut cfg);
    if let Some(Cmd::Restore {
        from,
        force,
        repair,
        settings_at,
    }) = &cli.cmd
    {
        let fetch: Arc<dyn theseus_core::secrets::Fetch> = op.clone();
        if let Some(when) = settings_at {
            let (at, aws) = (moment(when)?, restore_account(&cfg, (fetch, origin))?);
            let url = from.to_string_lossy();
            let said = durable::restore::settings_from_s3(&aws, &url, &state_dir, at).await?;
            out(&said)?;
            return Ok(Exit::Done);
        }
        restore(
            &cli,
            &cfg,
            &state_dir,
            from,
            *force,
            *repair,
            (fetch, origin),
        )
        .await?;
        return Ok(Exit::Done);
    }
    tracing::info!(source = %source, from, model = %cfg.model.model, "config loaded");
    // A scratch one may have the owner's settings, and his repository is not its to mend.
    cfg.landing.improve &= !cli.scratch;
    if !cli.scratch {
        cfg.lacks =
            theseus_core::config::needs::refusal(&cfg, &source, &init::mend(&source, &cli.named()));
    } else if cfg.discord.gateway_proxy.is_none() {
        // Its owner's bot answers in one place: a scratch one is on Discord only through a stand-in.
        cfg.discord.enabled = false;
    }
    let bound = cli.scratch || cfg.discord.bindings_path(&state_dir).exists();
    theseus_core::config::needs::settle(&mut cfg, bound);
    if let (Some(why), None) = (&cfg.lacks, &cli.cmd) {
        tracing::error!("{why}");
        // No turn would run, so Jev is asked nothing that would cost.
        cfg.judge.enabled = false;
    }

    // Serve first (FAST, §2): the secrets resolve in the background while
    // the store opens and the socket binds.
    let secrets = SecretBoard::for_config(&cfg.secrets, origin);
    // Health counts the daemon's own vault reads, and the retries keep the
    // day's ceiling over them (issue 44).
    secrets.count_from(op.reads());
    tokio::spawn(theseus_core::secrets::resolve_into(
        secrets.clone(),
        cfg.secrets.clone(),
        op.clone(),
    ));

    if let Some(Cmd::Check) = cli.cmd {
        check(
            &format!("{source}{}", lookup.how()),
            &cfg,
            &secrets,
            &state_dir,
        )
        .await?;
        return Ok(Exit::Done);
    }
    // The token is the exits' and the scrubber's to know too (issue 116); after `check`, whose count
    // is of the config's secrets.
    op.hold_token_on(&secrets);

    private_dir(&state_dir)?;
    // There before any job is, so that none can be the one that makes it (`lsp::own`).
    let servers = theseus_core::lsp::own::dir(&state_dir);
    if std::fs::symlink_metadata(&servers).is_ok_and(|m| !m.is_dir()) {
        tracing::warn!(dir = %servers.display(), "a link or a file, left as it is: `theseus lsp setup` needs a folder there");
    } else {
        private_dir(&servers)?;
    }
    // Who this Theseus is to another one (372), there before any job is: no mask covers a folder that comes later.
    let identity = match cli.scratch && cfg.server.identity_dir.is_none() {
        true => identity::Stand::None(
            "a scratch daemon has none, unless [server] identity_dir names a folder".into(),
        ),
        false => identity::start(&cfg),
    };
    // A panic aborts the release build (`panic = "abort"`): its hook first
    // writes what panicked beside the store, which the next start reports
    // (Review 2's consideration 1). Each mode of a state dir has its own file.
    let mode = if cli.stdio { "stdio" } else { "socket" };
    theseus_core::crash::install(&state_dir, mode);
    // The panic hook writes the log's queue first: the lines before a crash are the ones that say why.
    if let Some(queue) = logq::handle() {
        let before = std::panic::take_hook();
        std::panic::set_hook(logq::flushing(before, queue));
    }
    // The store is single-process. A spawned stdio server must not fight a
    // running daemon for the same directory, so stdio mode uses its own.
    // The name comes from `rpc::STORE_DIR_NAMES`, which is also what the
    // tool floor floors every name of: this resolution was an `if` here and
    // the floor held the literals `store` and `spool`, so under `--stdio`
    // the floor named a pair that was not in use and missed the pair that
    // was (theseus-0h9f3 L21). One list with two readers.
    let store_dir = theseus_core::rpc::store_dir(&state_dir, cli.stdio);
    private_dir(&store_dir)?;
    private_dir(&theseus_core::rpc::spool_dir(&store_dir))?;
    let t = Instant::now();
    let store = Store::open(&store_dir)?;
    let st = store.stats()?;
    let mut detail = json!({"last_position": st.last_position, "wal_bytes": st.wal_bytes, "segments": st.wal_segments, "replayed_into_index": st.replayed_into_index, "history_bytes": st.history_bytes, "index_repaired": st.index_repaired, "lock_wait_ms": st.lock_wait_us as f64 / 1000.0});
    // An index that was not a database, moved aside and built again from
    // the WAL (theseus-0b8): the store's open logged it, and the ledger's
    // `store.index_replaced` row follows once serving.
    if let Some(m) = &st.index_moved_aside {
        detail["index_moved_aside"] = json!(m.path);
    }
    // A torn tail the open cut: where, whether a whole frame followed it,
    // and how far the log was known synced (theseus-gt12, theseus-7nfj).
    if let Some(cut) = &st.cut {
        detail["cut"] = json!(cut);
    }
    // The index's terms are not whole (an older build wrote last): they are
    // built after serving, and until then the kernel reads every record
    // (theseus-lv2).
    if st.terms_pending {
        detail["terms_pending"] = json!(true);
    }
    startup.record("store", false, t, detail);
    tracing::info!(
        last_position = st.last_position,
        wal_bytes = st.wal_bytes,
        segments = st.wal_segments,
        frames = st.frames_appended,
        syncs = st.syncs,
        "store open"
    );
    // A copy acts at once only when it is the one the daemon wrote: its
    // digest is in the store (theseus-zmgb). One edited since, or one an
    // older build wrote, makes this start one that reads the vault first.
    if let Start::Copy { text, .. } = &start {
        if let Err(why) = config_copy::written_by_daemon(&store, text) {
            tracing::warn!(why = %why, "the config copy cannot serve this start; restarting to read the vault first");
            return Ok(Exit::Exec(
                VAULT_FIRST_ENV,
                format!("the copy was not used: {why}"),
            ));
        }
    }
    // Where the config came from, the note to keep as the copy once serving
    // (a read before serving), and the vault's read of the copy (a start
    // from it).
    let (gate, keep, check) = match start {
        Start::File(_) => (ConfigGate::file(&source), None, None),
        Start::Vault(text) => {
            let before = why_vault
                .clone()
                .unwrap_or_else(|| "there was no copy yet".to_string());
            let copy = copy_path
                .clone()
                .context("a vault config has a copy path")?;
            (
                ConfigGate::vault(&source, copy, origin, Instant::now(), before),
                Some(text),
                None,
            )
        }
        Start::Copy { text, first, began } => {
            let copy = copy_path
                .clone()
                .context("a vault config has a copy path")?;
            (
                ConfigGate::from_copy(&source, copy, text, origin),
                None,
                Some((first, began)),
            )
        }
    };
    let socket_path = cli.socket.clone().unwrap_or_else(|| cfg.socket_path());
    let bindings_path = cfg.discord.bindings_path(&state_dir);
    // SIGINT and SIGTERM alike are one clean stop (theseus-bv5, theseus-p7q),
    // registered here, before the core is built and long before anything is
    // served, for both the socket and `--stdio` (theseus-6mxq). The socket
    // daemon registered them after binding and spawning `after_serving`, so
    // a signal in that first moment after the `serving` line took its
    // default action: the daemon killed outright, no stopping row, no
    // checkpoint. A signal that lands now is held, and the serving loop
    // takes it at once. Not before the copy's check: an exec of this image
    // would lose a signal already taken.
    let signals = Signals::register()?;
    // Before any job can start: one born outside its group stays outside.
    theseus_core::cgroup::ready_group_at_start(
        cfg.tools.job_pids_max,
        cfg.tools.jobs_memory_percent,
    );
    // Records `providers`, `kernel`, and `core`, one after another.
    let core = Core::new(cfg, secrets, store, startup.clone(), gate)?;
    core.take_identity(identity);
    let _ = CORE.set(Arc::downgrade(&core));
    // The instruction files' start step (`after_serving`) has begun: a turn
    // that arrives before it ends waits for it.
    core.instructions_adopting();
    // The change this start is onto: wait for health and say so, or go back.
    if let Some((marker, p)) = watch.take() {
        tokio::spawn(core.clone().confirm_change(marker, p, socket_path.clone()));
    }
    // This start is the one after a rollback: it says so, once.
    if let Some((marker, p)) = told.take() {
        core.tell_rolled_back(&p);
        restart::finish(&marker, &p);
    }
    // The look at the vault's names is the daemon's: its own reader, its own token (issue 26).
    core.tools.look.set_vault(op.clone());
    // The items `vault.use`'s run form gave, read again and held before anything is served or
    // sent, so the exits mask them (issue 64).
    core.hold_vault_used().await;
    // No L1 job's view shows this daemon's socket (M4 17b).
    core.tools.sandbox.hide(socket_path.clone());
    if let Some((first, began)) = check {
        tokio::spawn(config_gate::check(core.clone(), op, Some(first), began));
    }

    // The harness loop and the continuation driver start once the socket
    // answers (`after_serving`); neither waits for Discord, whose posts are
    // in the outbox (theseus-q4v).
    tokio::spawn(core.clone().watch_secrets());

    if cli.stdio {
        tracing::info!("serving protocol on stdio");
        if sd.listener.is_some() {
            tracing::warn!(
                "systemd passed a listening socket and this daemon serves stdio: the passed \
                 socket is not used"
            );
        }
        // Its one client has a failed turn, and retries it if it wants: the
        // driver retries none (theseus-zqxv). Said before anything is served.
        core.runner.failed_turns.leave_to_the_client();
        // One run's daemon, when its client said so (theseus-mqxk).
        if let Some(secs) = cli.one_shot {
            core.outbox.one_shot.set(secs.saturating_mul(1000));
        }
        // SIGINT and SIGTERM stop a `--stdio` daemon as they do the socket
        // one (theseus-p7q): a supervisor's stop, or an MCP client's kill,
        // used to end it outright, with no stopping row and no checkpoint,
        // and the next open of `store-stdio` replayed the tail and repaired
        // the index. Registered before the core was built (`signals`).
        let Signals {
            mut sigint,
            mut sigterm,
        } = signals;
        // The `shutdown` method's wake, registered before anything is served,
        // as `serve_socket`'s is: `notify_waiters` wakes only the waiters
        // registered when it is called, and with no branch for it the daemon
        // answered `shutdown` and went on serving (theseus-yg1y). A restart
        // notifies it too, after asking: `Ended` tells the two apart.
        let stop = core.shutdown.notified();
        tokio::pin!(stop);
        stop.as_mut().enable();
        tokio::spawn(after_serving(core.clone(), keep, None, state_dir, mode));
        stdio::planted_hold(&core);
        stdio::planted_thread_hold(&core);
        let (stdin, stdout) = stdio::pipes()?.into_split();
        // The one client is whoever holds the pipes: the parent that spawned
        // this daemon.
        let parent = Some(std::os::unix::process::parent_id());
        let conn = core.clone().serve_connection(
            stdin,
            stdout,
            Client::new("stdio", Surface::Cli).with_pid(parent),
        );
        // READY at the same point the socket daemon says it: the one client's
        // connection is being served (theseus-r8yj). A `--stdio` daemon is
        // normally a spawned child and not an init system's service, but a
        // unit of `Type=notify` that ran one would otherwise wait out its
        // start timeout.
        sd.notify.ready("serving on stdio");
        let (ended, served) = tokio::select! {
            r = conn => {
                // Its client went away: the same stop as a signal's, its row
                // written and the outbox's sending stopped (issues 46, 51).
                let ended = Ended::of(&core, &sd.notify);
                core.stopping_as_the_client_left();
                (ended, r)
            }
            () = &mut stop => (Ended::asked(&core, &sd.notify), Ok(())),
            () = ending::restart_asked(&core) => (Ended::asked(&core, &sd.notify), Ok(())),
            _ = sigint.recv() => (Ended::on_signal(&core, &sd.notify, "SIGINT"), Ok(())),
            _ = sigterm.recv() => (Ended::on_signal(&core, &sd.notify, "SIGTERM"), Ok(())),
        };
        // The same end as the socket daemon's: the language servers'
        // connections end, the posts in flight settle (none, with no channel
        // bound), and the index is checkpointed.
        core.disconnect_lsp();
        core.finish_stop().await;
        flush_telemetry(&core).await;
        served?;
        return Ok(exit(ended));
    }

    // Only the socket daemon binds Discord, never `--stdio`: one gateway
    // connection per state dir, whose bindings file names its places.
    stop_wait::planted_own_job(&state_dir).await;
    // Where this start ends an install: it is the build that was put in and says so once healthy, or the one before, put back.
    core.landings_after_serving(socket_path.clone());
    let after_bind = after_serving(core.clone(), keep, Some(bindings_path), state_dir, mode);
    stdio::planted_hold(&core);
    stdio::planted_thread_hold(&core);
    let ended = serve_socket(core.clone(), socket_path, signals, after_bind, sd).await;
    stop_phase("serving loop ended");
    // The index tender gets SIGTERM and is never waited for (§9), unless this
    // is a restart in place, whose next image takes it over (roadmap row 51).
    core.stop_index_tender(ended.as_ref().is_ok_and(Ended::restarts));
    // The language servers' connections end; the servers, services of the machine's, run on (issue 143).
    core.disconnect_lsp();
    // The posts already sent settle within the stop's grace, and the index is
    // checkpointed after them (theseus-pfv).
    core.finish_stop().await;
    flush_telemetry(&core).await;
    stop_phase("telemetry flushed");
    Ok(exit(ended?))
}

/// How long a stopping daemon waits, after its runtime is dropped, for a thread
/// that holds the store to let go. A unit of work on such a thread is short;
/// a holder past this is a leak, named in the log.
const STORE_CLOSE_WAIT: Duration = Duration::from_secs(2);

/// How long a stopping daemon waits for telemetry's last batch.
const TELEMETRY_FLUSH: Duration = Duration::from_secs(1);

/// Telemetry's last batch as the daemon ends (§3.22): the traces still
/// waiting, and the metrics since the last interval. Bounded, so a receiver
/// that does not answer never holds a stop; with no endpoint, no wait.
async fn flush_telemetry(core: &Core) {
    let t = core.telemetry();
    if t.enabled() && !t.flush(TELEMETRY_FLUSH).await {
        tracing::warn!(
            "telemetry: its last batch was not sent within {} s; stopping without it",
            TELEMETRY_FLUSH.as_secs()
        );
    }
}

/// Print a subcommand's output. A reader that went away (`theseusd config |
/// head`) ends it quietly, as a closed pipe ends `cat`, instead of panicking
/// (theseus-gi7). The signal stays ignored: the daemon must never die of a
/// client that disconnects mid-write.
fn out(text: &str) -> Result<()> {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        r => Ok(r?),
    }
}

/// What the journal says a restart is for: one the owner approved on a
/// settings card (its reference is the change's marker, which a plain restart
/// and the return to the settings before an unhealthy change share), or the
/// vault's changed config note, which is the only other thing that asks for one.
fn restart_words(asked: Option<&theseus_protocol::ConfigRestart>) -> &'static str {
    match asked {
        Some(r) if r.reference.starts_with(restart::REF_PREFIX) => {
            "restarting onto the change to the settings the owner approved (or for the \
             restart they asked for, or back onto the settings before an unhealthy change)"
        }
        _ => "restarting onto the vault's changed config note",
    }
}

/// How the daemon ends: a restart onto the vault's changed note execs the
/// same image, marked so it never restarts again.
fn exit(ended: Ended) -> Exit {
    match ended {
        // A restart onto a change to the settings carries its marker's path.
        Ended::Restart(r) if r.reference.starts_with(restart::REF_PREFIX) => Exit::Exec(
            restart::CHANGE_ENV,
            r.reference
                .trim_start_matches(restart::REF_PREFIX)
                .to_string(),
        ),
        Ended::Restart(r) => Exit::Exec(
            config_gate::RESTARTED_ENV,
            serde_json::to_string(&r).unwrap_or_default(),
        ),
        Ended::Stop => Exit::Done,
    }
}

/// Where `theseus lsp setup` set the language servers up, their program is brought up to this build's (issue 161): `theseus-lspd
/// update`, beside this program or in `~/.local/bin`, which asks nothing, stops nothing, and replaces only what the setup wrote.
/// An install that is no script's (a landing's) has no other moment for it.
fn language_servers_program(state: &Path) {
    use theseus_core::lsp::own;
    const BROKER: &str = "theseus-lspd";
    use theseus_kernel::children;
    let beside = std::env::current_exe().map(|p| p.with_file_name(BROKER));
    let placed = theseus_core::config::expand_home("~/.local/bin").join(BROKER);
    let mut programs = beside.into_iter().chain([placed]);
    let Some(program) = programs
        .find(|p| p.is_file())
        .filter(|_| own::dir(state).join(own::SUMS).is_file())
    else {
        return;
    };
    let state = state.to_path_buf();
    tokio::spawn(async move {
        let mut cmd = tokio::process::Command::new(&program);
        cmd.arg("update")
            .env("THESEUS_STATE_DIR", &state)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = children::spawn(children::Kind::Owned, || cmd.spawn(), |c| c.id());
        let out = match child {
            Ok(c) => c.wait_with_output().await,
            Err(e) => Err(e),
        };
        match out {
            Ok(o) => {
                let said = [o.stdout, o.stderr].concat();
                tracing::info!(said = %String::from_utf8_lossy(&said).trim(), "the language servers' program");
            }
            Err(e) => tracing::warn!(error = %e, "the language servers' program was not looked at"),
        }
    });
}

/// `[lsp]` as `theseus lsp setup` left it in the state folder `state`, put into `cfg` where the settings' own text says nothing
/// of it (issue 161); the file it came from. One that does not read is a warning and no language server, never a failed start.
fn lsp_of_the_setup(settings: &str, state: &Path, cfg: &mut Config) -> Option<PathBuf> {
    use theseus_core::lsp::own;
    if own::said(settings) {
        return None;
    }
    match own::read(state) {
        Ok(Some(lsp)) => {
            cfg.lsp = lsp;
            Some(own::dir(state).join(own::FILE))
        }
        Ok(None) => {
            cfg.lsp_unsaid = true;
            None
        }
        Err(e) => {
            tracing::warn!("the language servers' settings are not used: {e:#}; mend that file, or move it away and run `theseus lsp setup`");
            None
        }
    }
}

/// The state dir in use, **folded into the config** so that
/// `Config::state_dir()` reads the flag too (theseus-3i6d1, the floor
/// review's F2): `--state-dir`, or `THESEUS_STATE_DIR` through the same field,
/// else `[server].state_dir` as the TOML left it.
///
/// It is written back because the daemon is the only place that knows the
/// flag, and the config is what the other readers already have: the gate's
/// floor (`toolrun::build_runtime`, which keeps the store, the spool, the
/// bindings file and `<state_dir>/AGENTS.md` behind the owner's approval),
/// `project_context::block`, which reads that same `AGENTS.md` live into
/// session block 3, and `TurnRunner::state_root`, which puts `personas/<name>`
/// under it. Nothing here copies the value anywhere; it moves the flag into
/// the field those readers use.
///
/// The value is `Config::state_dir()`, i.e. **expanded**: a leading `~` (alone
/// or before `/`) is `$HOME`, and each `$NAME` or `${NAME}` is that variable's
/// value (`config::expand_with`). What does not resolve stays as written (an
/// unset variable, `~user`, `${NAME:-x}`, an unclosed `${`), and the result is
/// not expanded again. Not done, on purpose: a `~` or `$` anywhere but where
/// that says, command substitution, globbing, and `.` or `..` collapsing.
/// The flag reaches the daemon unexpanded when a shell did not do it (a quoted
/// argument, `THESEUS_STATE_DIR` in a unit's environment).
///
/// Call it **once, before the first command that takes the directory**:
/// `restore`, `check` and a start read it from here. Two other places read the
/// flag without going through it, and neither is the same expression:
/// `config_copy::path`, which is needed before any config is read and so
/// expands the flag itself, the same way; and `install`, which writes a unit
/// for another process and resolves the flag against its own cwd, `~` only.
/// A new reader of `--state-dir` belongs here, or on that list with its reason.
fn state_dir_in_use(flag: Option<&Path>, cfg: &mut Config) -> PathBuf {
    if let Some(d) = flag {
        cfg.server.state_dir = d.to_string_lossy().into_owned();
    }
    cfg.state_dir()
}

/// `dir`, the operator's alone (theseus-wz2): made 0700, with any parent it
/// lacks, or tightened when it is open to anyone else, as an older build
/// left the state dir (0775), the store, and the spool (0755). Only the group
/// and other bits go. A tightening that fails is a warning: the store still
/// serves, and the operator sees why.
fn private_dir(dir: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    let mode = std::fs::metadata(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .permissions()
        .mode()
        & 0o7777;
    if mode & 0o077 != 0 {
        let tight = mode & !0o077;
        match std::fs::set_permissions(dir, std::fs::Permissions::from_mode(tight)) {
            Ok(()) => tracing::info!(
                dir = %dir.display(),
                from = %format!("{mode:04o}"),
                to = %format!("{tight:04o}"),
                "tightened: Theseus's state is the operator's alone"
            ),
            Err(e) => tracing::warn!(
                dir = %dir.display(),
                mode = %format!("{mode:04o}"),
                error = %e,
                "could not tighten: other users may read Theseus's state"
            ),
        }
    }
    Ok(())
}

/// Become the same binary image with the same arguments, and `var` set
/// (theseus-2fo): the pid, the terminal, and any supervisor stay the same.
/// `/proc/self/exe` is this image even after an install renamed a newer
/// binary over its path. Returns only if the exec failed, or if a signal came
/// while the restart was under way: that is a stop, and the next start takes
/// up the change this restart was onto.
fn exec_self(var: &str, value: &str, restart: &systemd::Restart) -> Result<()> {
    use std::os::unix::process::CommandExt;
    if ending::signalled() {
        tracing::info!("a signal came during the restart in place: stopping, not restarting");
        return Ok(());
    }
    let mut args = std::env::args_os();
    let arg0 = args.next().unwrap_or_else(|| "theseusd".into());
    tracing::info!(var, "exec /proc/self/exe with the same arguments");
    let mut cmd = std::process::Command::new("/proc/self/exe");
    cmd.arg0(arg0).args(args).env(var, value);
    restart.prepare(&mut cmd);
    // The exec keeps this process's umask, 077 by now: the operator's rides
    // in the environment (theseus-wz2).
    if let Some(u) = theseus_kernel::umask::operator() {
        cmd.env(theseus_kernel::umask::ENV, theseus_kernel::umask::format(u));
    }
    // The queue is this process's: what it holds is written before the image is replaced.
    logq::flush(logq::STOP_WAIT);
    let err = cmd.exec();
    Err(anyhow::Error::new(err).context("restarting: exec of /proc/self/exe failed"))
}

/// A serving daemon adopts a job's orphans (theseus-z4b): as a child
/// subreaper, it is where a job's descendant goes when the job kills its own
/// wrapper, instead of init, and it reaps them. The socket daemon and
/// `--stdio` alike (theseus-6uo). Set before any thread starts. After an exec restart, which keeps the pid
/// and so every child, the flag is set again and the children are learned
/// again: a live child whose command line is a wrapper's is that job's
/// wrapper, and any other is an orphan.
/// A converter's child (theseus-c9l6), registered as one its starter waits
/// for, so the reaper never takes its status.
fn spawn_owned(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use theseus_kernel::children;
    children::spawn(children::Kind::Owned, || cmd.spawn(), |c| Some(c.id()))
}

fn adopt_children() {
    use theseus_kernel::children;
    if let Err(why) = children::adopt() {
        tracing::warn!(error = %why, "not a child subreaper: a job that kills its own wrapper leaves orphans to init");
    }
    let found = children::relearn();
    if found != children::Relearned::default() {
        tracing::info!(
            wrappers = found.wrappers,
            tenders = found.tenders,
            orphans = found.orphans,
            zombies = found.zombies,
            "children kept across the restart"
        );
    }
}

/// How often the reaper sweeps without a SIGCHLD.
const SWEEP_EVERY: Duration = Duration::from_secs(10);

/// The core, once built: the reaper hands it each wrapper that a signal
/// ended, to learn whether the wrapper had reported (theseus-6uo). Weak: a
/// static that owned the core kept it, and the store, past the runtime, so
/// the index was never closed and every start repaired it (theseus-8ni).
static CORE: std::sync::OnceLock<std::sync::Weak<Core>> = std::sync::OnceLock::new();

/// Reap what this daemon holds (theseus-z4b): each job wrapper, and each
/// orphan it adopted, once it exits. Woken by SIGCHLD, which every child's
/// exit sends to its parent, and every `SWEEP_EVERY` besides. A sweep waits
/// only for pids it names, never for tokio's `op` processes, which tokio
/// waits for (`children`). tokio gives each listener of a signal its own
/// wake, so this one takes nothing from tokio's. A wrapper that a signal
/// ended goes to the core, which says whether it was lost (theseus-6uo); one
/// reaped before the core is built waits for it.
#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
async fn reap_children() {
    use std::os::unix::process::ExitStatusExt;
    let mut signalled: Vec<(u32, String, i32)> = Vec::new();
    use tokio::signal::unix::{signal, SignalKind};
    let mut sigchld = match signal(SignalKind::child()) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!(error = %e, "no SIGCHLD listener: children are reaped every {} s", SWEEP_EVERY.as_secs());
            None
        }
    };
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + SWEEP_EVERY, SWEEP_EVERY);
    loop {
        match tokio::task::spawn_blocking(theseus_kernel::children::sweep).await {
            Ok(swept) => {
                for (pid, job, status) in &swept.wrappers {
                    tracing::debug!(pid, job = %job, status = %status, "reaped a job wrapper");
                    if let Some(sig) = status.signal() {
                        signalled.push((*pid, job.clone(), sig));
                    }
                }
                for (pid, status) in &swept.orphans {
                    tracing::info!(pid, status = %status, "reaped an orphan a job left");
                }
                // A tender's exit goes to its supervisor, which starts the
                // next (roadmap row 51). Before the core is built there is
                // none: the supervisor finds no tender, and starts one.
                if let Some(core) = CORE.get().and_then(std::sync::Weak::upgrade) {
                    for (pid, name, status) in swept.tenders {
                        if name == theseus_core::tender::NAME {
                            core.index.exited(pid, status);
                        }
                    }
                }
            }
            Err(e) => tracing::warn!(error = %e, "the reaper's sweep failed"),
        }
        if let Some(core) = CORE.get().and_then(std::sync::Weak::upgrade) {
            for (pid, job, sig) in signalled.drain(..) {
                core.wrapper_signalled(pid, &job, sig);
            }
        }
        tokio::select! {
            _ = async {
                match &mut sigchld {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
            _ = tick.tick() => {}
        }
    }
}

/// The names of the threads still alive (`/proc/self/task/*/comm`), counted:
/// after the runtime is dropped, the ones left are who holds the store.
fn live_threads() -> String {
    let mut names: std::collections::BTreeMap<String, usize> = Default::default();
    if let Ok(dir) = std::fs::read_dir("/proc/self/task") {
        for t in dir.flatten() {
            let comm = std::fs::read_to_string(t.path().join("comm")).unwrap_or_default();
            *names.entry(comm.trim().to_string()).or_default() += 1;
        }
    }
    names
        .into_iter()
        .map(|(n, c)| format!("{n}x{c}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// A daemon that restarted itself is the image `/proc/self/exe`, which the
/// kernel names `exe` (theseus-2fo). Give it back its own name, before any
/// thread starts, so `ps`, `pgrep theseusd`, and `pkill theseusd` still find
/// it. A job wrapper, exec'd the same way, keeps `exe`.
fn keep_name() {
    if !std::fs::read_to_string("/proc/self/comm").is_ok_and(|c| c.trim_end() == "exe") {
        return;
    }
    let arg0 = std::env::args_os().next();
    let Some(name) = arg0
        .as_deref()
        .map(std::path::Path::new)
        .and_then(|p| p.file_name())
    else {
        return;
    };
    // The kernel keeps 15 bytes of a name.
    let mut name = name.to_string_lossy().into_owned();
    while name.len() > 15 {
        name.pop();
    }
    if let Err(e) = std::fs::write("/proc/self/comm", &name) {
        tracing::warn!(error = %e, "could not restore the process name after the restart");
    }
}

/// What `theseusd config` says of the copy: whether it matches the vault's note.
fn copy_line(path: &std::path::Path, reference: &str, vault: &str) -> String {
    let at = path.display();
    match config_copy::read(path, reference) {
        Ok(None) => {
            format!("none at {at} yet: the next start reads the vault first, then keeps one")
        }
        Err(why) => format!("{at} is not used ({why}): the next start reads the vault first"),
        Ok(Some(c)) => match config_copy::compare(&c.text, vault) {
            Compared::Same => format!("{at} matches the vault's note"),
            Compared::Comments => format!(
                "{at} differs from the vault's note only in comments or formatting: the next \
                 start confirms it and rewrites it"
            ),
            Compared::Changed(tables) => format!(
                "{at} differs from the vault's note in {}: a start from it restarts onto the \
                 vault's version",
                tables.join(", ")
            ),
        },
    }
}

/// A first start keeps the note it read as the last-known-good copy, once
/// serving (theseus-2fo), with its digest in the store (theseus-zmgb): never
/// a note with a credential in a URL.
fn keep_copy(core: &Core, text: &str) {
    let Some(path) = core.cfg.config_copy.clone() else {
        return;
    };
    let kept = match core.cfg.credential_in_url() {
        Some(field) => {
            tracing::warn!(field = %field, "no config copy is kept: this field carries a credential in its URL, so every start reads the vault first");
            format!("no copy is kept, since {field} carries a credential in its URL")
        }
        None => match config_copy::keep(&core.store, &path, &core.config_gate.reference(), text) {
            Ok(()) => {
                tracing::info!(copy = %path.display(), "config copy kept for the next start");
                "the copy is kept for the next start".to_string()
            }
            Err(e) => {
                tracing::warn!(copy = %path.display(), error = %format!("{e:#}"), "the config copy could not be written");
                format!("the copy could not be written ({e:#})")
            }
        },
    };
    core.config_gate.append_detail(&kept);
}

/// `theseusd check`: every secret resolves, or the check fails naming each
/// one that did not and why. It waits for the first round, as serving does not.
/// The secrets from outside the vault are named with their sources
/// (theseus-n88g.1). Then L1's self-test, on demand (theseus-gyin): `/bin/true`
/// in L1 over the view a job of a daemon on `state` gets, and its verdict. L1
/// is not required, so a failed self-test is said, and fails nothing. Last,
/// what background work sees here: pressure, and whether the state's disk
/// honours I/O priorities (theseus-tood).
async fn check(source: &str, cfg: &Config, secrets: &Arc<SecretBoard>, state: &Path) -> Result<()> {
    if let Some(why) = &cfg.lacks {
        anyhow::bail!("{why}");
    }
    secrets.settle_all().await;
    let st = secrets.status();
    if !st.failed.is_empty() {
        anyhow::bail!(
            "{} secret(s) failed to resolve:\n  {}",
            st.failed.len(),
            st.failed
                .iter()
                .map(|f| format!("{}: {}", f.name, f.error))
                .collect::<Vec<_>>()
                .join("\n  ")
        );
    }
    github_token_report(secrets.get(&cfg.github.token_secret), cfg.github.warn_days).await;
    // What a job may be handed, and the keys that stay the harness's own
    // (theseus-gh7): read from the config alone.
    let broker = theseus_core::broker::Broker::new(&cfg.broker, secrets.clone(), None);
    let kept = theseus_core::broker::harness_only(cfg, &broker);
    // Over the view a job of a daemon on this config gets, resolved by the
    // floor itself: `sandbox_for` takes no directory, so the self-test cannot
    // run over a state dir the runtime is not using. This call passed
    // `state` -- `state_dir_in_use`'s value **before** canonicalization,
    // where `build_runtime` canonicalized -- so a symlinked or `..`-bearing
    // `--state-dir` made `theseusd check` report a view no job had
    // (theseus-0h9f3; the owner's word of 2026-11-11 11:34 took the
    // parameter away). `state` is still what the pressure line reads below.
    let l1 = theseus_core::toolrun::sandbox_for(cfg).self_test().await;
    // The secrets from outside the vault, by name and source; the vault
    // stays the recommended source (theseus-n88g.1).
    let outside = st
        .outside_vault_words()
        .map(|w| format!("{w}; the vault is the recommended source\n"))
        .unwrap_or_default();
    let calendars: String = theseus_core::google::calendar_check(cfg, secrets)
        .await
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    // The owner's own instruction file: which version is accepted, read
    // from the store's log, and what the next start does.
    let store_dir = theseus_core::rpc::store_dir(&cfg.state_dir(), false);
    let own = theseus_core::project_context::own_file::check_line(
        &store_dir,
        &cfg.state_dir()
            .join(theseus_core::project_context::USER_FILE),
    );
    // The context files the settings name, on the same records: by count.
    let held = theseus_core::project_context::held::check_line(
        &store_dir,
        &theseus_core::project_context::held::paths(cfg),
    )
    .map(|l| format!("{l}\n"))
    .unwrap_or_default();
    out(&format!(
        "ok: config loaded from {source}; {}\n{outside}{calendars}{}\n{}\nL1: the self-test {}\n{}\n{own}\n{held}",
        resolved_words(&st),
        kept.line(),
        // Which killer features are on, and what a scratch one goes without.
        theseus_core::features::of(cfg, None).line,
        theseus_protocol::sandbox::launch_words(&l1),
        theseus_store::pressure::words(state)
    ))
}

/// `check`'s secrets, from a settled board: how many resolved, in how long,
/// by what method, and their names.
fn resolved_words(st: &theseus_protocol::SecretsStatus) -> String {
    format!(
        "{} secret(s) resolved in {} ms ({}): {}",
        st.ready.len(),
        st.settled_ms.unwrap_or(0),
        st.method
            .as_deref()
            .filter(|m| !m.is_empty())
            .unwrap_or("nothing to fetch"),
        st.ready.join(", "),
    )
}

/// The projections and connections a daemon warms once the socket answers,
/// in this order, each off the start path (`after_serving`'s, kept apart
/// for its length).
fn warm_after_serving(core: &Arc<Core>) {
    // The ontology's snapshot, by one META prefix scan (theseus-8kk.1): a
    // compile reads it from memory.
    core.warm_ontology();
    // DEFCON (issue 87): its cache, by one META read, so the footer says its level from the first reply; then its
    // tender (the window's signal rows, the floor, the judge, decay and the ledger walk), two seconds on.
    core.defcon_after_serving();
    core.warm_forecasts();
    core.warm_persona();
    core.warm_threads();
    // The tool use the ledger holds, for the loaded sets (theseus-7m7w.2).
    core.warm_tools_use();
    // Their modes and plans, from the ledger (theseus-lyxy).
    core.warm_modes();
    // The daemon's memory (theseus-9lxe): a trim after work and a quiet
    // stretch, and the import's catalog dropped after an idle one.
    core.tend_memory_after_serving();
    core.sample_last_lines_after_serving();
    // The panels a stop cut off between their last report and their end (issue 156).
    core.end_panels_after_serving();
    // Recall's labels (M6 30b), by one scan of their scope, so a turn's
    // recall reads them from memory.
    core.warm_labels();
    // Jev's connections (theseus-ddbi): opened now and kept warm, so a
    // fresh daemon's first message pays no connection setup on route.v1's
    // request, and nothing on the start path touches the network.
    core.warm_judge();
    // Jev's tool pick (issue 144): one call once Jev's key has resolved, so the first turn's pick is as fast as
    // later ones.
    core.warm_picks();
    // The task claims that hold (39b), by one read of the task records, so
    // the driver's due pass frees a lapsed lease from memory.
    core.warm_leases();
    // The embedded packs' text against `[privacy] sensitive_names`, once
    // (theseus-oejh3).
    core.check_pack_text_after_serving();
    // Google Workspace's account check, the `google.check` phase (the Google
    // design §2.2), when `[google]` names an account.
    core.google_after_serving();
    // The owner's login shell's toolchain (theseus-v4cj), once, under a
    // 2 s deadline.
    core.login_env_after_serving();
    // The signing door and the key's preset (issue 79), when `[signing]`
    // names a key: gpg asked where the agent is, the door bound, the mask told.
    core.signing_after_serving();
    // The work hosts (issue 87), when `[work_hosts]` lists any: the private agent started with
    // their keys, and each host probed once in the background. No job is sent.
    core.hosts_after_serving();
    // Rex (issue 83), when `[rex.servers]` names a server to watch: its events followed, and a stuck
    // pane told to the owner once. Nothing with none named.
    core.rex_after_serving();
}

/// The owner's own instruction file's first start (`Core::own_file_first_start`).
/// When not even the record that the first start happened is written, the
/// daemon says so in one line and serves on: nothing of the file is carried,
/// and nothing in this run accepts it by itself.
fn own_file_first_start(core: &Arc<Core>) {
    if let Err(e) = core.own_file_after_serving() {
        tracing::error!(error = %e,
            "your own instruction file: this first start could not be recorded, so none of it is carried and this run accepts nothing by itself; `theseus own-file accept` accepts a version");
    }
    // The standing records that were in force when they were retired, offered to him once as lines of that file.
    core.standing_offer_after_serving();
    // The holds that conversation labels put on trusted repositories end here (build 316).
    core.let_repositories_go();
}

/// The first of what runs once the socket answers: the ladder's warm read
/// begun, then the serving rows. The ladder (M5 26a): each pack's mode, read
/// once the socket answers, and the adoptions it lacks written then, never on
/// the start path. Begun first, on the blocking pool: until it has read, every
/// pack is off, so the steps after it that write (the
/// own file's first start passes the store's barrier) would hold a fresh
/// daemon's first message out of routing.
fn serving_begins(core: &Arc<Core>, serving: u64) {
    // What is done once for a store, a moment after this: old sessions and steps sorted (issues 164, 165).
    core.once_after_serving();
    tracing::info!(serving_ms = serving / 1000, "serving");
    core.warm_ladder();
    core.announce_serving(serving);
    language_servers_program(&core.cfg.state_dir());
}

/// What works by itself at night or by the week, with Jev or a model: not for a Theseus that lacks one of the four things it needs.
fn nightly_after_serving(core: &Arc<Core>) {
    if core.cfg.lacks.is_some() {
        return;
    }
    // The learning ledger's nightly report (M5 25c), never within 10
    // minutes of this start, and nothing with the judge off.
    core.learn_after_serving();
    core.dream_after_serving();
    // People's nightly sweep (theseus-j8qb), at the same hour.
    core.people_sweep_after_serving();
    // The ontology's nightly sweep (theseus-63tfk), at the learning hour, and once
    // after a start; nothing with `[ontology] sweep` off.
    core.onto_sweep_after_serving();
    // The owner card's weekly proposals (theseus-slvl.6), at the same hour, until done.
    core.card_tenders_after_serving(); // and its live questions in the owner's DM (theseus-6f8t0)
}

/// What runs once the socket answers: the kernel's startup report and the
/// start path's phases in the ledger (one frame), the kernel's counts in the
/// log, the index tender (the socket daemon's, row 51), and the GitHub token
/// check once its secret resolves. The network and every fsync but the
/// kernel's one stay off the start path (§9).
///
/// Then the actors: the harness loop, the driver, telemetry, the web UI,
/// Discord (`bindings`: the socket daemon only), and the GitHub check. A
/// copy the daemon wrote acts at once (theseus-zmgb). `keep` is a note read
/// before serving, kept as the copy now.
async fn after_serving(
    core: Arc<Core>,
    keep: Option<String>,
    bindings: Option<PathBuf>,
    state_dir: PathBuf,
    mode: &'static str,
) {
    let serving = core.startup_log.us(Instant::now());
    serving_begins(&core, serving);
    // The crash file the last run left, if it panicked: said and kept.
    core.report_crash(&state_dir, mode);
    // A test's planted panic (a debug build's `THESEUS_TEST_PANIC`).
    theseus_core::crash::planted("after_serving");
    stdio::planted_slow_after_serving().await;
    // The owner's own instruction file: at the first start of a store that
    // has accepted no version, what is on disk is accepted, once.
    own_file_first_start(&core);
    // What the store's open left unchecked, the WAL's history, is checked
    // now, in the background (theseus-8ni).
    core.check_store_history();
    // The ledger rows from before the hash chain, pinned once by a digest
    // (theseus-bmkxk).
    core.pin_ledger_history_after_serving();
    // The index's terms, when an older build wrote last: built now, in the
    // background, never before serving (theseus-lv2).
    core.build_store_terms();
    // Raw job output no result will absorb goes, now and every hour
    // (theseus-2ij).
    core.sweep_spool_after_serving();
    // The temporary blob files a dead writer left mid-write, once
    // (theseus-vipg).
    core.sweep_blobs_after_serving();
    nightly_after_serving(&core);
    if let Some(text) = keep {
        keep_copy(&core, &text);
    }
    let k = core.kernel_status();
    tracing::info!(
        admission_ceiling = k.admission_ceiling,
        executions = ?k.executions_by_state,
        actions = ?k.actions_by_state,
        quarantined = k.quarantined_completions,
        "kernel"
    );
    // The outbox's index, read once the socket answers, so that no answer and
    // no turn waits for it (theseus-q4v).
    let outbox = core.outbox.clone();
    tokio::task::spawn_blocking(move || outbox.warm());
    warm_after_serving(&core);
    // The index tender (roadmap row 51; M6 §2.2), started once the socket
    // answers, never before, and by the socket daemon alone (`bindings` is
    // its): a `--stdio` daemon serves `store-stdio` for one client.
    if bindings.is_some() {
        tokio::spawn(core.index.clone().run());
        // Its gauges (M6 §2.13), each metrics interval, while telemetry has
        // an endpoint and `[index]` is on.
        core.sample_index_after_serving();
        // The durability tender (AWS step 15), for the account that ships
        // the store: 2 s after serving, once its account's check passes.
        core.tend_durability_after_serving();
    }
    // The MCP servers `[mcp.servers]` attaches (M7 36b), each started now,
    // never before serving: their stored lists were offered from the start.
    core.mcp.start();
    // The daemon's own cgroup, readied for its jobs if systemd delegated it
    // (theseus-a5nv): asked once, as late after serving as the tender starts.
    let tools = &core.cfg.tools;
    theseus_core::cgroup::find_after_serving(
        core.startup_log.clone(),
        tools.job_pids_max,
        tools.jobs_memory_percent,
    );
    // The harness loop (heartbeat reconciler, wrapper notify socket) and the
    // driver (continuation turns: job results, confirms, restarts). Both
    // write to the disk at once, and a write beside the socket's `bind` can
    // wait on the same journal commit: theseus-qa0 measured `bind` at 11 ms
    // instead of 1 when it did.
    tokio::spawn(theseus_core::harness::run(core.clone()));
    // The Discord binding's future is made before the driver starts, and
    // spawned below: making it tells the core that places are to be named, so
    // the driver leaves the work in them queued until they are.
    let discord =
        bindings.map(|path| theseus_discord::run(core.clone(), core.cfg.discord.clone(), path));
    tokio::spawn(theseus_core::harness::drive(core.clone()));
    tokio::spawn(core.clone().install_telemetry());
    // Each bound AWS account's check (row 29, C1): its key from the board,
    // then `sts:GetCallerIdentity`, which must name the account (AWS design
    // §3.10). Its calls fail closed until it passes.
    if let Some(aws) = core.tools.aws.clone() {
        let log = core.startup_log.clone();
        // `[policy.aws]`'s keys against the catalog (theseus-snhr): the
        // loader checked their form alone. Each key that names no service
        // or operation is warned of, once, and named in health.
        let keys: Vec<String> = core.cfg.policy.aws.keys().cloned().collect();
        tokio::spawn(async move {
            let phase = log.begin("aws.check", true, Instant::now());
            let began = Instant::now();
            let unknown = aws.check_policy_keys(keys).await;
            let policy_ms = began.elapsed().as_millis() as u64;
            let mut detail = aws.check_all().await;
            detail["policy_check_ms"] = policy_ms.into();
            if !unknown.is_empty() {
                detail["unknown_policy_keys"] = unknown.into();
            }
            log.end(phase, detail);
        });
        // The budget's reconcile and reads, and GuardDuty's usage (C2), each
        // once its account's check has passed.
        core.tend_aws_after_serving();
        // The completion queue's poller (step 40): idle until a hands group
        // is open, then a long poll while one is.
        core.poll_hands_after_serving();
    }
    if let Some(discord) = discord {
        core.post_restart_notice();
        if core.cfg.web.enabled {
            let (bind, port) = (core.cfg.web.bind.clone(), core.cfg.web.port);
            let web_core = core.clone();
            tokio::spawn(async move {
                if let Err(e) = web::serve(web_core, &bind, port).await {
                    tracing::error!(error = %e, "web UI failed; protocol socket unaffected");
                }
            });
        }
        // The MCP server (step 41b): bound once its key resolves.
        if core.cfg.mcp_server.enabled {
            mcp::start(core.clone());
        }
        // The servers it is paired with (374): each tried at its address, and listened for where the settings say so.
        theseus_core::partners::start(&core);
        tokio::spawn(discord);
    }
    let name = core.cfg.github.token_secret.clone();
    let t0 = Instant::now();
    let phase = core.startup_log.begin("github.check", true, t0);
    let detail = match core.secrets.settle(&name).await {
        Waited::Ready(token) => {
            let waited_ms = t0.elapsed().as_millis() as u64;
            let mut d = github_token_report(Some(token), core.cfg.github.warn_days).await;
            d["secret"] = json!(name);
            d["waited_ms"] = json!(waited_ms);
            d
        }
        Waited::Failed(why) => {
            tracing::warn!(secret = %name, error = %why, "GitHub token check skipped: its secret did not resolve");
            json!({"secret": name, "outcome": "failed", "error": why})
        }
        Waited::Absent | Waited::Resolving => json!({"secret": name, "outcome": "unconfigured"}),
    };
    core.startup_log.end(phase, detail);
}

/// SIGINT and SIGTERM, each registered once, before the core is built
/// (theseus-6mxq): from then on either is a clean stop, never the signal's
/// default action. tokio holds a signal that lands before its `recv`.
struct Signals {
    sigint: tokio::signal::unix::Signal,
    sigterm: tokio::signal::unix::Signal,
}

impl Signals {
    fn register() -> Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        let heard = Self {
            sigint: signal(SignalKind::interrupt())?,
            sigterm: signal(SignalKind::terminate())?,
        };
        ending::remember_signals()?;
        Ok(heard)
    }
}

/// The soft open-files limit toward the hard one (at most 65,536), and the connection ceiling
/// under it (theseus-7vtp).
fn raise_limits(core: &Core) {
    let ((soft, hard), now) = theseus_core::conns::raise_nofile();
    let ceiling = theseus_core::conns::ceiling_for(core.cfg.server.max_connections, now);
    core.conns.set(ceiling, now, hard);
    tracing::info!(
        soft_before = soft,
        soft = now,
        hard,
        ceiling,
        "open files limit; connection ceiling"
    );
}

/// A debug build's plant, `THESEUS_TEST_ACCEPT_ERRORS=N`: each of the first
/// N accepts fails as a full descriptor table does.
#[cfg(debug_assertions)]
fn planted_accept_error(left: &std::sync::atomic::AtomicU64) -> Option<std::io::Error> {
    use std::sync::atomic::Ordering::Relaxed;
    left.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1))
        .ok()
        .map(|_| std::io::Error::from_raw_os_error(libc::EMFILE))
}

/// Serve one accepted client on its own task, its place under the ceiling
/// held until it ends.
fn serve_client(
    core: &Arc<Core>,
    stream: tokio::net::UnixStream,
    held: theseus_core::conns::Held,
    conn_id: u64,
) {
    // Who connected, for the log: the peer's pid, as the socket says it
    // (`SO_PEERCRED`).
    let pid = stream.peer_cred().ok().and_then(|c| c.pid());
    let (r, w) = stream.into_split();
    let core = core.clone();
    let client = format!("sock#{conn_id}");
    tracing::info!(client = %client, pid = ?pid, "client connected");
    tokio::spawn(async move {
        let _held = held;
        // The socket is mode 0600: whoever connects is the CLI; the core reads
        // the process behind it when an answer asks (theseus-5rvss).
        let cli = Client::new(client.clone(), Surface::Cli)
            .with_pid(pid.and_then(|p| u32::try_from(p).ok()));
        if let Err(e) = core.serve_connection(r, w, cli).await {
            tracing::warn!(client = %client, error = %e, "connection ended with error");
        } else {
            tracing::info!(client = %client, "client disconnected");
        }
    });
}

/// Serve the protocol socket; `after_bind` starts once the socket answers.
#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
async fn serve_socket(
    core: Arc<Core>,
    path: PathBuf,
    signals: Signals,
    after_bind: impl std::future::Future<Output = ()> + Send + 'static,
    sd: systemd::Systemd,
) -> Result<Ended> {
    let t = Instant::now();
    // The socket systemd passed, or one bound here (theseus-r8yj). A passed
    // socket is systemd's: its path is not ours to unlink at the stop.
    let passed = sd.listener.is_some();
    let listener = match sd.listener {
        Some(l) => UnixListener::from_std(l).context("adopting the socket systemd passed")?,
        None => bound_socket(&path).await?,
    };
    core.startup_log
        .record("socket", false, t, serde_json::json!({"activated": passed}));
    tracing::info!(socket = %path.display(), activated = passed, secrets = %core.secrets.status().summary(), "serving protocol; localhost only, file permissions are the auth");
    // READY, at the one honest point: the listener is up, so a client that
    // connects from here on is served. Nothing before this line answers.
    sd.notify.ready(&format!("serving on {}", path.display()));
    // WATCHDOG, only where the unit asked for one (`WatchdogSec=`): none of
    // the units this binary installs does.
    if let Some(every) = sd.notify.watchdog_every() {
        let notify = sd.notify.clone();
        tracing::info!(
            every_ms = every.as_millis(),
            "telling systemd the daemon is alive"
        );
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                notify.watchdog();
            }
        });
    }
    tokio::spawn(after_bind);

    raise_limits(&core);
    let accept_errors = theseus_core::conns::AcceptErrors::new("socket");
    #[cfg(debug_assertions)]
    let planted = std::sync::atomic::AtomicU64::new(
        std::env::var("THESEUS_TEST_ACCEPT_ERRORS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    );

    let mut conn_id: u64 = 0;
    // Registered once, before the loop: `notify_waiters` wakes only the
    // waiters registered when it is called, so a stop that lands while the
    // loop is taking a connection would otherwise be missed.
    let stop = core.shutdown.notified();
    tokio::pin!(stop);
    stop.as_mut().enable();
    // SIGINT and SIGTERM alike (theseus-bv5). SIGTERM is systemd's stop,
    // `kill`'s default, and most supervisors' signal; it used to kill the
    // daemon outright, its socket left behind. Each was registered once,
    // before the core was built (`Signals`), so one that lands before the
    // loop, or while it takes a connection, waits for it.
    let Signals {
        mut sigint,
        mut sigterm,
    } = signals;
    let ended = loop {
        tokio::select! {
            (stream, _) = theseus_core::conns::accept_until_ok(&accept_errors, || async {
                // A debug build's plant: its first N accepts fail as a full table does.
                #[cfg(debug_assertions)]
                if let Some(e) = planted_accept_error(&planted) {
                    return Err(e);
                }
                listener.accept().await
            }) => {
                let held = match core.conns.admit() {
                    Ok(held) => held,
                    Err(ceiling) => {
                        tracing::debug!(ceiling, "connection refused at the ceiling");
                        theseus_core::conns::turn_away(stream, ceiling);
                        continue;
                    }
                };
                conn_id += 1;
                serve_client(&core, stream, held, conn_id);
            }
            // A restart in place rings both of these: `Ended` tells it from a
            // stop, and tells the init system of a stop alone.
            () = &mut stop => break Ended::asked(&core, &sd.notify),
            () = ending::restart_asked(&core) => break Ended::asked(&core, &sd.notify),
            _ = sigint.recv() => break Ended::on_signal(&core, &sd.notify, "SIGINT"),
            _ = sigterm.recv() => break Ended::on_signal(&core, &sd.notify, "SIGTERM"),
        }
    };
    // A socket this daemon bound is this daemon's to remove; one systemd made
    // belongs to its socket unit, which keeps it across the daemon's restart.
    if !passed {
        let _ = std::fs::remove_file(&path);
    }
    Ok(ended)
}

/// The socket this daemon binds for itself, when systemd passed none: the
/// stale-socket check, the bind, and the permissions that are the auth. Its
/// own function so `serve_socket` stays under the shape limit.
async fn bound_socket(path: &std::path::Path) -> Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        // A stale socket from a previous run; if something is listening, fail rather than steal it.
        if tokio::net::UnixStream::connect(path).await.is_ok() {
            anyhow::bail!(
                "another theseusd is already listening on {}",
                path.display()
            );
        }
        std::fs::remove_file(path)?;
    }
    let listener =
        UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(listener)
}

/// `theseusd restore`: refuse while a daemon serves this store, then rebuild
/// it, or repair it from a copy (`--repair`, theseus-15g), or rebuild it
/// from what the durability tender shipped (`--from s3://…`, step 16).
async fn restore(
    cli: &Cli,
    cfg: &Config,
    state_dir: &std::path::Path,
    from: &std::path::Path,
    force: bool,
    repair: bool,
    vault: (Arc<dyn theseus_core::secrets::Fetch>, Instant),
) -> Result<()> {
    let socket = cli.socket.clone().unwrap_or_else(|| cfg.socket_path());
    if tokio::net::UnixStream::connect(&socket).await.is_ok() {
        anyhow::bail!(
            "a theseusd is serving on {}; stop it first (`theseus shutdown`): the store is single-process",
            socket.display()
        );
    }
    private_dir(state_dir)?;
    if let Some(url) = from.to_str().filter(|f| f.starts_with("s3://")) {
        if repair {
            anyhow::bail!("--repair takes a local copy of the store, not an s3:// URL");
        }
        return restore_s3(cfg, url, state_dir, &socket, force, vault).await;
    }
    if repair {
        let r = theseus_core::restore::repair(from, state_dir)?;
        let mut text = format!("repaired {} frame(s) from {}:\n", r.patched.len(), r.from);
        for p in &r.patched {
            text.push_str(&format!(
                "  segment {} at offset {}: {} bytes, positions {} to {}\n",
                p.segment, p.offset, p.bytes, p.first, p.last
            ));
        }
        text.push_str(&format!(
            "{} conversation(s) and task(s), last position {}\ninto {}\nthe store it repaired is kept at {}\n\
             start theseusd to serve it; the ledger's last row is store.restored\n",
            r.sessions, r.last_position, r.into, r.moved_aside
        ));
        return out(&text);
    }
    let r = theseus_core::restore::restore(from, state_dir, force)?;
    let mut text = restore_lines(&r);
    text.push_str("start theseusd to serve it; the ledger's last row is store.restored\n");
    out(&text)
}

/// `theseusd restore --from s3://<bucket>/durability/<deployment>/` (step
/// 16): the account's key from the vault, then the fetch and the local
/// restore, in the account's restore session.
async fn restore_s3(
    cfg: &Config,
    url: &str,
    state_dir: &std::path::Path,
    socket: &std::path::Path,
    force: bool,
    vault: (Arc<dyn theseus_core::secrets::Fetch>, Instant),
) -> Result<()> {
    let aws = restore_account(cfg, vault)?;
    let r =
        durable::restore::from_s3(&aws, url, state_dir, socket, force, &Default::default()).await?;
    let mut text = durable::restore::lines(&r);
    text.push_str(&restore_lines(&r.restore));
    text.push_str(&durable::restore::after_lines(&r));
    text.push_str("start theseusd to serve it; the ledger's last row is store.restored\n");
    out(&text)
}

/// The AWS accounts a restore reads in, their keys on the way from the vault.
fn restore_account(
    cfg: &Config,
    (fetch, origin): (Arc<dyn theseus_core::secrets::Fetch>, Instant),
) -> Result<Arc<theseus_core::aws::Aws>> {
    let secrets = SecretBoard::for_config(&cfg.secrets, origin);
    tokio::spawn(theseus_core::secrets::resolve_into(
        secrets.clone(),
        cfg.secrets.clone(),
        fetch,
    ));
    theseus_core::aws::Aws::from_config(&cfg.aws, secrets)
        .context("the config binds no AWS account, so there is no bucket to restore from")
}

/// `--settings-at`'s time, in this machine's zone.
fn moment(when: &str) -> Result<u64> {
    let (now, zone) = (
        theseus_protocol::now_unix_ms(),
        theseus_kernel::TimeZone::system(),
    );
    if when == "now" {
        return Ok(now);
    }
    let day = theseus_kernel::when::parse_calendar(when, now, &zone);
    let at = day.unwrap_or_else(|| theseus_core::wake::parse_at(when));
    let at = at.map_err(anyhow::Error::msg)?;
    anyhow::ensure!(at <= now, "{when:?} is still to come: give the day too");
    Ok(at)
}

/// A local restore's lines: what it restored, what it cut, and where.
fn restore_lines(r: &theseus_core::restore::RestoreReport) -> String {
    let mut text = format!(
        "restored {} segment(s): {} frames, {} records, last position {}\n",
        r.segments, r.frames, r.records, r.last_position
    );
    if r.truncated_bytes > 0 {
        text.push_str(&format!(
            "cut a torn final frame of {} bytes (a write the source never finished)\n",
            r.truncated_bytes
        ));
    }
    // A whole frame after the cut, which no mark made a refusal of
    // (theseus-7nfj): the source's last batch, torn before its sync.
    if let Some((cut, whole)) = r.cut.and_then(|c| c.whole_after.map(|w| (c, w))) {
        text.push_str(&format!(
            "  from position {} at offset {} of segment {}; a whole frame followed it (offset {}, \
             position {}), and no frame's mark said position {} was synced (known synced to {}): \
             a batch torn before its sync, or rot in the source's last batch, which no frame can \
             prove\n",
            cut.position,
            cut.offset,
            cut.segment,
            whole.offset,
            whole.first,
            cut.position,
            cut.synced_to
        ));
    }
    text.push_str(&format!(
        "{} conversation(s) and task(s), {} node(s), {} ledger row(s)\nfrom {}\ninto {}\n",
        r.sessions, r.nodes, r.ledger_rows, r.from, r.into
    ));
    if let Some(a) = &r.moved_aside {
        text.push_str(&format!("the store that was there is kept at {a}\n"));
    }
    text.push_str(
        "no identity key comes with a copy: where this machine has none, the next start makes one, and other servers \
         take it for a stranger's until they are paired with it again\n",
    );
    // Where its time went (theseus-byu).
    let phases: Vec<String> = r
        .phases_ms
        .iter()
        .map(|(name, ms)| format!("{name} {ms:.1}"))
        .collect();
    text.push_str(&format!("phases, ms: {}\n", phases.join(" · ")));
    text
}

/// Log when the GitHub token expires; warn loudly when close. Never fatal.
/// Returns what it found, for the startup phase.
#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
async fn github_token_report(token: Option<Secret>, warn_days: i64) -> serde_json::Value {
    let Some(tok) = token else {
        return json!({"outcome": "unconfigured"});
    };
    let t0 = Instant::now();
    let found = theseus_core::github::token_status(&tok).await;
    let check_ms = t0.elapsed().as_millis() as u64;
    match found {
        Ok(st) => {
            let login = st.login.clone().unwrap_or_else(|| "?".into());
            let detail = json!({"outcome": "ok", "login": login, "days_left": st.days_left, "check_ms": check_ms});
            match st.days_left {
                Some(d) if d <= warn_days => tracing::warn!(
                    login = %login,
                    expires_at = %st.expires_at.clone().unwrap_or_default(),
                    days_left = d,
                    "GitHub token expires soon; rotate it in 1Password"
                ),
                Some(d) => tracing::info!(
                    login = %login,
                    expires_at = %st.expires_at.clone().unwrap_or_default(),
                    days_left = d,
                    fine_grained = st.fine_grained,
                    "GitHub token ok"
                ),
                None => tracing::info!(login = %login, "GitHub token ok (no expiry reported)"),
            }
            detail
        }
        Err(e) => {
            tracing::warn!(error = %e, "could not check GitHub token; continuing");
            json!({"outcome": "error", "error": format!("{e:#}"), "check_ms": check_ms})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flag and the environment name the token file through one field,
    /// which `OpReader` records and the floor keeps (theseus-8az).
    #[test]
    fn the_token_file_comes_from_the_flag_or_the_environment() {
        let flag = Cli::try_parse_from(["theseusd", "--op-token-file", "/x/flag"]).unwrap();
        assert_eq!(flag.op_token_file.as_deref(), Some("/x/flag"));
        std::env::set_var("THESEUS_OP_TOKEN_FILE", "/x/env");
        let env = Cli::try_parse_from(["theseusd"]).unwrap();
        std::env::remove_var("THESEUS_OP_TOKEN_FILE");
        assert_eq!(env.op_token_file.as_deref(), Some("/x/env"));
    }

    /// The flag and the environment name the state dir through one field too,
    /// and the daemon folds it into the config, so `Config::state_dir()` is
    /// what the gate's floor and `project_context` both read (theseus-3i6d1,
    /// the floor review's F2). Without the fold the floor took the store's
    /// directory and block 3 took the TOML's: two directories, one hold over
    /// the wrong file. This test is the one that goes red if the fold is
    /// deleted -- the core-side test can set the field by hand.
    #[test]
    fn the_state_dir_flag_is_folded_into_the_config() {
        let cli = Cli::try_parse_from(["theseusd", "--state-dir", "/x/flag"]).unwrap();
        assert_eq!(cli.state_dir.as_deref(), Some(Path::new("/x/flag")));
        let mut cfg = Config::example();
        cfg.server.state_dir = "/x/toml".into();
        assert_eq!(
            state_dir_in_use(cli.state_dir.as_deref(), &mut cfg),
            PathBuf::from("/x/flag")
        );
        assert_eq!(
            cfg.state_dir(),
            PathBuf::from("/x/flag"),
            "every reader of the config sees the dir in use"
        );

        std::env::set_var("THESEUS_STATE_DIR", "/x/env");
        let env = Cli::try_parse_from(["theseusd"]).unwrap();
        std::env::remove_var("THESEUS_STATE_DIR");
        let mut cfg = Config::example();
        cfg.server.state_dir = "/x/toml".into();
        assert_eq!(
            state_dir_in_use(env.state_dir.as_deref(), &mut cfg),
            PathBuf::from("/x/env")
        );
        assert_eq!(cfg.state_dir(), PathBuf::from("/x/env"));

        // No flag: the TOML's value, untouched, and still the same one value.
        let bare = Cli::try_parse_from(["theseusd"]).unwrap();
        let mut cfg = Config::example();
        cfg.server.state_dir = "/x/toml".into();
        assert_eq!(
            state_dir_in_use(bare.state_dir.as_deref(), &mut cfg),
            PathBuf::from("/x/toml")
        );
        assert_eq!(cfg.server.state_dir, "/x/toml");
    }

    /// The state dir in use is the expanded one, so `restore`, `check` and a
    /// start (all of which take it from `state_dir_in_use`) agree on a flag
    /// that reached the daemon as typed (`~`, `$NAME`, `${NAME}`); what does
    /// not resolve stays as written, as on a start.
    #[test]
    fn the_state_dir_in_use_is_expanded() {
        let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        for flag in ["$CARGO_MANIFEST_DIR/s", "${CARGO_MANIFEST_DIR}/s"] {
            let mut cfg = Config::example();
            assert_eq!(
                state_dir_in_use(Some(Path::new(flag)), &mut cfg),
                manifest.join("s"),
                "{flag}"
            );
            assert_eq!(cfg.state_dir(), manifest.join("s"), "{flag}");
        }
        let mut cfg = Config::example();
        assert_eq!(
            state_dir_in_use(Some(Path::new("$UNSET_FOR_THIS_TEST/s")), &mut cfg),
            PathBuf::from("$UNSET_FOR_THIS_TEST/s"),
            "what does not resolve stays as written"
        );
    }

    /// `install --user`'s plan names the flag for a re-run: it must parse after the
    /// subcommand as well as before it (theseus-w1nf), and mean the same either way.
    #[test]
    fn the_token_file_flag_works_before_or_after_the_subcommand() {
        for argv in [
            ["theseusd", "--op-token-file", "/x/tok", "install", "--user"],
            ["theseusd", "install", "--user", "--op-token-file", "/x/tok"],
            ["theseusd", "install", "--op-token-file", "/x/tok", "--user"],
        ] {
            let cli = Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            assert_eq!(cli.op_token_file.as_deref(), Some("/x/tok"), "{argv:?}");
            assert!(
                matches!(&cli.cmd, Some(Cmd::Install(a)) if a.user),
                "{argv:?}: {:?}",
                cli.cmd
            );
        }
    }

    /// A job's command may carry words that look like the daemon's options. The wrapper takes
    /// everything after its own words as the command's, so a global `--op-token-file` there is
    /// the command's argument, not the flag (theseus-w1nf).
    #[test]
    fn a_job_commands_words_are_not_taken_for_the_global_flag() {
        let cli = Cli::try_parse_from([
            "theseusd",
            "job-wrapper",
            "--correlation-id",
            "c1",
            "--",
            "echo",
            "--op-token-file",
            "/x/tok",
        ])
        .unwrap();
        assert_eq!(cli.op_token_file, None);
        let Some(Cmd::JobWrapper { args }) = cli.cmd else {
            panic!("not a job wrapper: {:?}", cli.cmd);
        };
        for word in ["echo", "--op-token-file", "/x/tok"] {
            assert!(
                args.iter().any(|a| a == word),
                "{word:?} lost from {args:?}"
            );
        }
    }

    /// `check`'s secrets line from a board a round settled names the round's
    /// method and its time (theseus-5ihy); a board with nothing to fetch says so.
    #[test]
    fn checks_secrets_line_names_the_rounds_method_and_time() {
        use theseus_core::secrets::{Secret, SecretBoard};
        let origin = Instant::now() - Duration::from_millis(40);
        let board = SecretBoard::new(["alpha".to_string(), "beta".to_string()], origin);
        let results = ["alpha", "beta"]
            .into_iter()
            .map(|n| (n.to_string(), Ok(Secret::new(format!("v-{n}-check")))))
            .collect();
        board.publish(results, "inject");
        let line = resolved_words(&board.status());
        let ms: u64 = line
            .strip_prefix("2 secret(s) resolved in ")
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{line}"));
        assert!(ms >= 40, "{line}");
        assert!(line.ends_with(" ms (inject): alpha, beta"), "{line}");
        let empty = SecretBoard::empty();
        assert_eq!(
            resolved_words(&empty.status()),
            "0 secret(s) resolved in 0 ms (nothing to fetch): "
        );
    }

    /// The journal says what a restart is for: the owner's approved change to
    /// the settings, or the vault's changed note, and not the one for the other.
    #[test]
    fn the_journal_says_what_the_restart_is_for() {
        let settings = theseus_protocol::ConfigRestart {
            reference: format!("{}/x/change.json", restart::REF_PREFIX),
            ..Default::default()
        };
        let vault = theseus_protocol::ConfigRestart {
            reference: "op://v/i/f".into(),
            ..Default::default()
        };
        assert!(restart_words(Some(&settings)).contains("settings the owner approved"));
        assert!(!restart_words(Some(&settings)).contains("vault"));
        assert!(restart_words(Some(&vault)).contains("vault's changed config note"));
    }
}
