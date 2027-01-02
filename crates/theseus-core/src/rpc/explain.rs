//! `policy.explain` (step 42a, theseus-ext.7): why a call waits, on one
//! screen. For each tool, every layer of the gate in its order, what it
//! says, the setting that says it, and the posture after it; and the layers
//! that depend on the call (the floor's paths, the roots, a private address,
//! AWS operations, L1, a granted program) as conditions with their entries.
//!
//! It is built on the gate's own functions, never a copy of its order: the
//! place's refusal and the order (`toolrun::order`) run here on a call inside
//! the roots, with what the gate would read of the place (`TurnRunner::view_of`,
//! an MCP client's floor), and each layer's row is the
//! decision the order handed its watcher there. FAST (§9): it reads records
//! (a session's, its place's, its execution's) and the config, never the
//! history.

use std::path::PathBuf;
use std::sync::Arc;

use theseus_protocol::{
    error_code, ExplainCondition, ExplainLayer, PlaceClass, PlaceExplain, PolicyExplainParams,
    PolicyExplainResult, ToolExplain,
};
use theseus_tools::{Access, Backend, Plan, Resource, Tool, ToolClass};

use super::server::RpcFailure;
use super::Core;
use crate::ceiling::PlaceView;
use crate::policy::{Decision, Posture};
use crate::toolrun::order::{At, Layer};

/// One place as the gate reads it, with its session when a session is named
/// or the place runs on one.
struct Scene {
    place: String,
    name: String,
    view: PlaceView,
    session_id: Option<String>,
    mcp: Option<Posture>,
}

impl Core {
    /// `policy.explain`.
    pub fn policy_explain(
        &self,
        p: PolicyExplainParams,
    ) -> Result<PolicyExplainResult, RpcFailure> {
        let tools = self.explained_tools(p.tool.as_deref())?;
        let scenes = match &p.session_id {
            Some(s) => vec![self.session_scene(s)?],
            None => self.every_scene(),
        };
        Ok(PolicyExplainResult {
            places: scenes
                .into_iter()
                .map(|s| PlaceExplain {
                    tools: tools
                        .iter()
                        .map(|t| self.explain_tool(&s, t.as_ref()))
                        .collect(),
                    place: s.place,
                    name: s.name,
                    class: s.view.class,
                    ceiling: s.view.ceiling.map(|c| c.wire.clone()),
                    session_id: s.session_id,
                })
                .collect(),
            roots: self
                .tools
                .policy
                .roots
                .iter()
                .map(|r| r.display().to_string())
                .collect(),
        })
    }

    /// The tools explained: the one named, or every built-in and MCP tool,
    /// in `tool.list`'s order.
    fn explained_tools(&self, name: Option<&str>) -> Result<Vec<Arc<dyn Tool>>, RpcFailure> {
        let mut all: Vec<Arc<dyn Tool>> = self.tools.registry.all().cloned().collect();
        all.extend(
            self.tools
                .mcp
                .all()
                .iter()
                .map(|t| t.clone() as Arc<dyn Tool>),
        );
        let Some(name) = name else {
            return Ok(all);
        };
        match all.into_iter().find(|t| t.name() == name) {
            Some(t) => Ok(vec![t]),
            None => Err(RpcFailure::new(
                error_code::NOT_FOUND,
                format!("no tool is named {name:?}: `theseus tools` lists them"),
            )),
        }
    }

    /// A session's place, as its turn's gate reads it.
    fn session_scene(&self, session_id: &str) -> Result<Scene, RpcFailure> {
        let rec = self
            .store
            .get_session::<crate::session::SessionRecord>(session_id)?
            .ok_or_else(|| {
                RpcFailure::new(
                    error_code::NOT_FOUND,
                    format!("nothing has the id {session_id}"),
                )
            })?;
        let view = self.runner.view_of(session_id);
        let target = self
            .outbox
            .try_target(session_id)
            .ok()
            .flatten()
            .or_else(|| self.outbox.wake_target(session_id));
        let (place, name) = match &target {
            None => ("cli".to_string(), "CLI".to_string()),
            Some(t) => {
                let name = self
                    .runner
                    .place_rule
                    .find(t)
                    .map_or_else(|| t.clone(), |b| b.name);
                (t.clone(), name)
            }
        };
        let mcp = rec
            .execution_id
            .as_deref()
            .and_then(|x| crate::toolrun::mcp_floor_of(&self.kernel, x));
        Ok(Scene {
            place,
            name,
            view,
            session_id: Some(session_id.to_string()),
            mcp,
        })
    }

    /// The CLI, then every place the binding bound, each with the session it
    /// runs on, if one does.
    fn every_scene(&self) -> Vec<Scene> {
        let rule = &self.runner.place_rule;
        let mut scenes = vec![Scene {
            place: "cli".into(),
            name: "CLI".into(),
            view: rule.place(&self.cfg, None),
            session_id: None,
            mcp: None,
        }];
        for p in rule.health(&self.cfg).places {
            if !p.place.starts_with("discord:") {
                continue;
            }
            let session = p
                .place
                .strip_prefix("discord:")
                .and_then(|k| self.outbox.place_session(k).ok().flatten());
            scenes.push(Scene {
                view: rule.place(&self.cfg, Some(&p.place)),
                place: p.place,
                name: p.name,
                session_id: session,
                mcp: None,
            });
        }
        scenes
    }

    /// One tool in one place: the place's refusal, then the order on a call
    /// inside the roots, layer by layer, and the conditions.
    fn explain_tool(&self, s: &Scene, tool: &dyn Tool) -> ToolExplain {
        let rt = &self.tools;
        let name = tool.name();
        let plan = probe(rt, s.view, tool);
        let mut layers = Vec::new();
        let rule_offers = crate::places::offered(s.view.class, name, &rt.public_roots);
        layers.push(ExplainLayer {
            layer: "place".into(),
            says: match (s.view.class, rule_offers) {
                (PlaceClass::Private, _) => "a private place: every tool is offered".into(),
                (PlaceClass::Shared, true) => {
                    "a shared place: offered, one of the public tools, a glide, or a file tool under the public paths".into()
                }
                (PlaceClass::Shared, false) => {
                    "a shared place: only the public tools, and the file tools under the public paths".into()
                }
            },
            setting: (s.view.class == PlaceClass::Shared)
                .then(|| "the bindings file's class, and [places] public_paths".into()),
            result: if rule_offers { "offered" } else { "refused" }.into(),
            raised: false,
        });
        if let Some(c) = s.view.ceiling {
            layers.push(ExplainLayer {
                layer: "ceiling".into(),
                says: match (&c.tools, c.offers(name)) {
                    (None, _) => format!("{}'s ceiling narrows no tools", c.place),
                    (Some(t), true) => format!("{}'s ceiling offers {}", c.place, t.join(", ")),
                    (Some(_), false) => c.refusal(name).unwrap_or_default(),
                },
                setting: c.tools.as_ref().map(|_| format!("{}'s tools", c.place)),
                result: if c.offers(name) { "offered" } else { "refused" }.into(),
                raised: false,
            });
        }
        let conditions = conditions(self, s, tool);
        if let Some(why) = rt.refusal(s.view, name, &plan) {
            return ToolExplain {
                tool: name.into(),
                class: tool.class().as_str().into(),
                offered: false,
                refused: Some(why.clone()),
                layers,
                conditions,
                result: "refused".into(),
                reason: format!("{}: {why}", crate::toolrun::PLACE_REFUSAL),
            };
        }
        let mcp = s.mcp;
        let mcp = move || mcp;
        // A glide's other place is its call's (38b): `glide`'s condition
        // says what the rule does there.
        let at = At {
            place: s.view,
            mcp: &mcp,
            glide: None,
            session: None,
            ctx: &rt.ctx,
            routine: None,
        };
        let mut seen: Vec<(Layer, Decision)> = Vec::new();
        let (d, _) = rt.order(&at, tool, &plan, &serde_json::Value::Null, &mut |l, d| {
            seen.push((l, d.clone()))
        });
        let mut before: Option<Posture> = None;
        for (l, after) in &seen {
            if let Some(row) = self.layer_row(s, tool, *l, after, before) {
                layers.extend(row);
            }
            before = Some(after.posture);
        }
        ToolExplain {
            tool: name.into(),
            class: tool.class().as_str().into(),
            offered: true,
            refused: None,
            layers,
            conditions,
            result: d.posture.as_str().into(),
            reason: d.reason,
        }
    }

    /// The rows one layer of the order adds, from the decision after it.
    fn layer_row(
        &self,
        s: &Scene,
        tool: &dyn Tool,
        layer: Layer,
        after: &Decision,
        before: Option<Posture>,
    ) -> Option<Vec<ExplainLayer>> {
        let rt = &self.tools;
        let name = tool.name();
        let row = |layer: &str, says: String, setting: Option<String>| ExplainLayer {
            layer: layer.into(),
            says,
            setting,
            result: after.posture.as_str().into(),
            raised: before.is_some_and(|b| after.posture > b),
        };
        Some(match layer {
            Layer::Policy => self.policy_rows(tool, after, row),
            Layer::Grant => vec![row(
                "grant",
                match &after.granted {
                    Some(g) => format!("the broker grants it a secret: {g}, so it runs at no looser a posture than the secret's"),
                    None => "no secret is granted to a call like this".into(),
                },
                after.granted.as_ref().and_then(|_| {
                    rt.broker
                        .status()
                        .into_iter()
                        .find(|g| g.kind == "tool" && g.to == name)
                        .map(|g| format!("[broker] {} → {} ({})", g.secret, g.to, g.posture))
                }),
            )],
            // `Reversibility` is not a layer of the order: it is the raise
            // `toolrun/reversible.rs` applies to what the order returned,
            // and this probe never asks 0d, so it never arrives here.
            Layer::SharedFetch
            | Layer::Glide
            | Layer::Mode
            | Layer::Routine
            | Layer::Github
            | Layer::Reversibility => {
                return None
            }
            Layer::Floor => vec![row(
                "floor",
                match s.view.ceiling.and_then(|c| c.floor.map(|f| (c, f))) {
                    Some((c, f)) => format!("{}'s ceiling sets a floor of {}", c.place, f.as_str()),
                    None => "no floor: the place's ceiling sets none".into(),
                },
                s.view
                    .ceiling
                    .filter(|c| c.floor.is_some())
                    .map(|c| format!("{}'s posture_floor", c.place)),
            )],
            Layer::McpClient => vec![row(
                "mcp_client",
                format!(
                    "an MCP client opened this conversation: its calls that act run at no looser than {}",
                    s.mcp?.as_str()
                ),
                Some(crate::mcp_server::SETTING.into()),
            )],
        })
    }

    /// The call's own policy, as rows: its class (a job's), the config's
    /// posture, and a tightening. The tightening's row has the policy's
    /// decision.
    fn policy_rows(
        &self,
        tool: &dyn Tool,
        after: &Decision,
        row: impl Fn(&str, String, Option<String>) -> ExplainLayer,
    ) -> Vec<ExplainLayer> {
        let rt = &self.tools;
        let name = tool.name();
        let mut rows = Vec::new();
        let l1 = (tool.backend() == Backend::Job)
            .then(|| rt.sandbox.l1_for(&[], &serde_json::Value::Null))
            .flatten();
        if tool.backend() == Backend::Job {
            rows.push(ExplainLayer {
                result: match &l1 {
                    Some(_) => "l1".into(),
                    None => "l0".into(),
                },
                raised: false,
                ..row(
                    "class",
                    match &l1 {
                        Some(why) => format!(
                            "L1, a sandbox ({why}): it runs at notify whatever the floor says, unless the operator's own line or a tightening asks"
                        ),
                        None => "L0: it runs on the host, under the floor and its posture".into(),
                    },
                    Some("[sandbox] default and l1_argv".into()),
                )
            });
        }
        let config = match (&l1, rt.policy.tools.get(name)) {
            (Some(why), None) => (Posture::Notify, format!("L1: {why}")),
            (Some(_), Some(p)) | (None, Some(p)) => {
                (*p, format!("[policy.tools] \"{name}\" = {}", p.as_str()))
            }
            (None, None) => rt.policy.posture(name),
        };
        rows.push(ExplainLayer {
            result: config.0.as_str().into(),
            raised: false,
            ..row(
                "posture",
                "the config's posture for the tool".into(),
                Some(config.1),
            )
        });
        let t = rt.tightened.get(name);
        let config_posture = config.0;
        rows.push(ExplainLayer {
            raised: after.posture > config_posture,
            ..row(
                "tightening",
                match &t {
                    Some(t) => format!(
                        "tightened by {} (\"should have asked\"): it asks first until undone",
                        t.by
                    ),
                    None => "not tightened".into(),
                },
                t.as_ref().map(|t| format!("tightened by {}", t.by)),
            )
        });
        rows
    }
}

/// A call of `tool` inside the roots that no condition matches: its
/// resource the first workspace root (in a shared place, a file tool's the
/// first public path), as its class reaches it.
fn probe(rt: &crate::toolrun::ToolRuntime, view: PlaceView, tool: &dyn Tool) -> Plan {
    let shared_files = view.class == PlaceClass::Shared && crate::places::files_tool(tool.name());
    let at: PathBuf = match shared_files {
        true => rt.public_roots.first().cloned(),
        false => rt.policy.roots.first().cloned(),
    }
    .unwrap_or_else(|| rt.ctx.cwd.clone());
    let access = match tool.class() {
        ToolClass::Read => Access::Read,
        ToolClass::Write => Access::Write,
        ToolClass::Run => Access::Exec,
    };
    Plan {
        resources: vec![Resource { path: at, access }],
        summary: format!("a call of {}", tool.name()),
        authority: match tool.name() {
            n if n == crate::routine_tool::CREATE => Some(crate::routine_tool::ASKS.to_string()),
            // A question for the owner asks at every posture, as a layer-1
            // change does (theseus-j7cje).
            n if n == crate::ask::OWNER_ASK => Some("the owner's decision".to_string()),
            _ => None,
        },
        ..Default::default()
    }
}

/// Whether a tool's input names a property.
fn takes(tool: &dyn Tool, property: &str) -> bool {
    tool.input_schema()
        .pointer(&format!("/properties/{property}"))
        .is_some()
}

fn shown(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.display().to_string()).collect()
}

fn argvs(list: &[Vec<String>]) -> Vec<String> {
    list.iter().map(|a| a.join(" ")).collect()
}

/// The floor's conditions (issue 146): its secrets ask for every access, and Theseus's own text for a write; a read
/// of the own text follows the posture and is told; a key Theseus was given is told (issue 116). An AWS call's
/// guardrail (`aws`) is the floor's too. A search (`policy::SEARCHES`) asks for none of them: it is told (issue 151).
fn floor_conditions(core: &Core, tool: &str, aws: bool, out: &mut Vec<ExplainCondition>) {
    // The floor's two kinds (issue 146): its secrets ask for every access, and Theseus's own text
    // for a write; a read of the own text follows the posture and is told.
    // The gate's own lists (`ToolPolicy::classes`), so this cannot disagree with it, each path with the reason its
    // entry gives where the config's list names it.
    let (secrets, text, keys) = core.tools.policy.classes();
    let reasons = crate::toolrun::floor_reasons(&core.cfg);
    let with_why = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .map(|path| match reasons.iter().find(|(q, _)| q == path) {
                Some((_, why)) => format!("{} ({why})", path.display()),
                None => path.display().to_string(),
            })
            .collect()
    };
    let mut floor = with_why(&secrets);
    if crate::policy::SEARCHES.contains(&tool) {
        floor.extend(with_why(&text));
        out.push(cond(
            "floor: searched",
            "the path it looks in is one of Theseus's secrets, holds one, or is Theseus's own text: a \
             search follows the tool's posture and is told, never asked for where it looks (an open \
             line is raised to notify)",
            floor,
            "notify",
        ));
        return key_condition(&keys, out);
    }
    if aws {
        floor.push("an AWS guardrail (AWS design §3.6)".into());
    }
    out.push(cond(
        "floor",
        "a path it is given (never its command's text) is one of Theseus's secrets: every read \
         and every write, at every posture",
        floor,
        "approve",
    ));
    out.push(cond(
        "floor: own text",
        "a path it is given is Theseus's own text (its history, settings, bindings, instruction \
         file, prompt files and persona homes): a write, a command's working directory there, \
         or a path or argument given to a tool that is not a read, at every posture (a read of \
         it by a tool that is a read follows the tool's posture and is told: an open line is \
         raised to notify; one that holds a secret, the store with the MCP sign-ins, is a \
         secret's)",
        with_why(&text),
        "approve",
    ));
    key_condition(&keys, out);
}

/// A key Theseus was given is told, never asked (issue 116).
fn key_condition(keys: &[PathBuf], out: &mut Vec<ExplainCondition>) {
    if !keys.is_empty() {
        out.push(cond(
            "key",
            "a path it is given is a key Theseus was given: told by its name, never asked",
            shown(keys),
            "notify",
        ));
    }
}

/// The layers that depend on the call, with their entries.
fn conditions(core: &Core, s: &Scene, tool: &dyn Tool) -> Vec<ExplainCondition> {
    let rt = &core.tools;
    let p = &rt.policy;
    let name = tool.name();
    let mut out = Vec::new();
    if s.view.class == PlaceClass::Shared && crate::places::files_tool(name) {
        out.push(cond(
            "public_paths",
            "a path outside the public paths, in a shared place",
            shown(&rt.public_roots),
            "refused",
        ));
    }
    if crate::glide::is_glide(name) {
        out.push(cond(
            "glide",
            "out of a private place into a shared one, or between two shared places, by the place \
             the call names (38b); into a private place it keeps its posture",
            Vec::new(),
            "approve",
        ));
    }
    if tool.backend() == Backend::Harness {
        return out;
    }
    let argv = takes(tool, "argv");
    if takes(tool, "steps") {
        out.push(cond(
            "steps",
            "a batch: each step is judged as the call it would be alone, through every layer here, \
             and the batch takes the strictest (a refusal of any step refuses it), its reason naming \
             the step; one approval binds every step, and a batch whose steps differ in class \
             (L1 and L0) is invalid input",
            Vec::new(),
            "the strictest step's",
        ));
    }
    let aws = name.starts_with("aws.");
    floor_conditions(core, name, aws, &mut out);
    if tool.class() != ToolClass::Write || argv {
        out.push(cond(
            "outside_roots",
            "a read, a write or a working directory outside the workspace roots (labelled with its path; the posture decides, at least notify)",
            shown(&p.roots),
            "the posture, at least notify, with the path named",
        ));
    }
    // `[policy] private_addresses = "open"` judges it as any other address.
    if takes(tool, "url") && p.private_addresses == crate::web::net::PrivateAddresses::Ask {
        out.push(cond(
            "private_address",
            "a URL whose host is a private address (DD5); a literal loopback or LAN address (127.0.0.0/8, ::1, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16) runs at the posture, at least notify, and the owner is told, but in a shared place it asks",
            Vec::new(),
            "approve",
        ));
    }
    if argv {
        out.extend(argv_conditions(rt));
    }
    if aws {
        out.extend(aws_conditions(p));
    }
    if tool.backend() == Backend::Job && rt.sandbox.l1_for(&[], &serde_json::Value::Null).is_none()
    {
        out.push(cond(
            "l1",
            "its argv starts with an [sandbox] l1_argv entry, or the call asks for sandbox: true",
            argvs(&rt.sandbox.cfg.l1_argv),
            "notify (L1), unless its [policy.tools] line or a tightening asks",
        ));
    }
    out
}

/// The programs granted secrets: the one layer a command's program decides,
/// by its identity (the broker's), never by its command's text.
fn argv_conditions(rt: &crate::toolrun::ToolRuntime) -> Vec<ExplainCondition> {
    let mut out = Vec::new();
    let programs: Vec<String> = rt
        .broker
        .status()
        .into_iter()
        .filter(|g| g.kind == "program")
        .map(|g| {
            format!(
                "{} gets {} ({})",
                g.to,
                g.variable.unwrap_or(g.secret),
                g.posture
            )
        })
        .collect();
    if !programs.is_empty() {
        out.push(cond(
            "grant",
            "its program is granted a secret: it runs at no looser a posture than the secret's",
            programs,
            "at least the secret's posture",
        ));
    }
    out
}

/// An AWS call's own lines: its deletions, and `[policy.aws]`.
fn aws_conditions(p: &crate::policy::ToolPolicy) -> Vec<ExplainCondition> {
    let mut out = Vec::new();
    out.push(cond(
        "session_mint",
        "an AWS session mint (STS AssumeRole*, AssumeRoot, GetSessionToken, GetFederationToken, \
         GetDelegatedAccessToken): at every posture, its keys held as handles",
        Vec::new(),
        "approve",
    ));
    out.push(cond(
        "destructive",
        "an AWS call that deletes, replaces, or removes something that holds state",
        Vec::new(),
        "approve",
    ));
    if !p.aws.is_empty() {
        out.push(cond(
            "aws",
            "[policy.aws] by the call's service:Operation, then its service, then its class",
            p.aws
                .iter()
                .map(|(k, v)| format!("{k} = {}", v.as_str()))
                .collect(),
            "that line's posture",
        ));
    }
    out
}

fn cond(layer: &str, when: &str, entries: Vec<String>, then: &str) -> ExplainCondition {
    ExplainCondition {
        layer: layer.into(),
        when: when.into(),
        entries,
        then: then.into(),
    }
}
