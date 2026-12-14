//! GitHub Agentic Workflow files (`fixtures/gh-aw/`) read as scripts, as poimen ADR 0038 maps them:
//! the mapping per engine, the refusals, the notices, the expansion with an event, and the listing
//! of `.github/workflows`. The tests only read the repository and write in temporary directories.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_scripts::dir::{self, Source};
use agent_scripts::expand::{self, Event, EventKind, ExpandError, Values};
use agent_scripts::format::{Invalid, Kind, Script};
use agent_scripts::gh_aw;
use agent_scripts::harness::Harness;
use agent_scripts::run::{Host, Request, Status};
use serde_yaml_ng::Value;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-harness");

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/gh-aw")
        .join(name)
}

fn parse(name: &str) -> Result<Script, Box<Invalid>> {
    let file = fixture(name);
    gh_aw::parse(&file, &fs::read_to_string(&file).unwrap())
}

fn valid(name: &str) -> Script {
    parse(name).unwrap_or_else(|i| panic!("{name}: {:?}", i.errors))
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn issue(number: u64) -> Event {
    Event {
        kind: EventKind::Issue,
        number,
        title: "Crash on start".into(),
        body: "It crashes.".into(),
        url: format!("https://github.com/o/r/issues/{number}"),
        repository: "o/r".into(),
        actor: "someone".into(),
    }
}

#[test]
fn a_claude_workflow_maps_to_a_script() {
    let s = valid("claude.md");
    assert_eq!(s.kind, Kind::GhAw);
    assert_eq!(s.name, "claude");
    assert_eq!(
        s.description.as_deref(),
        Some("Triage an issue and suggest labels.")
    );
    assert_eq!(s.harness, "claude");
    assert_eq!(s.model.as_deref(), Some("claude-sonnet-4-5"));
    assert_eq!(s.max_turns, Some(12));
    assert_eq!(s.timeout, Duration::from_secs(15 * 60));
    assert_eq!(
        s.tools,
        strings(&[
            "Read",
            "Glob",
            "Grep",
            "Bash(git status)",
            "Bash(make:*)",
            "Edit",
            "Write",
            "WebFetch",
            "Bash(gh issue view:*)",
            "Bash(gh issue list:*)",
        ])
    );
    let inputs: Vec<(&str, bool, Option<&str>)> = s
        .inputs
        .iter()
        .map(|(n, i)| (n.as_str(), i.required, i.default.as_deref()))
        .collect();
    assert_eq!(
        inputs,
        [("depth", false, Some("quick")), ("focus", true, None)]
    );
    assert_eq!(
        s.inputs["focus"].description.as_deref(),
        Some("What to look at first")
    );
    assert_eq!(
        s.prompt,
        "# Triage\n\n\
         Triage issue #{github.event.issue.number} of {github.repository}: \"{github.event.issue.title}\".\n\
         Look at {inputs.focus} first, {inputs.depth} depth.\n\
         Answer as JSON: {{\"labels\": []}}."
    );
}

#[test]
fn a_copilot_workflow_maps_to_a_script() {
    let s = valid("copilot.md");
    assert_eq!(s.kind, Kind::GhAw);
    assert_eq!(s.harness, "copilot");
    assert_eq!(s.model.as_deref(), Some("gpt-5"));
    assert_eq!(s.max_turns, None);
    assert_eq!(s.timeout, Duration::from_secs(30 * 60));
    assert_eq!(s.tools, strings(&["shell", "write"]));
    assert!(s.inputs["path"].required);
    assert_eq!(s.prompt, "Review {inputs.path}.");
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
}

#[test]
fn a_codex_workflow_maps_to_a_script() {
    let s = valid("codex.md");
    assert_eq!(s.harness, "codex");
    assert_eq!(s.model, None);
    assert_eq!(s.timeout, Duration::from_secs(5 * 60));
    assert!(s.tools.is_empty());
    assert!(s.inputs.is_empty());
    assert_eq!(s.prompt, "Summarize the README.");
}

#[test]
fn without_an_engine_copilot_runs_with_the_default_commands() {
    let s = valid("default-engine.md");
    assert_eq!(s.harness, "copilot");
    let commands: Vec<String> = gh_aw::DEFAULT_BASH
        .iter()
        .map(|c| format!("shell({c})"))
        .collect();
    assert_eq!(s.tools, commands);
}

#[test]
fn each_refused_key_fails_the_file_and_is_named() {
    let cases = [
        ("steps", "steps"),
        ("post-steps", "post-steps"),
        ("jobs", "jobs"),
        ("container", "container"),
        ("services", "services"),
        ("mcp-servers", "mcp-servers"),
        ("imports-unpinned", "imports[0]"),
        ("imports-local", "imports[0]"),
        ("skills-unpinned", "skills[0]"),
        ("tool-playwright", "tools.playwright"),
        ("toolset-discussions", "tools.github.toolsets[0]"),
        ("github-allowed", "tools.github.allowed"),
        ("engine-command", "engine.command"),
        ("custom-engine", "engine"),
        ("codex-edit", "tools.edit"),
        ("copilot-web-search", "tools.web-search"),
        ("secrets-expression", "body"),
        ("env-expression", "body"),
        ("steps-expression", "body"),
        ("other-expression", "body"),
        ("undeclared-input", "body"),
    ];
    let files: Vec<String> = fs::read_dir(fixture("refused"))
        .unwrap()
        .map(|e| {
            e.unwrap()
                .path()
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(files.len(), cases.len(), "a refused fixture without a case");
    for (name, key) in cases {
        let invalid = parse(&format!("refused/{name}.md")).expect_err(name);
        let keys: Vec<&str> = invalid.errors.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, [key], "{name}: {:?}", invalid.errors);
    }
}

#[test]
fn refused_expressions_name_the_expression_and_the_context() {
    let reason = |name: &str| {
        parse(&format!("refused/{name}.md")).unwrap_err().errors[0]
            .reason
            .clone()
    };
    assert_eq!(
        reason("secrets-expression"),
        "${{ secrets.TOKEN }} is refused: a local run has no secrets context"
    );
    assert_eq!(
        reason("env-expression"),
        "${{ env.HOME }} is refused: a local run has no env context"
    );
    assert_eq!(
        reason("steps-expression"),
        "${{ steps.x.outputs.y }} is refused: a local run has no steps context"
    );
    assert_eq!(
        reason("other-expression"),
        "${{ github.sha }} has no value in a local run"
    );
}

#[test]
fn a_pinned_import_is_kept_with_a_warning() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let text = format!(
        "---\non: workflow_dispatch\nengine: claude\nimports: [githubnext/agentics/shared/x.md@{sha}]\n---\nDo it.\n"
    );
    let s = gh_aw::parse(Path::new("w.md"), &text).unwrap();
    assert_eq!(s.warnings.len(), 1);
    assert_eq!(s.warnings[0].key, "imports");
    assert!(s.extra.contains_key("imports"));
}

#[test]
fn network_permissions_and_runs_on_give_a_notice_and_on_and_safe_outputs_are_kept() {
    let s = valid("claude.md");
    let notices: Vec<(&str, &str)> = s
        .warnings
        .iter()
        .map(|w| (w.key.as_str(), w.reason.as_str()))
        .collect();
    assert_eq!(
        notices,
        [
            (
                "permissions",
                "has no effect locally: the run uses your own GitHub login (gh), not a token of the workflow"
            ),
            (
                "network",
                "has no effect locally: a local run has no network firewall"
            ),
            ("runs-on", "has no effect locally: the run is local"),
        ]
    );
    let on = &s.extra["on"];
    assert!(on.get("issues").is_some());
    assert!(on.get("workflow_dispatch").is_some());
    let safe = &s.extra["safe-outputs"];
    assert_eq!(
        safe.get("add-labels").and_then(|a| a.get("max")),
        Some(&Value::from(3))
    );
}

#[test]
fn an_other_key_gives_a_warning_naming_it() {
    let s = gh_aw::parse(
        Path::new("w.md"),
        "---\non: workflow_dispatch\nconcurrency: x\n---\nDo it.\n",
    )
    .unwrap();
    assert_eq!(s.warnings.len(), 1);
    assert_eq!(s.warnings[0].key, "concurrency");
}

fn expanded(s: &Script, event: Option<Event>) -> Result<String, ExpandError> {
    let values = Values {
        inputs: BTreeMap::from([("focus".to_owned(), "the logs".to_owned())]),
        event,
        ..Values::default()
    };
    expand::expand(&s.prompt, &s.inputs, &values)
}

#[test]
fn an_issue_context_fills_the_github_values() {
    let s = valid("claude.md");
    assert_eq!(
        expanded(&s, Some(issue(48))).unwrap(),
        "# Triage\n\n\
         Triage issue #48 of o/r: \"Crash on start\".\n\
         Look at the logs first, quick depth.\n\
         Answer as JSON: {\"labels\": []}."
    );
}

#[test]
fn every_github_value_has_its_source() {
    let template = expand::EVENT_EXPRESSIONS
        .iter()
        .map(|e| format!("{e}=[{{{e}}}]"))
        .collect::<Vec<_>>()
        .join("\n");
    let none = BTreeMap::new();
    let pr = Event {
        kind: EventKind::PullRequest,
        number: 7,
        title: "Fix".into(),
        body: "Fixes it.".into(),
        url: "https://github.com/o/r/pull/7".into(),
        repository: "o/r".into(),
        actor: "me".into(),
    };
    let only = |kind: &str| {
        template
            .lines()
            .filter(|l| !l.starts_with(&format!("github.event.{kind}.")))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let values = |event: Event| Values {
        event: Some(event),
        ..Values::default()
    };
    assert_eq!(
        expand::expand(&only("pull_request"), &none, &values(issue(3))).unwrap(),
        "github.event.issue.number=[3]\n\
         github.event.issue.title=[Crash on start]\n\
         github.event.issue.body=[It crashes.]\n\
         github.event.issue.html_url=[https://github.com/o/r/issues/3]\n\
         github.repository=[o/r]\n\
         github.repository_owner=[o]\n\
         github.actor=[someone]\n\
         github.event_name=[issues]\n\
         needs.activation.outputs.text=[Crash on start\n\nIt crashes.]"
    );
    assert_eq!(
        expand::expand(&only("issue"), &none, &values(pr.clone())).unwrap(),
        "github.event.pull_request.number=[7]\n\
         github.event.pull_request.title=[Fix]\n\
         github.event.pull_request.body=[Fixes it.]\n\
         github.event.pull_request.html_url=[https://github.com/o/r/pull/7]\n\
         github.repository=[o/r]\n\
         github.repository_owner=[o]\n\
         github.actor=[me]\n\
         github.event_name=[pull_request]\n\
         needs.activation.outputs.text=[Fix\n\nFixes it.]"
    );
    // an issue value of a pull request
    let err = expand::expand("{github.event.issue.number}", &none, &values(pr)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "${{ github.event.issue.number }} has no value: the run is for a pull request"
    );
}

#[test]
fn without_a_context_a_github_value_fails_with_a_reason() {
    let s = valid("claude.md");
    let err = expanded(&s, None).unwrap_err();
    assert_eq!(
        err,
        ExpandError::NoEvent("github.event.issue.number".into())
    );
    assert_eq!(
        err.to_string(),
        "${{ github.event.issue.number }} needs the issue or pull request of the run, and none was given"
    );
    // a file without such an expression needs no context
    assert_eq!(
        expand::expand(
            &valid("codex.md").prompt,
            &BTreeMap::new(),
            &Values::default()
        )
        .unwrap(),
        "Summarize the README."
    );
}

#[test]
fn secrets_env_and_steps_fail_at_expansion() {
    let values = Values {
        event: Some(issue(1)),
        ..Values::default()
    };
    for (name, context) in [
        ("secrets.TOKEN", "secrets"),
        ("env.HOME", "env"),
        ("steps.x.outputs.y", "steps"),
    ] {
        let err = expand::expand(&format!("{{{name}}}"), &BTreeMap::new(), &values).unwrap_err();
        assert_eq!(err, ExpandError::Refused(name.into()));
        assert!(err.to_string().ends_with(&format!("no {context} context")));
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn the_list_of_a_root_has_the_workflows_marked_and_skips_plain_markdown() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let workflows = root.join(".github/workflows");
    fs::create_dir_all(&workflows).unwrap();
    for name in ["claude.md", "codex.md"] {
        fs::copy(fixture(name), workflows.join(name)).unwrap();
    }
    fs::copy(fixture("refused/steps.md"), workflows.join("steps.md")).unwrap();
    write(&workflows.join("README.md"), "# Workflows\n");
    write(
        &workflows.join("notes.md"),
        "---\ntitle: notes\n---\nText.\n",
    );
    write(&workflows.join("ci.yml"), "on: push\n");
    write(
        &workflows.join("shared/common.md"),
        "---\non: push\n---\nx\n",
    );
    write(
        &root.join(".agents/scripts/hello.md"),
        "---\n{}\n---\nHello.\n",
    );

    let list = dir::list_root(Some(root), None).unwrap();
    let rows: Vec<(&str, Source, Kind, bool)> = list
        .iter()
        .map(|e| (e.name(), e.source, e.kind, e.script.is_ok()))
        .collect();
    assert_eq!(
        rows,
        [
            ("claude", Source::Project, Kind::GhAw, true),
            ("codex", Source::Project, Kind::GhAw, true),
            ("hello", Source::Project, Kind::AgentScript, true),
            ("steps", Source::Project, Kind::GhAw, false),
        ]
    );
    // the old list of one directory is unchanged
    let scripts = dir::list(Some(&root.join(dir::PROJECT_SCRIPTS)), None).unwrap();
    assert_eq!(scripts.len(), 1);
}

#[test]
fn a_script_and_a_workflow_of_one_name_are_both_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        &root.join(".github/workflows/same.md"),
        "---\non: workflow_dispatch\n---\nA workflow.\n",
    );
    write(
        &root.join(".agents/scripts/same.md"),
        "---\n{}\n---\nA script.\n",
    );
    let list = dir::list_root(Some(root), None).unwrap();
    assert_eq!(list.len(), 2);
    for entry in &list {
        let invalid = entry.script.as_ref().unwrap_err();
        assert_eq!(invalid.errors[0].key, "name");
    }
}

#[test]
fn a_workflow_runs_with_its_event_and_its_turn_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    fs::create_dir_all(root.join(".git")).unwrap();
    let record = tmp.path().join("record");
    write(
        &root.join(".github/workflows/triage.md"),
        "---\non: issues\nengine:\n  id: fake\n  max-turns: 3\n---\nTriage #${{ github.event.issue.number }}.\n",
    );
    let fake = |max_turns_args: &[&str]| Harness {
        id: "fake".into(),
        command: vec![FAKE.into(), format!("FAKE_RECORD={}", record.display())],
        print_args: strings(&["-p", "{prompt}"]),
        tools_args: strings(&["--tools", "{tools}"]),
        isolate_args: strings(&["--isolate"]),
        max_turns_args: strings(max_turns_args),
        ..Harness::default()
    };
    let host = |harness: Harness| Host {
        harnesses: vec![harness],
        state_dir: Some(tmp.path().join("state")),
        ..Host::default()
    };
    let request = Request {
        script: "triage".into(),
        dir: root.clone(),
        event: Some(issue(48)),
        ..Request::default()
    };

    let outcome = agent_scripts::run::run(
        &request,
        &host(fake(&["--turns", "{turns}"])),
        &Default::default(),
    );
    assert_eq!(outcome.record.status, Status::Ok, "{:?}", outcome.reason);
    let args = fs::read_to_string(&record).unwrap();
    let args: Vec<&str> = args.split('\0').collect();
    let at = args
        .iter()
        .position(|a| *a == "--turns")
        .expect("the turn limit");
    assert_eq!(args[at + 1], "3");
    assert!(args.contains(&"Triage #48."), "{args:?}");

    // a harness without a turn limit refuses the run
    let outcome = agent_scripts::run::run(&request, &host(fake(&[])), &Default::default());
    assert_eq!(outcome.record.status, Status::Refused);
    assert!(outcome.reason.unwrap().contains("no turn limit"));

    // without an event the run is refused, as a usage error
    let request = Request {
        event: None,
        ..request
    };
    let outcome = agent_scripts::run::run(
        &request,
        &host(fake(&["--turns", "{turns}"])),
        &Default::default(),
    );
    assert_eq!(outcome.record.status, Status::Refused);
    assert!(outcome.usage);
    assert!(outcome.reason.unwrap().contains("none was given"));
}
