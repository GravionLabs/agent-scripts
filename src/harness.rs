//! Harness definitions (ADR 0019 "Harness call"): how an agent CLI is called in print mode with the
//! tools of a script only and without the settings of the repository. Templates expand per argv
//! element and never go through a shell.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::triggered;

/// One harness. An empty list means that the harness has no such arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Harness {
    pub id: String,
    /// The program and its fixed arguments.
    pub command: Vec<String>,
    /// Added when the script sets a model; `{model}` is replaced inside an element.
    pub model_args: Vec<String>,
    /// The headless call; `{prompt}` is replaced inside an element. With `print_stdin` it is passed
    /// as it is.
    pub print_args: Vec<String>,
    /// The prompt goes to the standard input of the harness instead of into `print_args`, which
    /// then cannot have `{prompt}` (`printStdin` in `config.json`).
    pub print_stdin: bool,
    /// The tools that exist; `{tools}` is replaced by the comma-joined tool names.
    pub tools_args: Vec<String>,
    /// Repeated per tool entry; `{tool}` is replaced by the entry as written.
    pub allow_tool_args: Vec<String>,
    /// Keep the harness settings of the repository out.
    pub isolate_args: Vec<String>,
    /// Limit the turns of the call; `{turns}` is replaced by the number. A harness without them
    /// refuses a script with a turn limit.
    pub max_turns_args: Vec<String>,
    /// How a triggered run is limited; a harness without it refuses one.
    pub triggered: Option<Triggered>,
}

/// The call of a triggered run (ADR 0020): its tools are those of the script that are listed here,
/// limited by permission rules in the syntax of claude (`Read(//path/**)`, `Edit(//path/**)`), and
/// the harness answers with the JSON result of claude, which names the denied tool calls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Triggered {
    /// Tools that only read.
    pub read_tools: Vec<String>,
    /// Tools that write files; `Edit` rules limit them.
    pub write_tools: Vec<String>,
    /// In place of `isolate_args`: no setting of the user or the repository applies, nothing asks.
    pub args: Vec<String>,
    /// `{settings}` is replaced by the permission rules as JSON.
    pub settings_args: Vec<String>,
}

/// The argv of a triggered call and the tool entries of the script it leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TriggeredArgv {
    pub argv: Vec<String>,
    pub dropped: Vec<String>,
}

/// What a script puts into the argv.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub model: Option<&'a str>,
    /// The turn limit of the script ([`crate::format::Script::max_turns`]).
    pub max_turns: Option<u32>,
    pub tools: &'a [String],
    pub prompt: &'a str,
}

/// Text no argv element of a script may carry, whatever the harness.
const BYPASS: &str = "bypassPermissions";

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The triggered call of claude. `--restricted` ignores the user, project and local settings and
/// keeps the file tools in the working directory, `--safe-mode` loads no hooks, plugins, MCP servers
/// or memory files; the login is still used.
fn claude_triggered() -> Triggered {
    Triggered {
        read_tools: strings(&["Read", "Grep", "Glob"]),
        write_tools: strings(&["Edit", "Write"]),
        args: strings(&[
            "--restricted",
            "--safe-mode",
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--disable-slash-commands",
            "--permission-mode",
            "dontAsk",
            "--permission-prompts",
            "none",
            "--output-format",
            "json",
        ]),
        settings_args: strings(&["--settings", "{settings}"]),
    }
}

/// The built-in definitions. `copilot` has no `isolate_args`: it reads
/// `.github/copilot/settings.json` of the repository and has no flag to skip it, so it runs no
/// script.
pub fn builtins() -> Vec<Harness> {
    vec![
        Harness {
            id: "claude".into(),
            command: strings(&["claude"]),
            model_args: strings(&["--model", "{model}"]),
            print_args: strings(&["-p"]),
            print_stdin: true,
            tools_args: strings(&["--tools", "{tools}"]),
            allow_tool_args: strings(&["--allowedTools", "{tool}"]),
            isolate_args: strings(&["--setting-sources", "user", "--strict-mcp-config"]),
            max_turns_args: strings(&["--max-turns", "{turns}"]),
            triggered: Some(claude_triggered()),
        },
        Harness {
            id: "copilot".into(),
            command: strings(&["copilot"]),
            model_args: strings(&["--model", "{model}"]),
            print_args: strings(&["-p", "{prompt}"]),
            print_stdin: false,
            tools_args: strings(&["--available-tools", "{tools}"]),
            allow_tool_args: strings(&["--allow-tool", "{tool}"]),
            isolate_args: Vec::new(),
            // copilot has no turn limit
            max_turns_args: Vec::new(),
            // not before its tool names are verified
            triggered: None,
        },
    ]
}

/// The definition of `id`: the one of the host, else the one of the user config file `config`, else
/// the built-in. Each replaces the others as a whole. A config file that cannot be understood is an
/// error: it may have meant to replace the built-in.
pub fn find(id: &str, host: &[Harness], config: Option<&Path>) -> Result<Harness, String> {
    if let Some(h) = host.iter().find(|h| h.id == id) {
        return Ok(h.clone());
    }
    if let Some(file) = config
        && let Some(h) = from_config(id, file).map_err(|e| format!("{}: {e}", file.display()))?
    {
        return Ok(h);
    }
    builtins()
        .into_iter()
        .find(|h| h.id == id)
        .ok_or_else(|| format!("unknown harness {id:?}"))
}

/// `harnesses.<id>` of the config file; `None` when the file or the entry does not exist.
fn from_config(id: &str, file: &Path) -> Result<Option<Harness>, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot be read: {e}")),
    };
    let config: Value = serde_json::from_str(&text).map_err(|e| format!("not valid JSON: {e}"))?;
    let config = config.as_object().ok_or("must be a JSON object")?;
    let Some(harnesses) = config.get("harnesses") else {
        return Ok(None);
    };
    let harnesses = harnesses.as_object().ok_or("harnesses must be an object")?;
    harnesses
        .get(id)
        .map(|entry| parse(id, entry).map_err(|e| format!("harnesses.{id}: {e}")))
        .transpose()
}

fn parse(id: &str, entry: &Value) -> Result<Harness, String> {
    let entry = entry.as_object().ok_or("must be an object")?;
    let list = |key: &str| -> Result<Vec<String>, String> {
        let Some(value) = entry.get(key) else {
            return Ok(Vec::new());
        };
        value
            .as_array()
            .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| format!("{key} must be an array of strings"))
    };
    let flag = |key: &str| -> Result<bool, String> {
        entry.get(key).map_or(Ok(false), |value| {
            value
                .as_bool()
                .ok_or_else(|| format!("{key} must be true or false"))
        })
    };
    Ok(Harness {
        id: id.to_owned(),
        command: list("command")?,
        model_args: list("modelArgs")?,
        print_args: list("printArgs")?,
        print_stdin: flag("printStdin")?,
        tools_args: list("toolsArgs")?,
        allow_tool_args: list("allowToolArgs")?,
        isolate_args: list("isolateArgs")?,
        max_turns_args: list("maxTurnsArgs")?,
        // the list of a triggered run is fixed: a config file cannot set or widen it
        triggered: None,
    })
}

/// The name of the tool of an entry: the part before its `(`.
fn tool_name(entry: &str) -> &str {
    entry.split_once('(').map_or(entry, |(name, _)| name)
}

/// A value of a script that becomes an argument of its own must not read as an option of the
/// harness, nor ask to bypass the permission checks.
fn checked<'a>(what: &str, value: &'a str) -> Result<&'a str, String> {
    if value.is_empty() || value.starts_with('-') || value.contains(BYPASS) {
        return Err(format!("{what} {value:?} is not allowed"));
    }
    Ok(value)
}

fn expand<'a>(
    template: &'a [String],
    placeholder: &'a str,
    value: &'a str,
) -> impl Iterator<Item = String> + 'a {
    template.iter().map(move |t| t.replace(placeholder, value))
}

fn takes(template: &[String], placeholder: &str) -> bool {
    template.iter().any(|a| a.contains(placeholder))
}

/// Appends `max_turns_args` with the turn limit of the call, or refuses it.
fn limit_turns(harness: &Harness, call: &Call<'_>, argv: &mut Vec<String>) -> Result<(), String> {
    let Some(turns) = call.max_turns else {
        return Ok(());
    };
    if !takes(&harness.max_turns_args, "{turns}") {
        return Err(format!(
            "the script limits the turns to {turns}, and the harness {:?} has no turn limit (maxTurnsArgs with {{turns}})",
            harness.id
        ));
    }
    argv.extend(expand(
        &harness.max_turns_args,
        "{turns}",
        &turns.to_string(),
    ));
    Ok(())
}

impl Harness {
    /// The argv of a call: `command`, `isolate_args`, `model_args` when a model is set,
    /// `tools_args`, `allow_tool_args` per tool entry, `print_args`. An error is the reason why the
    /// call is refused: the harness cannot be limited, or a value of the script is not allowed.
    ///
    /// With [`Harness::print_stdin`] (the built-in `claude`) the argv does **not** hold the prompt:
    /// whoever starts it has to write [`Call::prompt`], unchanged, to the standard input of the
    /// process and then close it.
    pub fn argv(&self, call: Call<'_>) -> Result<Vec<String>, String> {
        let id = &self.id;
        if self.command.first().is_none_or(|p| p.trim().is_empty()) {
            return Err(format!("the harness {id:?} has no command"));
        }
        if self.isolate_args.is_empty() {
            let why = if id == "copilot" {
                ": copilot reads .github/copilot/settings.json of the repository and has no flag to skip it"
            } else {
                ""
            };
            return Err(format!(
                "the harness {id:?} has no isolateArgs, so it cannot keep the settings of the repository out{why}"
            ));
        }
        if !takes(&self.tools_args, "{tools}") {
            return Err(format!(
                "the harness {id:?} has no toolsArgs with {{tools}}, so its tools cannot be limited"
            ));
        }
        self.takes_prompt()?;

        let mut argv = self.command.clone();
        argv.extend(self.isolate_args.iter().cloned());
        if let Some(model) = call.model {
            let model = checked("the model", model)?;
            argv.extend(expand(&self.model_args, "{model}", model));
        }
        limit_turns(self, &call, &mut argv)?;
        let mut names: Vec<&str> = Vec::new();
        for entry in call.tools {
            checked("the tool", entry)?;
            let name = checked("the tool name of the entry", tool_name(entry))
                .map_err(|_| format!("the tool {entry:?} is not allowed"))?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
        argv.extend(expand(&self.tools_args, "{tools}", &names.join(",")));
        for entry in call.tools {
            argv.extend(expand(&self.allow_tool_args, "{tool}", entry));
        }
        self.print(&mut argv, call.prompt);
        Ok(argv)
    }

    /// The argv of a triggered call in the directory `root` (a rule path): `command`, the triggered
    /// `args`, `model_args`, `tools_args` with the listed tools of the script, the permission rules
    /// and `print_args`. With `writes` unset no tool that writes is given. An error is the reason
    /// why the call is refused; there is no fallback to [`Harness::argv`].
    pub(crate) fn triggered_argv(
        &self,
        call: Call<'_>,
        root: &str,
        writes: bool,
    ) -> Result<TriggeredArgv, String> {
        let id = &self.id;
        let Some(limits) = &self.triggered else {
            return Err(format!(
                "the harness {id:?} has no list of tools for triggered runs, so it runs none (only the built-in claude has one)"
            ));
        };
        if self.command.first().is_none_or(|p| p.trim().is_empty()) {
            return Err(format!("the harness {id:?} has no command"));
        }
        self.takes_prompt()?;
        if !takes(&self.tools_args, "{tools}")
            || !takes(&limits.settings_args, "{settings}")
            || limits.args.is_empty()
        {
            return Err(format!(
                "the harness {id:?} cannot limit a triggered run: it needs toolsArgs, triggered args and settings args"
            ));
        }
        let mut argv = self.command.clone();
        argv.extend(limits.args.iter().cloned());
        if let Some(model) = call.model {
            let model = checked("the model", model)?;
            argv.extend(expand(&self.model_args, "{model}", model));
        }
        limit_turns(self, &call, &mut argv)?;
        let mut names: Vec<&str> = Vec::new();
        let mut allow: Vec<String> = Vec::new();
        let mut dropped: Vec<String> = Vec::new();
        for entry in call.tools {
            checked("the tool", entry)?;
            let name = tool_name(entry);
            let write = limits.write_tools.iter().any(|t| t == name);
            let read = limits.read_tools.iter().any(|t| t == name);
            // `None` for the whole directory, `Err` for a rule that cannot be proven
            let scope = match entry[name.len()..].strip_prefix('(') {
                None => Ok(None),
                // only the rules of Read and Edit are known to limit a path
                Some(_) if matches!(name, "Grep" | "Glob") => Err(()),
                Some(rest) => rest
                    .strip_suffix(')')
                    .and_then(|scope| triggered::scope_below(root, scope))
                    .map(Some)
                    .ok_or(()),
            };
            let Ok(scope) = scope else {
                dropped.push(entry.clone());
                continue;
            };
            if !(read || write && writes) {
                dropped.push(entry.clone());
                continue;
            }
            if !names.contains(&name) {
                names.push(name);
            }
            let rule = if write {
                Some("Edit")
            } else {
                (name == "Read").then_some("Read")
            };
            if let Some(rule) = rule {
                let path = scope.unwrap_or_else(|| format!("{root}/**"));
                let rule = format!("{rule}({path})");
                if !allow.contains(&rule) {
                    allow.push(rule);
                }
            }
        }
        argv.extend(expand(&self.tools_args, "{tools}", &names.join(",")));
        let settings = triggered::settings(root, &allow);
        argv.extend(expand(&limits.settings_args, "{settings}", &settings));
        self.print(&mut argv, call.prompt);
        Ok(TriggeredArgv { argv, dropped })
    }

    /// The prompt has exactly one way to the harness: `{prompt}` in `print_args`, or `print_stdin`.
    fn takes_prompt(&self) -> Result<(), String> {
        let id = &self.id;
        match (self.print_stdin, takes(&self.print_args, "{prompt}")) {
            (true, true) => Err(format!(
                "the harness {id:?} has printStdin, so its printArgs cannot have {{prompt}}"
            )),
            (false, false) => Err(format!(
                "the harness {id:?} has neither printStdin nor printArgs with {{prompt}}"
            )),
            _ => Ok(()),
        }
    }

    /// Appends `print_args`, with the prompt unless it goes to the standard input.
    fn print(&self, argv: &mut Vec<String>, prompt: &str) {
        if self.print_stdin {
            argv.extend(self.print_args.iter().cloned());
            return;
        }
        // A prompt such as a Markdown list starts with `-`, which a harness reads as an option.
        let guarded;
        let prompt = if prompt.starts_with('-') || prompt == BYPASS {
            guarded = format!("\n{prompt}");
            &guarded
        } else {
            prompt
        };
        argv.extend(expand(&self.print_args, "{prompt}", prompt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude() -> Harness {
        builtins().remove(0)
    }

    fn argv(h: &Harness, model: Option<&str>, tools: &[&str], prompt: &str) -> Vec<String> {
        let tools = strings(tools);
        h.argv(Call {
            model,
            max_turns: None,
            tools: &tools,
            prompt,
        })
        .unwrap()
    }

    #[test]
    fn the_argv_of_claude() {
        let got = argv(
            &claude(),
            Some("sonnet"),
            &[
                "Read",
                "Bash(git status)",
                "Bash(git log:*)",
                "Read",
                "Grep",
            ],
            "do {tools} $(x)\n'y'",
        );
        assert_eq!(
            got,
            [
                "claude",
                "--setting-sources",
                "user",
                "--strict-mcp-config",
                "--model",
                "sonnet",
                "--tools",
                "Read,Bash,Grep",
                "--allowedTools",
                "Read",
                "--allowedTools",
                "Bash(git status)",
                "--allowedTools",
                "Bash(git log:*)",
                "--allowedTools",
                "Read",
                "--allowedTools",
                "Grep",
                "-p",
            ]
        );
    }

    #[test]
    fn no_tools_and_no_model() {
        assert_eq!(
            argv(&claude(), None, &[], "p"),
            [
                "claude",
                "--setting-sources",
                "user",
                "--strict-mcp-config",
                "--tools",
                "",
                "-p"
            ]
        );
    }

    #[test]
    fn the_argv_of_copilot_once_it_has_isolation() {
        let mut copilot = builtins().remove(1);
        copilot.isolate_args = strings(&["--isolated"]);
        assert_eq!(
            argv(&copilot, Some("auto"), &["shell(git:*)"], "p"),
            [
                "copilot",
                "--isolated",
                "--model",
                "auto",
                "--available-tools",
                "shell",
                "--allow-tool",
                "shell(git:*)",
                "-p",
                "p"
            ]
        );
    }

    fn refusal(h: &Harness, model: Option<&str>, tools: &[&str]) -> String {
        let tools = strings(tools);
        h.argv(Call {
            model,
            max_turns: None,
            tools: &tools,
            prompt: "p",
        })
        .unwrap_err()
    }

    #[test]
    fn a_turn_limit_needs_a_harness_that_has_one() {
        let call = |max_turns| Call {
            model: None,
            max_turns,
            tools: &[],
            prompt: "p",
        };
        let got = claude().argv(call(Some(5))).unwrap();
        let at = got.iter().position(|a| a == "--max-turns").unwrap();
        assert_eq!(got[at + 1], "5");
        assert!(
            !claude()
                .argv(call(None))
                .unwrap()
                .contains(&"--max-turns".to_owned())
        );
        let triggered = claude().triggered_argv(call(Some(5)), "//w", true).unwrap();
        assert!(triggered.argv.contains(&"--max-turns".to_owned()));
        let mut copilot = builtins().remove(1);
        copilot.isolate_args = strings(&["--isolated"]);
        assert!(copilot.argv(call(None)).is_ok());
        assert!(
            copilot
                .argv(call(Some(5)))
                .unwrap_err()
                .contains("no turn limit")
        );
    }

    #[test]
    fn a_harness_that_cannot_be_limited_is_refused() {
        let copilot = builtins().remove(1);
        assert!(refusal(&copilot, None, &[]).contains(".github/copilot/settings.json"));
        for broken in [
            Harness {
                isolate_args: Vec::new(),
                ..claude()
            },
            Harness {
                tools_args: Vec::new(),
                ..claude()
            },
            Harness {
                tools_args: strings(&["--tools", "all"]),
                ..claude()
            },
            Harness {
                print_stdin: false,
                ..claude()
            },
            Harness {
                command: Vec::new(),
                ..claude()
            },
        ] {
            refusal(&broken, None, &[]);
        }
    }

    #[test]
    fn a_script_cannot_put_an_option_into_the_argv() {
        for flag in [
            "--dangerously-skip-permissions",
            "--allow-all",
            "--allow-all-tools",
            "bypassPermissions",
            "--permission-mode=bypassPermissions",
            "-x",
            "",
        ] {
            refusal(&claude(), Some(flag), &[]);
            refusal(&claude(), None, &["Read", flag]);
        }
        refusal(&claude(), None, &["(git status)"]);
        refusal(&claude(), None, &["-x(y)"]);
    }

    /// A harness that gets the prompt as an argument.
    fn argument() -> Harness {
        Harness {
            print_args: strings(&["-p", "{prompt}"]),
            print_stdin: false,
            ..claude()
        }
    }

    #[test]
    fn the_prompt_goes_one_way_and_the_message_names_the_field() {
        assert!(claude().print_stdin);
        assert!(!builtins()[1].print_stdin);
        let both = Harness {
            print_stdin: true,
            ..argument()
        };
        let neither = Harness {
            print_stdin: false,
            ..claude()
        };
        let call = Call {
            model: None,
            max_turns: None,
            tools: &[],
            prompt: "p",
        };
        for harness in [both, neither] {
            let plain = harness.argv(call).unwrap_err();
            assert!(plain.contains("printStdin"), "{plain}");
            let triggered = harness.triggered_argv(call, "//w", true).unwrap_err();
            assert_eq!(triggered, plain);
        }
        // `printArgs` as they are, also none
        let bare = Harness {
            print_args: Vec::new(),
            ..claude()
        };
        assert_eq!(bare.argv(call).unwrap().last().unwrap(), "");
        let braces = Harness {
            print_args: strings(&["--run={other}"]),
            ..claude()
        };
        assert_eq!(braces.argv(call).unwrap().last().unwrap(), "--run={other}");
    }

    #[test]
    fn print_stdin_of_the_config_is_true_or_false() {
        for (entry, expected) in [
            (r#"{}"#, Some(false)),
            (r#"{"printStdin": false}"#, Some(false)),
            (r#"{"printStdin": true}"#, Some(true)),
            (r#"{"printStdin": "true"}"#, None),
            (r#"{"printStdin": 1}"#, None),
            (r#"{"printStdin": null}"#, None),
        ] {
            let got = parse("h", &serde_json::from_str(entry).unwrap());
            match expected {
                Some(expected) => assert_eq!(got.unwrap().print_stdin, expected, "{entry}"),
                None => assert_eq!(got.unwrap_err(), "printStdin must be true or false"),
            }
        }
    }

    #[test]
    fn a_prompt_never_starts_like_an_option() {
        for prompt in [
            "--dangerously-skip-permissions",
            "--allow-all",
            "- a list",
            "bypassPermissions",
        ] {
            let got = argv(&argument(), None, &[], prompt);
            assert_eq!(got.last().unwrap(), &format!("\n{prompt}"));
        }
    }

    #[test]
    fn a_triggered_call_has_the_listed_tools_only_and_rules_inside_the_directory() {
        let tools = strings(&[
            "Read",
            "Grep",
            "Glob(src/**)",
            "Edit(docs/**)",
            "Write(//w/out.md)",
            "Edit(/etc/**)",
            "Write(../x)",
            "Read(~/.ssh/**)",
            "Bash",
            "Bash(git status)",
            "Task",
            "Agent",
            "WebFetch",
            "WebSearch",
            "mcp__poimen__start_agent",
            "read",
            "Edit(docs/**",
        ]);
        let call = Call {
            model: Some("sonnet"),
            max_turns: None,
            tools: &tools,
            prompt: "- p",
        };
        let got = claude().triggered_argv(call, "//w", true).unwrap();
        assert_eq!(got.dropped, [&tools[2..3], &tools[5..]].concat());
        let settings = triggered::settings(
            "//w",
            &strings(&["Read(//w/**)", "Edit(//w/docs/**)", "Edit(//w/out.md)"]),
        );
        let mut expected = strings(&["claude"]);
        expected.extend(claude_triggered().args);
        expected.extend(strings(&[
            "--model",
            "sonnet",
            "--tools",
            "Read,Grep,Edit,Write",
            "--settings",
            &settings,
            "-p",
        ]));
        assert_eq!(got.argv, expected);
        assert!(
            !got.argv
                .iter()
                .any(|a| a == "--allowedTools" || a == "user")
        );

        // without writes
        let got = claude().triggered_argv(call, "//w", false).unwrap();
        assert!(got.argv.windows(2).any(|a| a == ["--tools", "Read,Grep"]));
        assert!(got.dropped.contains(&"Edit(docs/**)".to_owned()));
        // a trigger never adds a tool
        let none = Call { tools: &[], ..call };
        let got = claude().triggered_argv(none, "//w", true).unwrap();
        assert!(got.argv.windows(2).any(|a| a == ["--tools", ""]));
    }

    #[test]
    fn the_rules_of_a_triggered_call_deny_protected_paths_in_any_case() {
        let settings: Value = serde_json::from_str(&triggered::settings("//w", &[])).unwrap();
        let deny = settings["permissions"]["deny"].as_array().unwrap();
        assert_eq!(deny.len(), 24);
        for rule in [
            "Edit(//w/**/.[gG][iI][tT])",
            "Edit(//w/**/.[gG][iI][tT]/**)",
            "Edit(//w/**/[cC][lL][aA][uU][dD][eE].[mM][dD])",
        ] {
            assert!(deny.contains(&Value::from(rule)), "{rule}");
        }
    }

    #[test]
    fn a_harness_without_a_triggered_list_has_no_triggered_call() {
        let call = Call {
            model: None,
            max_turns: None,
            tools: &[],
            prompt: "p",
        };
        let mut copilot = builtins().remove(1);
        copilot.isolate_args = strings(&["--isolated"]);
        let no_settings = Harness {
            triggered: Some(Triggered {
                settings_args: Vec::new(),
                ..claude_triggered()
            }),
            ..claude()
        };
        for harness in [builtins().remove(1), copilot, no_settings] {
            harness.triggered_argv(call, "//w", true).unwrap_err();
        }
        for flag in ["--dangerously-skip-permissions", "bypassPermissions"] {
            let tools = strings(&["Read", flag]);
            let call = Call {
                tools: &tools,
                ..call
            };
            claude().triggered_argv(call, "//w", true).unwrap_err();
        }
    }

    #[test]
    fn the_host_wins_over_the_config_and_the_config_over_a_built_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.json");
        assert_eq!(find("claude", &[], Some(&file)).unwrap(), claude());
        std::fs::write(
            &file,
            r#"{"harnesses": {"claude": {"command": ["mine"]}, "bad": {"command": "x"}}}"#,
        )
        .unwrap();
        let mine = find("claude", &[], Some(&file)).unwrap();
        assert_eq!(mine.command, ["mine"]);
        // replaced as a whole, not merged
        assert!(mine.isolate_args.is_empty());
        assert!(mine.triggered.is_none());
        assert_eq!(find("copilot", &[], Some(&file)).unwrap(), builtins()[1]);
        let host = Harness {
            command: strings(&["hosts"]),
            ..claude()
        };
        assert_eq!(
            find("claude", std::slice::from_ref(&host), Some(&file)).unwrap(),
            host
        );
        assert!(
            find("bad", &[], Some(&file))
                .unwrap_err()
                .contains("command")
        );
        assert!(
            find("nope", &[], Some(&file))
                .unwrap_err()
                .contains("unknown harness")
        );
        std::fs::write(&file, "{").unwrap();
        assert!(
            find("claude", &[], Some(&file))
                .unwrap_err()
                .contains("not valid JSON")
        );
    }
}
