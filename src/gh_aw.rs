//! GitHub Agentic Workflow files (gh-aw, `.github/workflows/<name>.md`) read as agent scripts, as
//! poimen ADR 0038 maps them. The result is a [`Script`] of [`Kind::GhAw`] that runs like any other.
//!
//! | gh-aw | [`Script`] |
//! | --- | --- |
//! | `engine` (`engine.id`), `engine.model` | `harness`, `model`; without `engine` gh-aw's default, `copilot` |
//! | `engine.max-turns` | `max_turns`; a harness without a turn limit refuses the run |
//! | `tools`: `bash`, `edit`, `web-fetch`, `web-search`, `github` toolsets | `tools`, in the tool names of the harness; a tool without an equivalent is refused |
//! | `timeout-minutes` | `timeout` |
//! | `on.workflow_dispatch.inputs` | `inputs` |
//! | the body | `prompt`, its braces doubled and its `${{ }}` expressions placeholders |
//! | `on`, `safe-outputs`, pinned `imports` and `skills` | kept in `extra` as read, not acted on |
//!
//! Refused, naming the key: `steps`, `post-steps`, `jobs`, `container`, `services`,
//! `mcp-servers`, an engine that runs commands of its own (`custom`, `engine.command`, ...), and
//! `imports` and `skills` that are local, remote or not pinned to a commit SHA. `network`,
//! `permissions` and `runs-on` give a warning that says why they have no effect locally; any other
//! key gives a warning that a local run does not use it.
//!
//! In the body `${{ inputs.x }}` and `${{ github.event.inputs.x }}` become `{inputs.x}`, the
//! `github.*` expressions of [`expand::EVENT_EXPRESSIONS`] become placeholders filled from the event
//! of the run, and every other expression is refused: `secrets.*`, `env.*` and `steps.*` because a
//! local run has no such context, the others because they have no local value.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_yaml_ng::{Mapping, Value};

use crate::expand;
use crate::format::{
    self, DEFAULT_TIMEOUT, Input, Invalid, Issue, Kind, MAX_TIMEOUT, NAME_RULE, Output, Script,
    show,
};

/// The engine of a file without `engine` (gh-aw's default).
pub const DEFAULT_ENGINE: &str = "copilot";

/// The commands of `bash:` without a list (gh-aw's default safe commands).
pub const DEFAULT_BASH: [&str; 11] = [
    "echo", "ls", "pwd", "cat", "head", "tail", "grep", "wc", "sort", "uniq", "date",
];

/// Keys that run code the runner does not supervise.
const REFUSED_KEYS: [&str; 6] = [
    "steps",
    "post-steps",
    "jobs",
    "container",
    "services",
    "mcp-servers",
];

/// Keys of `engine` that run or configure the engine with commands of the workflow.
const REFUSED_ENGINE_KEYS: [&str; 5] = ["command", "args", "env", "config", "steps"];

/// Whether `file` is in a `.github/workflows` directory, where every `*.md` is read as gh-aw.
pub fn is_workflow_path(file: &Path) -> bool {
    let mut up = file.parent();
    let workflows = up.and_then(Path::file_name);
    up = up.and_then(Path::parent);
    let github = up.and_then(Path::file_name);
    workflows.is_some_and(|w| w == "workflows") && github.is_some_and(|g| g == ".github")
}

/// Whether `text` has gh-aw frontmatter: a mapping with `on`. Frontmatter that is not valid YAML
/// counts, so its error shows; a Markdown file without frontmatter does not.
pub fn is_workflow(text: &str) -> bool {
    let Ok((front, _)) = format::split_frontmatter(text) else {
        return false;
    };
    match serde_yaml_ng::from_str::<Value>(front) {
        Ok(Value::Mapping(map)) => map.contains_key("on"),
        Ok(_) => false,
        Err(_) => true,
    }
}

/// A tool of gh-aw, before the names of the harness.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tool {
    /// The file tools that only read; every gh-aw engine has them.
    Read,
    /// Any shell command.
    Shell,
    /// A shell command as written in the allowlist (`git status`, `make:*`).
    Command(String),
    Edit,
    WebFetch,
    WebSearch,
}

/// The tool names of the harness `engine` for `tool`; `None` when it has no equivalent.
fn harness_tools(engine: &str, tool: &Tool) -> Option<Vec<String>> {
    let names: Vec<String> = match (engine, tool) {
        ("claude", Tool::Read) => vec!["Read".into(), "Glob".into(), "Grep".into()],
        ("claude", Tool::Shell) => vec!["Bash".into()],
        ("claude", Tool::Command(c)) => vec![format!("Bash({c})")],
        ("claude", Tool::Edit) => vec!["Edit".into(), "Write".into()],
        ("claude", Tool::WebFetch) => vec!["WebFetch".into()],
        ("claude", Tool::WebSearch) => vec!["WebSearch".into()],
        // copilot reads files without a permission
        ("copilot", Tool::Read) => Vec::new(),
        ("copilot", Tool::Shell) => vec!["shell".into()],
        ("copilot", Tool::Command(c)) => vec![format!("shell({c})")],
        ("copilot", Tool::Edit) => vec!["write".into()],
        ("copilot", Tool::WebFetch) => vec!["web_fetch".into()],
        // the read tools are not listed for an engine without a mapping: it gets no tools at all
        (_, Tool::Read) => Vec::new(),
        _ => return None,
    };
    Some(names)
}

/// The read-only `gh` commands of a `github` toolset; `None` for a toolset without an equivalent.
/// The writes of a workflow go through safe outputs, so no toolset maps to a command that writes.
fn toolset_commands(toolset: &str) -> Option<&'static [&'static str]> {
    Some(match toolset {
        // who the user is, and the users: nothing a command must be allowed for
        "context" | "users" => &[],
        "repos" => &["gh repo view:*", "gh release list:*", "gh release view:*"],
        "issues" => &["gh issue view:*", "gh issue list:*"],
        "pull_requests" => &[
            "gh pr view:*",
            "gh pr list:*",
            "gh pr diff:*",
            "gh pr checks:*",
        ],
        "actions" => &["gh run view:*", "gh run list:*", "gh workflow list:*"],
        "labels" => &["gh label list:*"],
        "search" => &["gh search:*"],
        _ => return None,
    })
}

/// The toolsets of `github` without `toolsets`, and of the toolset `default`.
const DEFAULT_TOOLSETS: [&str; 5] = ["context", "repos", "issues", "pull_requests", "users"];

/// Collects the problems while the keys are read.
#[derive(Default)]
struct Reader {
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
}

impl Reader {
    fn error(&mut self, key: impl Into<String>, reason: impl Into<String>) {
        self.errors.push(Issue::new(key, reason));
    }

    fn warn(&mut self, key: impl Into<String>, reason: impl Into<String>) {
        self.warnings.push(Issue::new(key, reason));
    }

    fn string(&mut self, key: &str, value: &Value) -> Option<String> {
        match value {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => {
                self.error(
                    key,
                    format!("must be a non-empty string, not {}", show(value)),
                );
                None
            }
        }
    }

    /// A positive integer up to `max`.
    fn count(&mut self, key: &str, value: &Value, max: u64) -> Option<u64> {
        match value.as_u64() {
            Some(n) if (1..=max).contains(&n) => Some(n),
            _ => {
                self.error(
                    key,
                    format!(
                        "must be a whole number from 1 to {max}, not {}",
                        show(value)
                    ),
                );
                None
            }
        }
    }
}

/// The engine: its id, model, turn limit.
struct Engine {
    id: Option<String>,
    model: Option<String>,
    max_turns: Option<u32>,
}

fn engine(r: &mut Reader, value: &Value) -> Engine {
    let mut out = Engine {
        id: None,
        model: None,
        max_turns: None,
    };
    match value {
        Value::String(_) => out.id = r.string("engine", value),
        Value::Mapping(map) => {
            for (key, value) in map {
                let Some(key) = key.as_str() else {
                    r.error("engine", format!("key {} is not a string", show(key)));
                    continue;
                };
                let at = format!("engine.{key}");
                match key {
                    "id" => out.id = r.string(&at, value),
                    "model" => out.model = r.string(&at, value),
                    "max-turns" => {
                        out.max_turns = r
                            .count(&at, value, u64::from(u32::MAX))
                            .and_then(|n| u32::try_from(n).ok());
                    }
                    k if REFUSED_ENGINE_KEYS.contains(&k) => r.error(
                        at,
                        "refused: it runs or configures the engine with commands the runner does not supervise",
                    ),
                    _ => r.warn(at, "has no effect in a local run"),
                }
            }
            if !map.contains_key("id") {
                r.error("engine.id", "missing: the engine needs an id");
            }
        }
        _ => r.error(
            "engine",
            format!(
                "must be an engine id or a mapping with `id`, not {}",
                show(value)
            ),
        ),
    }
    if out.id.as_deref() == Some("custom") {
        r.error(
            "engine",
            "refused: the custom engine runs steps the runner does not supervise",
        );
        out.id = None;
    }
    out
}

/// The gh-aw tools of `tools`, before the names of the harness.
fn tools(r: &mut Reader, value: &Value) -> Vec<(String, Tool)> {
    let mut out = Vec::new();
    let map = match value {
        Value::Mapping(map) => map,
        Value::Null => return out,
        _ => {
            r.error("tools", "must be a mapping of tool names to their settings");
            return out;
        }
    };
    for (key, value) in map {
        let Some(key) = key.as_str() else {
            r.error("tools", format!("key {} is not a string", show(key)));
            continue;
        };
        let at = format!("tools.{key}");
        match key {
            "bash" => match value {
                Value::Null => out.extend(
                    DEFAULT_BASH
                        .iter()
                        .map(|c| (at.clone(), Tool::Command((*c).to_owned()))),
                ),
                Value::Bool(true) => out.push((at, Tool::Shell)),
                Value::Bool(false) => {}
                Value::Sequence(items) => {
                    for (i, item) in items.iter().enumerate() {
                        let item_at = format!("{at}[{i}]");
                        match r.string(&item_at, item).as_deref() {
                            Some("*" | ":*") => out.push((item_at, Tool::Shell)),
                            Some(c) => out.push((item_at, Tool::Command(c.to_owned()))),
                            None => {}
                        }
                    }
                }
                _ => r.error(at, "must be empty, true, false or a list of commands"),
            },
            "edit" => match value {
                Value::Null | Value::Bool(true) | Value::Mapping(_) => out.push((at, Tool::Edit)),
                Value::Bool(false) => {}
                _ => r.error(at, format!("must be empty or true, not {}", show(value))),
            },
            "web-fetch" => match value {
                Value::Null | Value::Bool(true) | Value::Mapping(_) => {
                    out.push((at, Tool::WebFetch));
                }
                Value::Bool(false) => {}
                _ => r.error(at, format!("must be empty or true, not {}", show(value))),
            },
            "web-search" => match value {
                Value::Null | Value::Bool(true) | Value::Mapping(_) => {
                    out.push((at, Tool::WebSearch));
                }
                Value::Bool(false) => {}
                _ => r.error(at, format!("must be empty or true, not {}", show(value))),
            },
            "github" => github(r, &at, value, &mut out),
            _ => r.error(
                at,
                "refused: the tool has no equivalent among the tools of a harness",
            ),
        }
    }
    out
}

/// `tools.github`: its toolsets as read-only `gh` commands.
fn github(r: &mut Reader, at: &str, value: &Value, out: &mut Vec<(String, Tool)>) {
    let mut toolsets: Vec<String> = DEFAULT_TOOLSETS.iter().map(|t| (*t).to_owned()).collect();
    match value {
        Value::Null => {}
        Value::Mapping(map) => {
            for (key, value) in map {
                let Some(key) = key.as_str() else {
                    r.error(at, format!("key {} is not a string", show(key)));
                    continue;
                };
                let key_at = format!("{at}.{key}");
                match key {
                    "toolsets" => {
                        let Value::Sequence(items) = value else {
                            r.error(key_at, "must be a list of toolset names");
                            continue;
                        };
                        toolsets.clear();
                        for (i, item) in items.iter().enumerate() {
                            if let Some(name) = r.string(&format!("{key_at}[{i}]"), item) {
                                toolsets.push(name);
                            }
                        }
                    }
                    // the commands are read-only, and a local run has no server to choose
                    "read-only" | "mode" => {}
                    _ => r.error(
                        key_at,
                        "refused: only `toolsets` of the github tool has an equivalent",
                    ),
                }
            }
        }
        _ => {
            r.error(at, "must be empty or a mapping with `toolsets`");
            return;
        }
    }
    let mut seen = Vec::new();
    for (i, toolset) in toolsets.iter().enumerate() {
        let names: Vec<&str> = if toolset == "default" {
            DEFAULT_TOOLSETS.to_vec()
        } else {
            vec![toolset.as_str()]
        };
        for name in names {
            match toolset_commands(name) {
                Some(commands) => {
                    for c in commands {
                        if !seen.contains(c) {
                            seen.push(*c);
                            out.push((format!("{at}.toolsets[{i}]"), Tool::Command((*c).into())));
                        }
                    }
                }
                None => r.error(
                    format!("{at}.toolsets[{i}]"),
                    format!("refused: the toolset {name:?} has no equivalent among the gh commands that only read"),
                ),
            }
        }
    }
}

/// Whether `reference` is pinned to a full commit SHA (`@` and 40 or 64 hex digits).
fn pinned(reference: &str) -> bool {
    reference.rsplit_once('@').is_some_and(|(_, sha)| {
        matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// `imports` or `skills`: each entry must be a remote reference pinned to a commit SHA.
fn references(r: &mut Reader, key: &str, value: &Value) {
    let items = match value {
        Value::Sequence(items) => items.clone(),
        Value::String(_) | Value::Mapping(_) => vec![value.clone()],
        _ => {
            r.error(key, "must be a list of references");
            return;
        }
    };
    let mut kept = false;
    for (i, item) in items.iter().enumerate() {
        let at = format!("{key}[{i}]");
        let reference = match item {
            Value::String(s) => Some(s.as_str()),
            Value::Mapping(m) => ["uses", "path"]
                .iter()
                .find_map(|k| m.get(*k).and_then(Value::as_str)),
            _ => None,
        };
        match reference {
            None => r.error(at, "must be a reference to a file"),
            Some(reference) if !reference.contains('@') => r.error(
                at,
                format!(
                    "refused: {reference:?} is not pinned to a commit SHA; a local file is not covered by the trust of this file"
                ),
            ),
            Some(reference) if !pinned(reference) => r.error(
                at,
                format!("refused: {reference:?} is not pinned to a commit SHA"),
            ),
            Some(_) => kept = true,
        }
    }
    if kept {
        r.warn(
            key,
            "kept for the host: the runner does not fetch it, so its content is not part of the prompt",
        );
    }
}

/// `on.workflow_dispatch.inputs`.
fn inputs(r: &mut Reader, on: &Value, order: &mut Vec<String>) -> BTreeMap<String, Input> {
    let mut out = BTreeMap::new();
    let Some(value) = on
        .get("workflow_dispatch")
        .and_then(|d| d.get("inputs"))
        .filter(|v| !v.is_null())
    else {
        return out;
    };
    let Value::Mapping(map) = value else {
        r.error(
            "on.workflow_dispatch.inputs",
            "must be a mapping of names to inputs",
        );
        return out;
    };
    for (name, value) in map {
        let Some(name) = name.as_str() else {
            r.error(
                "on.workflow_dispatch.inputs",
                format!("name {} is not a string", show(name)),
            );
            continue;
        };
        let at = format!("on.workflow_dispatch.inputs.{name}");
        if !is_input_name(name) {
            r.error(
                &at,
                "an input name is a letter or `_`, then letters, digits, `_` and `-`",
            );
            continue;
        }
        let map = match value {
            Value::Mapping(map) => map.clone(),
            Value::Null => Mapping::new(),
            _ => {
                r.error(at, "must be a mapping");
                continue;
            }
        };
        // GitHub's rule: an input is optional unless it says `required: true`
        let mut input = Input {
            description: None,
            default: None,
            required: false,
            extra: Mapping::new(),
        };
        for (key, value) in &map {
            let Some(key) = key.as_str() else {
                r.error(&at, format!("key {} is not a string", show(key)));
                continue;
            };
            let full = format!("{at}.{key}");
            match key {
                "description" => match value {
                    Value::String(s) => input.description = Some(s.clone()),
                    _ => r.error(full, format!("must be a string, not {}", show(value))),
                },
                "required" => match value {
                    Value::Bool(b) => input.required = *b,
                    _ => r.error(full, format!("must be true or false, not {}", show(value))),
                },
                "default" => match value {
                    Value::String(s) => input.default = Some(s.clone()),
                    Value::Bool(b) => input.default = Some(b.to_string()),
                    Value::Number(n) => input.default = Some(n.to_string()),
                    _ => r.error(
                        full,
                        format!(
                            "must be a string, a number or true or false, not {}",
                            show(value)
                        ),
                    ),
                },
                // GitHub's own keys, kept for the host's form
                "type" | "options" => {
                    input.extra.insert(Value::String(key.into()), value.clone());
                }
                _ => {
                    r.warn(full, "unknown key");
                    input.extra.insert(Value::String(key.into()), value.clone());
                }
            }
        }
        order.push(name.to_owned());
        out.insert(name.to_owned(), input);
    }
    out
}

/// GitHub's rule for an input name.
fn is_input_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The body as a template of [`expand`]: braces doubled, each `${{ expr }}` a placeholder or a
/// refusal.
fn template(r: &mut Reader, body: &str, inputs: &BTreeMap<String, Input>) -> String {
    let mut out = String::new();
    let mut rest = body;
    let escape = |out: &mut String, text: &str| {
        out.push_str(&text.replace('{', "{{").replace('}', "}}"));
    };
    while let Some(at) = rest.find("${{") {
        escape(&mut out, &rest[..at]);
        let after = &rest[at + 3..];
        let Some(end) = after.find("}}") else {
            r.error("body", "an expression `${{` is not closed with `}}`");
            escape(&mut out, &rest[at..]);
            return out;
        };
        let expression = after[..end].trim();
        rest = &after[end + 2..];
        let refuse = |r: &mut Reader, reason: &str| {
            let issue = Issue::new("body", format!("${{{{ {expression} }}}} {reason}"));
            if !r.errors.contains(&issue) {
                r.errors.push(issue);
            }
        };
        let path = !expression.is_empty()
            && expression
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
        if !path {
            refuse(
                r,
                "is not supported: a local run fills only a plain context value",
            );
            continue;
        }
        let input = expression
            .strip_prefix("inputs.")
            .or_else(|| expression.strip_prefix("github.event.inputs."));
        if let Some(name) = input {
            if inputs.contains_key(name) {
                out.push_str(&format!("{{inputs.{name}}}"));
            } else {
                refuse(
                    r,
                    "names an input that `on.workflow_dispatch.inputs` does not declare",
                );
            }
        } else if expand::is_refused(expression) {
            let context = expression.split('.').next().unwrap_or(expression);
            refuse(
                r,
                &format!("is refused: a local run has no {context} context"),
            );
        } else if expand::EVENT_EXPRESSIONS.contains(&expression) {
            out.push('{');
            out.push_str(expression);
            out.push('}');
        } else {
            refuse(r, "has no value in a local run");
        }
    }
    escape(&mut out, rest);
    out
}

/// Parses the text of the gh-aw file `file` into a script of [`Kind::GhAw`]. Reads nothing: an
/// import is not fetched.
pub fn parse(file: &Path, text: &str) -> Result<Script, Box<Invalid>> {
    let stem = format::file_stem(file);
    let invalid = |key: &str, reason: String| {
        Box::new(Invalid {
            file: file.to_owned(),
            name: stem.clone(),
            named: false,
            harness: None,
            errors: vec![Issue::new(key, reason)],
            warnings: Vec::new(),
        })
    };
    let (front, body) =
        format::split_frontmatter(text).map_err(|reason| invalid("frontmatter", reason.into()))?;
    let map = match serde_yaml_ng::from_str::<Value>(front) {
        Ok(Value::Mapping(map)) => map,
        Ok(_) => {
            return Err(invalid(
                "frontmatter",
                "not a mapping of keys to values".into(),
            ));
        }
        Err(e) => return Err(invalid("frontmatter", format!("not valid YAML: {e}"))),
    };

    let mut r = Reader::default();
    let mut engine_read = Engine {
        id: Some(DEFAULT_ENGINE.to_owned()),
        model: None,
        max_turns: None,
    };
    let mut gh_tools = Vec::new();
    let mut timeout = DEFAULT_TIMEOUT;
    let mut declared = BTreeMap::new();
    let mut input_order = Vec::new();
    let mut description = None;
    let mut title = None;
    let mut extra = Mapping::new();

    for (key, value) in &map {
        let Some(key) = key.as_str() else {
            r.error("frontmatter", format!("key {} is not a string", show(key)));
            continue;
        };
        let keep = |extra: &mut Mapping| {
            extra.insert(Value::String(key.to_owned()), value.clone());
        };
        match key {
            "engine" => engine_read = engine(&mut r, value),
            "tools" => gh_tools = tools(&mut r, value),
            "timeout-minutes" => {
                let max = MAX_TIMEOUT.as_secs() / 60;
                if let Some(m) = r.count(key, value, max) {
                    timeout = Duration::from_secs(m * 60);
                }
            }
            "on" => {
                declared = inputs(&mut r, value, &mut input_order);
                keep(&mut extra);
            }
            "safe-outputs" => keep(&mut extra),
            "description" => match value {
                Value::String(s) => description = Some(s.clone()),
                _ => r.error(key, format!("must be a string, not {}", show(value))),
            },
            "name" => match value {
                Value::String(s) => title = Some(s.clone()),
                _ => r.error(key, format!("must be a string, not {}", show(value))),
            },
            "imports" | "skills" => {
                references(&mut r, key, value);
                keep(&mut extra);
            }
            "network" => {
                r.warn(
                    key,
                    "has no effect locally: a local run has no network firewall",
                );
                keep(&mut extra);
            }
            "permissions" => {
                r.warn(
                    key,
                    "has no effect locally: the run uses your own GitHub login (gh), not a token of the workflow",
                );
                keep(&mut extra);
            }
            "runs-on" => {
                r.warn(key, "has no effect locally: the run is local");
                keep(&mut extra);
            }
            k if REFUSED_KEYS.contains(&k) => {
                r.error(key, "refused: it runs code the runner does not supervise")
            }
            _ => {
                r.warn(key, "has no effect in a local run");
                keep(&mut extra);
            }
        }
    }
    if !map.contains_key("on") {
        r.error("on", "missing: a gh-aw workflow has `on`");
    }

    let harness = engine_read.id;
    let mut tools = Vec::new();
    if let Some(engine) = &harness {
        let mut all = vec![("tools".to_owned(), Tool::Read)];
        all.extend(gh_tools);
        for (at, tool) in &all {
            match harness_tools(engine, tool) {
                Some(names) => {
                    for name in names {
                        if !tools.contains(&name) {
                            tools.push(name);
                        }
                    }
                }
                None => {
                    let issue = Issue::new(
                        at.clone(),
                        format!("refused: the engine {engine:?} has no equivalent of this tool"),
                    );
                    if !r.errors.contains(&issue) {
                        r.errors.push(issue);
                    }
                }
            }
        }
    }

    let name = if format::is_name(&stem) {
        Some(stem.clone())
    } else {
        r.error(
            "name",
            format!("the file name {stem:?} is not a valid name ({NAME_RULE}); rename the file"),
        );
        None
    };

    let body = format::body_of(body);
    if body.is_empty() {
        r.error("body", "empty: the body is the prompt");
    }
    let prompt = template(&mut r, body, &declared);

    match (name, harness) {
        (Some(name), Some(harness)) if r.errors.is_empty() => Ok(Script {
            file: file.to_owned(),
            kind: Kind::GhAw,
            name,
            description: description.or(title),
            harness,
            model: engine_read.model,
            tools,
            inputs: declared,
            input_order,
            output: Output::default(),
            timeout,
            max_turns: engine_read.max_turns,
            triggers: Vec::new(),
            prompt,
            extra,
            warnings: r.warnings,
        }),
        (_, harness) => Err(Box::new(Invalid {
            file: file.to_owned(),
            name: stem,
            named: true,
            harness,
            errors: r.errors,
            warnings: r.warnings,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_a_github_workflows_directory_are_workflows() {
        assert!(is_workflow_path(Path::new("/r/.github/workflows/a.md")));
        assert!(is_workflow_path(Path::new(".github/workflows/a.md")));
        assert!(!is_workflow_path(Path::new("/r/.agents/scripts/a.md")));
        assert!(!is_workflow_path(Path::new("/r/workflows/a.md")));
        assert!(!is_workflow_path(Path::new(
            "/r/.github/workflows/shared/a.md"
        )));
        assert!(!is_workflow_path(Path::new("a.md")));
    }

    #[test]
    fn gh_aw_frontmatter_has_on() {
        assert!(is_workflow("---\non: issues\n---\nx"));
        assert!(is_workflow("---\non: [\n---\nx"));
        assert!(!is_workflow("# Notes\n"));
        assert!(!is_workflow("---\ntitle: notes\n---\nx"));
    }

    #[test]
    fn pinned_references() {
        assert!(pinned(&format!("o/r/a.md@{}", "a".repeat(40))));
        assert!(!pinned("o/r/a.md@main"));
        assert!(!pinned("o/r/a.md@v1.2.3"));
        assert!(!pinned(&format!("o/r/a.md@{}", "g".repeat(40))));
    }

    #[test]
    fn braces_are_doubled_and_expressions_become_placeholders() {
        let mut r = Reader::default();
        let got = template(
            &mut r,
            "{a} ${{ github.repository }} ${{github.actor}}",
            &BTreeMap::new(),
        );
        assert_eq!(got, "{{a}} {github.repository} {github.actor}");
        assert!(r.errors.is_empty());
        template(&mut r, "${{ github.repository", &BTreeMap::new());
        assert_eq!(r.errors[0].key, "body");
    }
}
