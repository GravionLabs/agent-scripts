//! `agent-scripts run --triggered` (ADR 0020), with the fake harness of
//! `tests/helpers/fake_harness.rs` in place of claude. Every directory, also the home directory of
//! the runner, is inside a temporary directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use agent_scripts::harness;
use agent_scripts::run::{Blocked, Host, Request, Status};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::{isolate, no_home};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-harness");

/// What claude prints for an answer without a denied call.
const DONE: &str = r#"{"is_error":false,"result":"answer","permission_denials":[]}"#;

struct Setup {
    root: TempDir,
}

impl Setup {
    /// A work directory, a home directory, and the fake harness as `claude` on the `PATH`.
    fn new() -> Setup {
        let setup = Setup {
            root: tempfile::tempdir().expect("temp dir"),
        };
        for dir in ["work", "home", "config", "state", "bin"] {
            fs::create_dir(setup.path(dir)).unwrap();
        }
        let claude = setup.path(if cfg!(windows) {
            "bin/claude.exe"
        } else {
            "bin/claude"
        });
        #[cfg(unix)]
        std::os::unix::fs::symlink(FAKE, &claude).unwrap();
        #[cfg(not(unix))]
        fs::copy(FAKE, &claude).map(|_| ()).unwrap();
        setup
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.path().join(path)
    }

    fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn script(&self, front: &str) -> PathBuf {
        self.write("scripts/s.md", &format!("---\n{front}\n---\ndo it\n"))
    }

    /// Runs with `--json`; the harness is found on a `PATH` that has the fake `claude` and `git`.
    fn run(&self, script: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        let path = std::env::join_paths(std::iter::once(self.path("bin")).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-scripts"));
        isolate(&mut command, &self.path("home"))
            .arg("run")
            .arg(script)
            .arg("--json")
            .args(args)
            .current_dir(self.path("work"))
            .env("PATH", path)
            .env("AGENT_SCRIPTS_CONFIG_DIR", self.path("config"))
            .env("AGENT_SCRIPTS_STATE_DIR", self.path("state"))
            .env("FAKE_RECORD", self.path("record"))
            .env("FAKE_STDOUT", DONE)
            .env("GIT_CEILING_DIRECTORIES", self.root.path())
            .env("GIT_CONFIG_GLOBAL", self.path("no-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(env.iter().copied())
            .output()
            .expect("the agent-scripts binary starts")
    }

    /// The exit code, the record and the standard error of a triggered run.
    fn triggered(
        &self,
        script: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> (i32, Value, String) {
        let mut all = vec!["--triggered"];
        all.extend(args);
        let out = self.run(script, &all, env);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let record =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {stderr}"));
        (out.status.code().expect("an exit code"), record, stderr)
    }

    /// The arguments the harness got.
    fn argv(&self) -> Vec<String> {
        argv(&self.path("record"))
    }

    fn started(&self) -> bool {
        self.path("record").exists()
    }

    /// Asserts a refusal before any harness started; returns the standard error.
    fn refused(&self, script: &Path, args: &[&str]) -> String {
        let (code, record, stderr) = self.triggered(script, args, &[]);
        assert_eq!(
            (code, &record["status"]),
            (6, &json!("refused")),
            "{record}"
        );
        assert!(!self.started(), "the harness started");
        stderr
    }
}

fn argv(record: &Path) -> Vec<String> {
    let text = fs::read_to_string(record).unwrap();
    let mut values: Vec<String> = text.split_terminator('\0').map(str::to_owned).collect();
    // the working directory and the mark
    values.truncate(values.len() - 2);
    values
}

/// The value after the argument `name`.
fn after<'a>(argv: &'a [String], name: &str) -> &'a str {
    let at = argv.iter().position(|a| a == name).expect(name);
    &argv[at + 1]
}

/// Asserts the argv of a triggered claude: no user setting source, no MCP server, nothing asks.
fn limited(argv: &[String], tools: &str) {
    assert_eq!(after(argv, "--setting-sources"), "");
    assert_eq!(after(argv, "--mcp-config"), r#"{"mcpServers":{}}"#);
    assert_eq!(after(argv, "--permission-mode"), "dontAsk");
    assert_eq!(after(argv, "--permission-prompts"), "none");
    assert_eq!(after(argv, "--output-format"), "json");
    for flag in ["--restricted", "--safe-mode", "--strict-mcp-config"] {
        assert!(argv.iter().any(|a| a == flag), "{flag}: {argv:?}");
    }
    assert!(!argv.iter().any(|a| a == "user" || a == "--allowedTools"));
    assert_eq!(after(argv, "--tools"), tools);
}

const FRONT: &str = "tools: [Read, \"Edit(docs/**)\", Bash, \"Bash(git push)\", Task, WebFetch, mcp__x__y, \"Write(/etc/**)\"]\noutput: { target: file, path: out.md }";
const DROPPED: [&str; 6] = [
    "Bash",
    "Bash(git push)",
    "Task",
    "WebFetch",
    "mcp__x__y",
    "Write(/etc/**)",
];

#[test]
fn a_triggered_run_gets_the_limits_and_names_what_it_dropped() {
    let s = Setup::new();
    let script = s.script(FRONT);
    let input = s.path("input");
    let env = [("FAKE_STDIN", input.to_str().unwrap())];
    let (code, record, stderr) = s.triggered(&script, &[], &env);
    assert_eq!(code, 0, "{record} {stderr}");
    assert_eq!(record["text"], "answer");
    assert_eq!(record["droppedTools"], json!(DROPPED));
    assert!(stderr.contains("not given to a triggered run: Bash, "));
    assert_eq!(fs::read_to_string(s.path("work/out.md")).unwrap(), "answer");
    let argv = s.argv();
    limited(&argv, "Read,Edit");
    let settings: Value = serde_json::from_str(after(&argv, "--settings")).unwrap();
    let allow = settings["permissions"]["allow"].as_array().unwrap();
    assert_eq!(allow.len(), 2, "{allow:?}");
    for (rule, start, end) in [
        (&allow[0], "Read(//", "/work/**)"),
        (&allow[1], "Edit(//", "/work/docs/**)"),
    ] {
        let rule = rule.as_str().unwrap();
        assert!(rule.starts_with(start) && rule.ends_with(end), "{rule}");
    }
    assert!(
        settings["permissions"]
            .get("additionalDirectories")
            .is_none()
    );
    assert_eq!(argv.last().unwrap(), "-p");
    let prompt = fs::read_to_string(input).unwrap();
    assert!(prompt.starts_with("do it\n"), "{prompt}");
    assert!(prompt.contains("NEEDS-DECISION:"), "{prompt}");
}

#[test]
fn a_manual_run_is_unchanged() {
    let s = Setup::new();
    let script = s.script(FRONT);
    let input = s.path("input");
    let out = s.run(&script, &[], &[("FAKE_STDIN", input.to_str().unwrap())]);
    assert_eq!(out.status.code(), Some(0));
    let record: Value = serde_json::from_slice(&out.stdout).unwrap();
    // the answer is what the harness printed, whatever it is
    assert_eq!(record["text"], DONE);
    assert!(record.get("droppedTools").is_none(), "{record}");
    let mut expected: Vec<String> = [
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--tools",
        "Read,Edit,Bash,Task,WebFetch,mcp__x__y,Write",
    ]
    .map(str::to_owned)
    .to_vec();
    for tool in ["Read", "Edit(docs/**)"].iter().chain(&DROPPED) {
        expected.extend(["--allowedTools".to_owned(), (*tool).to_owned()]);
    }
    expected.push("-p".to_owned());
    assert_eq!(s.argv(), expected);
    assert_eq!(fs::read_to_string(input).unwrap(), "do it");
    // a marker in a manual run means nothing
    fs::remove_file(s.path("work/out.md")).unwrap();
    let out = s.run(&script, &[], &[("FAKE_STDOUT", "NEEDS-DECISION: x")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(s.path("work/out.md").exists());
}

#[test]
fn a_harness_without_a_triggered_list_is_refused_without_a_fallback() {
    let s = Setup::new();
    let stderr = s.refused(&s.script("harness: copilot"), &[]);
    assert!(
        stderr.contains("no list of tools for triggered runs"),
        "{stderr}"
    );
    // a definition of the user config replaces the built-in and cannot bring a list
    s.write(
        "config/config.json",
        &json!({"harnesses": {"claude": {
            "command": ["claude"], "toolsArgs": ["--tools", "{tools}"],
            "printArgs": ["-p", "{prompt}"], "isolateArgs": ["--isolate"],
            "triggered": {"readTools": ["Bash"]},
        }}})
        .to_string(),
    );
    let stderr = s.refused(&s.script("tools: [Bash]"), &[]);
    assert!(
        stderr.contains("no list of tools for triggered runs"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn the_home_directory_and_the_configuration_are_refused() {
    let s = Setup::new();
    let script = s.script("tools: []");
    fs::create_dir_all(s.path("home/.claude/projects")).unwrap();
    std::os::unix::fs::symlink(s.path("home"), s.path("work/home")).unwrap();
    for dir in [
        "home",
        "",
        "work/home",
        "home/.claude",
        "home/.claude/projects",
        "config",
    ] {
        let dir = s.path(dir);
        let stderr = s.refused(&script, &["--dir", dir.to_str().unwrap()]);
        assert!(stderr.contains("does not start in"), "{dir:?}: {stderr}");
    }
    // a directory whose name would widen a rule
    fs::create_dir(s.path("a*")).unwrap();
    let stderr = s.refused(&script, &["--dir", s.path("a*").to_str().unwrap()]);
    assert!(stderr.contains("permission rule"), "{stderr}");
}

/// Without `AGENT_SCRIPTS_CONFIG_DIR`: neither directory of the rule, whichever is in use.
#[cfg(unix)]
#[test]
fn both_config_directories_of_the_platform_are_refused() {
    let s = Setup::new();
    let script = s.script("tools: []");
    // outside the home, so nothing else protects it
    let new = s.path("xdg/agent-scripts");
    let old = s.path("home/Library/Application Support/agent-scripts");
    fs::create_dir_all(old.join("scripts")).unwrap();
    let env = [
        ("AGENT_SCRIPTS_CONFIG_DIR", ""),
        ("XDG_CONFIG_HOME", s.path("xdg").to_str().unwrap()),
    ]
    .map(|(name, value)| (name, value.to_owned()));
    let env: Vec<(&str, &str)> = env.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let mut dirs = vec![new.clone()];
    if cfg!(target_os = "macos") {
        dirs.push(old);
    }
    // first the old one is in use on macOS, then the new one
    for new_exists in [false, true] {
        if new_exists {
            fs::create_dir_all(&new).unwrap();
        }
        for dir in &dirs {
            // a directory that does not exist cannot be the one of a run: its parent holds it
            let dir = if dir.exists() {
                dir.as_path()
            } else {
                dir.parent().unwrap()
            };
            fs::create_dir_all(dir).unwrap();
            let args = ["--dir", dir.to_str().unwrap()];
            let (code, record, stderr) = s.triggered(&script, &args, &env);
            assert_eq!((code, &record["status"]), (6, &json!("refused")), "{dir:?}");
            assert!(stderr.contains("user configuration"), "{dir:?}: {stderr}");
            assert!(!s.started(), "the harness started");
        }
    }
}

#[test]
fn a_decision_or_a_denied_call_ends_the_run_as_error_without_the_output() {
    let s = Setup::new();
    let script = s.script(FRONT);
    for (stdout, reason, text) in [
        (
            r#"{"is_error":false,"result":"a\nNEEDS-DECISION: which?","permission_denials":[]}"#,
            "error: needs-decision",
            "a\nNEEDS-DECISION: which?",
        ),
        (
            r#"{"is_error":false,"result":"a","permission_denials":[{"tool_name":"Write","tool_input":{}}]}"#,
            "error: denied tool: Write",
            "a",
        ),
        (
            r#"{"is_error":true,"result":"a","permission_denials":[]}"#,
            "error: the harness reports an error",
            "a",
        ),
        // nothing tells whether a call was denied
        ("a", "error: the harness gave no result to check", "a"),
    ] {
        let (code, record, stderr) = s.triggered(&script, &[], &[("FAKE_STDOUT", stdout)]);
        assert_eq!((code, &record["status"]), (4, &json!("error")), "{record}");
        assert!(stderr.contains(reason), "{stderr}");
        assert_eq!(record["text"], text);
        assert!(!s.path("work/out.md").exists(), "{stdout}");
    }
    // the exit code of a harness that failed stays, and so does a denied call
    let denied = r#"{"is_error":true,"permission_denials":[{"tool_name":"Read"}]}"#;
    let env = [("FAKE_STDOUT", denied), ("FAKE_EXIT", "1")];
    let (code, record, stderr) = s.triggered(&script, &[], &env);
    assert_eq!((code, &record["exitCode"]), (4, &json!(1)), "{record}");
    assert!(stderr.contains("denied tool: Read"), "{stderr}");
}

#[test]
fn an_output_path_that_is_never_written_is_refused() {
    let s = Setup::new();
    for (target, path) in [
        ("file", ".git/hooks/pre-commit"),
        ("file", "a/.GIT/x"),
        ("append", "sub/.claude/settings.json"),
        ("append", "CLAUDE.md"),
        ("file", "{dir}/.github/workflows/x.yml"),
    ] {
        let front = format!("output: {{ target: {target}, path: \"{path}\" }}");
        let stderr = s.refused(&s.script(&front), &[]);
        assert!(stderr.contains("writes nothing below"), "{path}: {stderr}");
    }
}

#[cfg(unix)]
#[test]
fn an_output_does_not_follow_a_symlink_into_a_protected_path() {
    let s = Setup::new();
    fs::create_dir(s.path("work/.husky")).unwrap();
    std::os::unix::fs::symlink(".husky", s.path("work/docs")).unwrap();
    let script = s.script("output: { target: file, path: docs/pre-commit }");
    let stderr = s.refused(&script, &[]);
    assert!(stderr.contains("writes nothing below"), "{stderr}");
}

#[test]
fn a_directory_below_a_protected_name_gets_no_writing_tool() {
    let s = Setup::new();
    fs::create_dir_all(s.path("work/.claude/w")).unwrap();
    let script = s.script("tools: [Read, Edit, Write]");
    let dir = s.path("work/.claude/w");
    let (code, record, stderr) = s.triggered(&script, &["--dir", dir.to_str().unwrap()], &[]);
    assert_eq!(code, 0, "{record} {stderr}");
    assert_eq!(record["droppedTools"], json!(["Edit", "Write"]));
    limited(&s.argv(), "Read");
}

fn git(dir: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    let status = isolate(&mut command, &no_home())
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", dir.join("no-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .status()
        .expect("git starts");
    assert!(status.success(), "git {args:?}");
}

/// A repository whose own configuration names a filter and a file system monitor.
#[cfg(unix)]
#[test]
fn git_starts_nothing_the_repository_configures() {
    let s = Setup::new();
    let work = s.path("work");
    s.write("work/a", "committed");
    git(&work, &["init", "--quiet"]);
    git(&work, &["add", "."]);
    git(&work, &["commit", "--quiet", "-m", "start"]);
    let marker = s.path("ran");
    let touch = format!("touch '{}'; cat", marker.display());
    git(&work, &["config", "filter.x.clean", &touch]);
    git(&work, &["config", "filter.x.required", "true"]);
    git(&work, &["config", "core.fsmonitor", &touch]);
    s.write("work/.gitattributes", "a filter=x\n");
    s.write("work/a", "differs!!");
    let script = s.script("tools: []");
    let env = [("FAKE_WRITE", "b=new")];
    let (code, record, stderr) = s.triggered(&script, &[], &env);
    assert_eq!(code, 0, "{record} {stderr}");
    assert!(!marker.exists(), "a program of the repository ran");
    assert_eq!(record["changedFiles"], json!(["b"]));
    // the same repository starts the filter in a manual run: the check above can fail
    assert_eq!(s.run(&script, &[], &[]).status.code(), Some(0));
    assert!(marker.exists());
}

#[test]
fn the_events_name_the_dropped_tools_and_why_the_run_is_an_error() {
    let s = Setup::new();
    git(&s.path("work"), &["init", "--quiet"]);
    let script = s.script("tools: [Read, Bash]");
    let asks = r#"{"is_error":false,"result":"NEEDS-DECISION: x","permission_denials":[]}"#;
    let denied = r#"{"is_error":false,"result":"a","permission_denials":[{"tool_name":"Edit"}]}"#;
    for (id, stdout, reason) in [
        ("asks", asks, "needs-decision"),
        ("denied", denied, "tool-denied"),
        ("done", DONE, "done"),
    ] {
        let env = [("FAKE_STDOUT", stdout), ("AGENT_EVENTS_RUN", id)];
        s.triggered(&script, &[], &env);
        let state = if cfg!(windows) {
            "home"
        } else {
            "home/.local/state"
        };
        let file = s.path(&format!("{state}/agent-events/{id}.jsonl"));
        let events: Vec<Value> = fs::read_to_string(file)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        for end in &events[2..] {
            assert_eq!(end["reason"], reason, "{end}");
            assert_eq!(end["agent-scripts.droppedTools"], json!(["Bash"]), "{end}");
        }
        assert_eq!(
            events[3].get("text").cloned(),
            (id == "denied").then(|| json!("denied tool: Edit"))
        );
    }
}

#[test]
fn a_host_marks_a_run_as_triggered() {
    let s = Setup::new();
    let record = s.path("record");
    let run = |stdout: &str| {
        let mut claude = harness::builtins().remove(0);
        claude.command = vec![
            FAKE.into(),
            format!("FAKE_RECORD={}", record.display()),
            format!("FAKE_STDOUT={stdout}"),
        ];
        let host = Host {
            harnesses: vec![claude],
            state_dir: Some(s.path("state")),
            ..Host::default()
        };
        let request = Request {
            script: s
                .script("tools: [Grep, Write, Bash, mcp__poimen__start_agent]")
                .display()
                .to_string(),
            dir: s.path("work"),
            triggered: true,
            ..Request::default()
        };
        agent_scripts::run::run(&request, &host, &Default::default())
    };
    let outcome = run(DONE);
    assert_eq!(outcome.record.status, Status::Ok, "{:?}", outcome.reason);
    assert_eq!(outcome.blocked, None);
    assert_eq!(
        outcome.record.dropped_tools,
        ["Bash", "mcp__poimen__start_agent"]
    );
    // the fake harness records what follows its program
    limited(&argv(&record), "Grep,Write");

    let outcome = run(r#"{"is_error":false,"result":"NEEDS-DECISION: x","permission_denials":[]}"#);
    assert_eq!(outcome.record.status, Status::Error);
    assert_eq!(outcome.blocked, Some(Blocked::NeedsDecision));
    assert_eq!(outcome.reason.as_deref(), Some("needs-decision"));
}
