//! `theseus rex setup [--config INIT_LUA] [--server SERVER]` (issue 83): what to paste to use Theseus
//! with Rex, the terminal multiplexer, in the shape herdr's helper has (`multiplexer`):
//!
//! - the `[rex]` lines for Theseus's settings, naming the server (by default the local one, Rex's
//!   socket in this user's runtime directory), so the daemon watches it and offers its tools;
//! - Rex's `init.lua` lines: one action for each of Theseus's keys that needs nothing of a pane
//!   (`multiplexer::KEYS` with `runs`), each opening a tab that runs it, and its key in Rex's syntax.
//!
//! With `--config`, what that `init.lua` lacks. It reads and prints, and never writes a file or
//! reaches a Rex server.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::multiplexer::{Binding, Setup, KEYS};

/// The keys Rex binds: the ones that run a command of their own.
pub fn keys() -> impl Iterator<Item = &'static Binding> {
    KEYS.iter().filter(|k| k.runs.is_some())
}

/// The local Rex server's socket: `rex/server.sock` in this user's runtime directory.
pub fn local_socket() -> PathBuf {
    let run = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // SAFETY: getuid cannot fail.
            let uid = unsafe { libc::getuid() };
            PathBuf::from(format!("/run/user/{uid}"))
        });
    run.join("rex").join("server.sock")
}

/// A Lua string literal of `s`.
fn lua(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A TOML basic string of `s`.
fn toml_str(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// Rex's setup helper, for the server it names.
pub struct Rex {
    pub server: String,
}

impl Rex {
    /// The `[rex]` lines for Theseus's settings.
    pub fn settings(&self) -> String {
        format!(
            "# 1. Theseus's settings (/etc/theseus/theseus.toml, or ~/.theseus/theseus.toml):\n\
             # Theseus watches this server for a stuck pane and offers its rex_* tools.\n\
             [rex.servers.local]\nserver = {}\n",
            toml_str(&self.server)
        )
    }

    /// The `init.lua` lines: the same for every server.
    pub fn init_lua() -> String {
        let mut s = String::from(
            "-- 2. Rex's init.lua (theseus rex setup): Theseus's keys, each opening a tab that runs it.\n\
             local function theseus_tab(label, command)\n\
             \x20 return function(ctx)\n\
             \x20   return rex.call(\"session.new_window\", {session_id = ctx.session_id, window_label = label,\n\
             \x20     layout = {block = {flavor = \"com.superlogical.terminal.shell\", label = label,\n\
             \x20                        options = {command = command}}}})\n\
             \x20 end\n\
             end\n",
        );
        for k in keys() {
            let mut argv = vec!["theseus"];
            argv.extend(k.runs.unwrap_or_default());
            let cmd: Vec<String> = argv.iter().map(|w| lua(w)).collect();
            s.push_str(&format!(
                "rex.action({{name = {}, title = {}, description = {},\n  run = theseus_tab({}, {{{}}})}})\n",
                lua(&k.rex_action()),
                lua(&format!("Theseus: {}", k.id())),
                lua(k.description),
                lua(&format!("theseus {}", k.id())),
                cmd.join(", ")
            ));
            s.push_str(&format!(
                "rex.bind({}, {})\n",
                lua(&k.rex_key()),
                lua(&k.rex_action())
            ));
        }
        s
    }
}

impl Setup for Rex {
    fn name(&self) -> &'static str {
        "rex"
    }

    fn snippet(&self) -> String {
        format!("{}\n{}", self.settings(), Self::init_lua())
    }

    /// What an `init.lua` lacks: each action, and each key bound to it.
    fn lacks(&self, text: &str) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for k in keys() {
            let action = lua(&k.rex_action());
            if !text.contains(&format!("name = {action}")) {
                out.push(format!(
                    "rex.action {action}: {} (`theseus {}`)",
                    k.description,
                    k.runs.unwrap_or_default().join(" ")
                ));
            }
            let bound = format!("rex.bind({}, {action})", lua(&k.rex_key()));
            if !text.contains(&bound) {
                out.push(format!("{bound}: {}", k.description));
            }
        }
        Ok(out)
    }
}

/// `theseus rex ...`.
#[derive(clap::Subcommand, Debug)]
pub enum RexCmd {
    /// Print the lines to paste: Theseus's `[rex]` settings for the server, and Rex's init.lua
    /// keys; with `--config INIT_LUA`, list what that file lacks. Reads only: nothing is written,
    /// and no Rex server is reached.
    Setup {
        /// An init.lua to check.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
        /// The server the settings lines name, as `rex --server` takes it. Default: the local
        /// one, Rex's socket in this user's runtime directory.
        #[arg(long, value_name = "SERVER")]
        server: Option<String>,
    },
}

/// `theseus rex ...`: connects nothing.
pub fn run_cmd(cmd: &RexCmd) -> Result<()> {
    match cmd {
        RexCmd::Setup { config, server } => run(config.as_deref(), server.as_deref()),
    }
}

/// `theseus rex setup`.
pub fn run(config: Option<&Path>, server: Option<&str>) -> Result<()> {
    let server = server.map_or_else(|| local_socket().display().to_string(), str::to_string);
    crate::multiplexer::run(&Rex { server }, config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rex() -> Rex {
        Rex {
            server: "/run/user/1000/rex/server.sock".into(),
        }
    }

    /// The settings lines are Theseus's own `[rex]` table, and name the server whole.
    #[test]
    fn the_settings_lines_name_the_server() {
        let t: toml::Table = rex().settings().parse().unwrap();
        assert_eq!(
            t["rex"]["servers"]["local"]["server"].as_str(),
            Some("/run/user/1000/rex/server.sock")
        );
        let odd = Rex {
            server: "/tmp/a \"b\".sock".into(),
        };
        let t: toml::Table = odd.settings().parse().unwrap();
        assert_eq!(
            t["rex"]["servers"]["local"]["server"].as_str(),
            Some("/tmp/a \"b\".sock")
        );
    }

    /// Rex binds the three keys that need nothing of a pane, in its own syntax, each to an action
    /// that runs `theseus` and the key's command; an init.lua with the snippet lacks nothing, and an
    /// empty one lacks every action and key.
    #[test]
    fn the_init_lua_binds_the_keys_that_need_no_pane() {
        let lua_text = Rex::init_lua();
        let ids: Vec<&str> = keys().map(|k| k.id()).collect();
        assert_eq!(ids, ["answer", "tui", "main"]);
        assert!(
            lua_text.contains("rex.bind(\"ctrl+alt+t\", \"theseus_tui\")"),
            "{lua_text}"
        );
        assert!(
            lua_text.contains("{\"theseus\", \"herdr\", \"answer\", \"--oldest\"}"),
            "{lua_text}"
        );
        assert!(!lua_text.contains("prefix"), "{lua_text}");
        assert!(rex().lacks(&lua_text).unwrap().is_empty());
        assert_eq!(rex().lacks("").unwrap().len(), 2 * ids.len());
        assert!(rex().snippet().contains("[rex.servers.local]"));
    }

    #[test]
    fn the_local_socket_is_in_the_runtime_directory() {
        let p = local_socket();
        assert!(p.ends_with("rex/server.sock"), "{p:?}");
        assert!(p.is_absolute());
    }
}
