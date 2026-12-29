//! The agent-events run of `agent-scripts run`, with the fake harness of
//! `tests/helpers/fake_harness.rs`. Every repository and directory is inside a temporary directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use agent_scripts::run::{Host, Request, Status};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::isolate;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-harness");
/// The directory of the user in the home of the test.
const EVENTS: &str = if cfg!(windows) {
    "home/agent-events"
} else {
    "home/.local/state/agent-events"
};
/// The legacy directory, which nothing is written to.
const LEGACY: &str = "work/.git/.agents";

struct Setup {
    root: TempDir,
}

impl Setup {
    /// A work directory without a repository, and a user config with the harness `fake`.
    fn new() -> Setup {
        let setup = Setup {
            root: tempfile::tempdir().expect("temp dir"),
        };
        for dir in ["work", "config", "state"] {
            fs::create_dir(setup.path(dir)).unwrap();
        }
        let fake = json!({
            "command": [FAKE],
            "modelArgs": ["--model", "{model}"],
            "printArgs": ["-p", "{prompt}"],
            "toolsArgs": ["--tools", "{tools}"],
            "allowToolArgs": ["--allow", "{tool}"],
            "isolateArgs": ["--isolate"],
        });
        let mut missing = fake.clone();
        missing["command"] = json!(["no-such-program-agent-scripts"]);
        let config = json!({"harnesses": {"fake": fake, "missing": missing}});
        setup.write("config/config.json", &config.to_string());
        setup
    }

    /// The same with a repository in the work directory.
    fn repository() -> Setup {
        let setup = Setup::new();
        setup.git(&["init", "--quiet"]);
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

    /// The `origin` of the only run file, and the file is removed for the next run.
    fn take_origin(&self) -> Value {
        let origin = self.events()[0]["origin"].clone();
        fs::remove_file(&self.files(EVENTS)[0]).unwrap();
        origin
    }

    fn git(&self, args: &[&str]) {
        let mut command = Command::new("git");
        let status = isolate(&mut command, &self.path("home"))
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(self.path("work"))
            .env("GIT_CONFIG_GLOBAL", self.path("no-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(Stdio::null())
            .status()
            .expect("git starts");
        assert!(status.success(), "git {args:?}");
    }

    fn script(&self, front: &str) -> PathBuf {
        let harness = if front.contains("harness:") {
            ""
        } else {
            "harness: fake\n"
        };
        self.write(
            "scripts/hello.md",
            &format!("---\n{harness}{front}\n---\nthe secret prompt\n"),
        )
    }

    fn run(&self, script: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-scripts"));
        isolate(&mut command, &self.path("home"))
            .arg("run")
            .arg(script)
            .args(args)
            .current_dir(self.path("work"))
            .env("AGENT_SCRIPTS_CONFIG_DIR", self.path("config"))
            .env("AGENT_SCRIPTS_STATE_DIR", self.path("state"))
            // the temporary directory is no repository, wherever it lies
            .env("GIT_CEILING_DIRECTORIES", self.root.path())
            .envs(env.iter().copied())
            .output()
            .expect("the agent-scripts binary starts")
    }

    /// The run files below `dir`.
    fn files(&self, dir: &str) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(self.path(dir)) else {
            return Vec::new();
        };
        entries.map(|e| e.unwrap().path()).collect()
    }

    /// The events of the only run file, checked against the schema and the rules across lines.
    fn events(&self) -> Vec<Value> {
        let files = self.files(EVENTS);
        assert_eq!(files.len(), 1, "{files:?}");
        checked(&files[0])
    }
}

fn schema() -> jsonschema::Validator {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/agent-events/core.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .expect("the schema is a JSON schema")
}

fn checked(file: &Path) -> Vec<Value> {
    let schema = schema();
    let text = fs::read_to_string(file).unwrap();
    assert!(text.ends_with('\n'), "{text:?}");
    let events: Vec<Value> = text
        .lines()
        .map(|line| {
            assert!(line.len() <= 16384);
            let event: Value = serde_json::from_str(line).expect("a line is JSON");
            let errors: Vec<String> = schema.iter_errors(&event).map(|e| e.to_string()).collect();
            assert!(errors.is_empty(), "{line}: {errors:?}");
            event
        })
        .collect();
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event["seq"], json!(index + 1), "{text}");
        assert_eq!(
            event["run"].as_str(),
            file.file_stem().unwrap().to_str(),
            "{text}"
        );
    }
    events
}

fn types(events: &[Value]) -> Vec<&str> {
    events.iter().map(|e| e["type"].as_str().unwrap()).collect()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Asserts that both ends of `events` have `outcome`, `reason` and `tone`.
fn ended(events: &[Value], outcome: &str, reason: &str, tone: &str) {
    assert_eq!(
        types(events),
        [
            "run.started",
            "task.started",
            "task.finished",
            "run.finished"
        ]
    );
    for end in &events[2..] {
        assert_eq!(
            (&end["outcome"], &end["reason"], &end["tone"]),
            (&json!(outcome), &json!(reason), &json!(tone)),
            "{end}"
        );
    }
}

#[test]
fn a_run_in_a_repository_writes_one_run() {
    let s = Setup::repository();
    let script = s.script("model: m1");
    let out = s.run(&script, &[], &[("FAKE_STDOUT", "the secret answer")]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    let events = s.events();
    ended(&events, "succeeded", "done", "success");
    let subject = json!({"kind": "agent-scripts.script", "id": "hello", "title": "hello"});
    assert_eq!(events[0]["subject"], subject);
    assert_eq!(events[0]["profiles"], json!([]));
    assert_eq!(
        events[0]["agent"],
        json!({"harness": "fake", "model": "m1"})
    );
    let pid = events[0]["host"]["jsonl-file.pid"].as_str().unwrap();
    assert!(pid.parse::<u32>().is_ok(), "{pid}");
    assert_eq!(events[1]["subject"], subject);
    assert_eq!(events[1]["task"], events[2]["task"]);
    let text = fs::read_to_string(&s.files(EVENTS)[0]).unwrap();
    assert!(!text.contains("secret"), "{text}");
    assert!(!s.path(LEGACY).exists());

    // a second run has a file of its own and leaves the first as it is
    let first = s.files(EVENTS)[0].clone();
    assert_eq!(s.run(&script, &[], &[]).status.code(), Some(0));
    assert_eq!(s.files(EVENTS).len(), 2);
    assert_eq!(fs::read_to_string(first).unwrap(), text);
}

#[test]
fn a_long_run_has_progress_until_its_end() {
    let s = Setup::repository();
    let env = [
        ("AGENT_SCRIPTS_PROGRESS_MS", "200"),
        ("FAKE_SLEEP_MS", "2000"),
    ];
    let out = s.run(&s.script(""), &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    // every line is checked against the schema
    let events = s.events();
    let types = types(&events);
    let (start, rest) = types.split_at(2);
    let (progress, end) = rest.split_at(rest.len() - 2);
    assert_eq!(start, ["run.started", "task.started"]);
    assert_eq!(end, ["task.finished", "run.finished"]);
    assert!(progress.len() >= 2, "{types:?}");
    assert!(progress.iter().all(|t| *t == "progress"), "{types:?}");
    for event in &events[2..events.len() - 2] {
        assert_eq!(
            (&event["task"], &event["done"], &event["total"]),
            (&events[1]["task"], &json!(0), &json!(1)),
            "{event}"
        );
    }
}

#[test]
fn the_end_has_the_status_of_the_run() {
    for (front, env, code, outcome, reason) in [
        ("", ("FAKE_EXIT", "1"), 4, "failed", "error"),
        (
            "harness: missing",
            ("FAKE_EXIT", "0"),
            3,
            "failed",
            "failed",
        ),
        (
            "timeout: 1s",
            ("FAKE_SLEEP_MS", "30000"),
            5,
            "failed",
            "timeout",
        ),
        (
            "output: { target: replace }",
            ("FAKE_EXIT", "0"),
            6,
            "failed",
            "refused",
        ),
    ] {
        let s = Setup::repository();
        let out = s.run(&s.script(front), &[], &[env]);
        assert_eq!(out.status.code(), Some(code), "{}", stderr(&out));
        ended(&s.events(), outcome, reason, "danger");
    }
}

#[test]
fn a_cancelled_run_of_a_host() {
    let s = Setup::repository();
    let host = Host {
        config_file: Some(s.path("config/config.json")),
        state_dir: Some(s.path("state")),
        events: true,
        events_dir: Some(s.path(EVENTS)),
        events_run: Some("host.run_1".into()),
        ..Host::default()
    };
    let request = Request {
        script: s.script("").to_str().unwrap().into(),
        dir: s.path("work"),
        ..Request::default()
    };
    let outcome = agent_scripts::run::run(&request, &host, &AtomicBool::new(true));
    assert_eq!(outcome.record.status, Status::Cancelled);
    assert_eq!(outcome.events_warning, None);
    let events = s.events();
    assert_eq!(events[0]["run"], "host.run_1");
    ended(&events, "cancelled", "cancelled", "warning");
}

#[test]
fn the_run_id_of_the_environment() {
    let s = Setup::repository();
    let script = s.script("");
    let env = [("AGENT_EVENTS_RUN", "my-run.1")];
    assert_eq!(s.run(&script, &[], &env).status.code(), Some(0));
    assert_eq!(s.events()[0]["run"], "my-run.1");
    let file = s.path(EVENTS).join("my-run.1.jsonl");
    let first = fs::read_to_string(&file).unwrap();

    // the file is another run's: a run starts only once
    let out = s.run(&script, &[], &env);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        stderr(&out).contains("warning: no events"),
        "{}",
        stderr(&out)
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), first);

    // an id that would leave the directory
    let out = s.run(&script, &[], &[("AGENT_EVENTS_RUN", "../out")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stderr(&out).contains("not a run id"), "{}", stderr(&out));
    assert_eq!(s.files(EVENTS).len(), 1);
    assert!(!s.path(EVENTS).with_file_name("out.jsonl").exists());

    // an empty one is not set
    assert_eq!(
        s.run(&script, &[], &[("AGENT_EVENTS_RUN", "")])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(s.files(EVENTS).len(), 2);
}

#[test]
fn the_directory_of_the_environment() {
    let s = Setup::repository();
    let script = s.script("");
    let dir = s.path("elsewhere");
    let env = [("AGENT_EVENTS_DIR", dir.to_str().unwrap())];
    let out = s.run(&script, &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let files = s.files("elsewhere");
    assert_eq!(files.len(), 1, "{files:?}");
    ended(&checked(&files[0]), "succeeded", "done", "success");
    assert!(!s.path(EVENTS).exists());

    // a relative one would lie in the repository
    let out = s.run(&script, &[], &[("AGENT_EVENTS_DIR", "relative")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        stderr(&out).contains("not an absolute path"),
        "{}",
        stderr(&out)
    );
    assert!(!s.path("work/relative").exists());
    assert!(!s.path(EVENTS).exists());

    // an empty one is not set
    assert_eq!(
        s.run(&script, &[], &[("AGENT_EVENTS_DIR", "")])
            .status
            .code(),
        Some(0)
    );
    ended(&s.events(), "succeeded", "done", "success");
}

#[cfg(unix)]
#[test]
fn without_a_state_home_the_run_is_below_the_home() {
    let s = Setup::new();
    let script = s.script("");
    for value in ["", "relative"] {
        let out = s.run(&script, &[], &[("XDG_STATE_HOME", value)]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
        assert_eq!(stderr(&out), "");
        s.take_origin();
    }
    assert!(!s.path("work/relative").exists());
}

/// The path as git writes it, resolved as git resolves it.
fn absolute(s: &Setup, path: &str) -> String {
    let path = s.path(path).canonicalize().unwrap();
    let path = path.to_str().unwrap();
    path.strip_prefix(r"\\?\")
        .unwrap_or(path)
        .replace('\\', "/")
}

#[test]
fn the_origin_of_a_repository_and_its_linked_worktree() {
    let s = Setup::repository();
    s.git(&["symbolic-ref", "HEAD", "refs/heads/topic/one"]);
    s.git(&["commit", "--quiet", "--allow-empty", "-m", "start"]);
    let script = s.script("");
    let run = |dir: &str| {
        let dir = s.path(dir);
        let out = s.run(&script, &["--dir", dir.to_str().unwrap()], &[]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
        assert_eq!(stderr(&out), "");
        s.take_origin()
    };

    // without a remote the repository is its directory
    let origin = run("work");
    let host = origin["host"].as_str().expect("a host name").to_owned();
    assert!(!host.is_empty());
    assert_eq!(
        origin,
        json!({
            "repo": absolute(&s, "work"),
            "branch": "topic/one",
            "worktree": absolute(&s, "work"),
            "host": host,
        })
    );

    s.git(&["worktree", "add", "--quiet", "--detach", "../linked"]);
    fs::create_dir(s.path("linked/sub")).unwrap();
    assert_eq!(
        run("linked/sub"),
        json!({
            "repo": absolute(&s, "work"),
            "worktree": absolute(&s, "linked"),
            "host": host,
        })
    );

    let url = "https://someone:the-token@example.invalid/o/r.git";
    s.git(&["remote", "add", "origin", url]);
    let out = s.run(&script, &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = fs::read_to_string(&s.files(EVENTS)[0]).unwrap();
    assert!(
        !text.contains("someone") && !text.contains("the-token"),
        "{text}"
    );
    assert_eq!(s.take_origin()["repo"], "o/r");
    assert_eq!(run("linked")["repo"], "o/r");
    assert!(!s.path(LEGACY).exists());
}

#[test]
fn a_run_outside_a_working_tree_names_the_host_only() {
    let outside = Setup::new();
    let repository = Setup::repository();
    for (s, dir) in [(&outside, "work"), (&repository, "work/.git")] {
        let dir = s.path(dir);
        let out = s.run(
            &s.script(""),
            &["--dir", dir.to_str().unwrap()],
            &[("AGENT_EVENTS_RUN", "r")],
        );
        assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
        assert_eq!(stderr(&out), "");
        let origin = s.take_origin();
        let keys: Vec<&String> = origin.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["host"]);
    }
    assert_eq!(fs::read_dir(outside.path("work")).unwrap().count(), 0);
    assert!(!repository.path(LEGACY).exists());
}

#[test]
fn the_legacy_directory_is_left_as_it_is() {
    let s = Setup::repository();
    let old = s.write("work/.git/.agents/events/old.jsonl", "old\n");
    let env = [("AGENT_EVENTS_RUN", "old")];
    let out = s.run(&s.script(""), &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    assert_eq!(fs::read_to_string(old).unwrap(), "old\n");
    assert_eq!(s.files("work/.git/.agents/events").len(), 1);
    assert_eq!(s.events()[0]["run"], "old");
}

#[test]
fn nothing_is_written_with_no_events() {
    let s = Setup::repository();
    let out = s.run(&s.script(""), &["--no-events"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(!s.path(EVENTS).exists());
    assert!(!s.path(LEGACY).exists());
}

#[test]
fn a_failed_write_is_a_warning_and_the_run_goes_on() {
    let s = Setup::repository();
    // a file where the directory belongs
    s.write(EVENTS, "");
    let out = s.run(&s.script(""), &[], &[("FAKE_STDOUT", "answer")]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(out.stdout, b"answer");
    assert!(
        stderr(&out).starts_with("warning: no events"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn the_schema_check_rejects_a_wrong_line() {
    let good = json!({
        "v": 1, "seq": 1, "ts": "2026-11-26T00:00:00.000Z", "run": "r",
        "type": "run.finished", "tone": "success", "outcome": "succeeded",
    });
    let schema = schema();
    assert!(schema.is_valid(&good));
    for (key, value) in [("ts", "yesterday"), ("outcome", "done"), ("run", "a/b")] {
        let mut bad = good.clone();
        bad[key] = json!(value);
        assert!(!schema.is_valid(&bad), "{key}");
    }
}

#[test]
fn without_git_the_run_is_written_and_warns() {
    let s = Setup::repository();
    fs::create_dir(s.path("empty")).unwrap();
    let host = Host {
        config_file: Some(s.path("config/config.json")),
        state_dir: Some(s.path("state")),
        events: true,
        events_dir: Some(s.path(EVENTS)),
        ..Host::default()
    };
    let request = Request {
        script: s.script("").to_str().unwrap().into(),
        dir: s.path("work"),
        path: Some(s.path("empty").into()),
        ..Request::default()
    };
    let outcome = agent_scripts::run::run(&request, &host, &AtomicBool::new(true));
    assert_eq!(outcome.record.status, Status::Cancelled);
    let warning = outcome.events_warning.expect("a warning");
    assert!(warning.contains("git was not found"), "{warning}");
    let events = s.events();
    let origin = events[0]["origin"].as_object().unwrap();
    assert_eq!(origin.keys().collect::<Vec<_>>(), ["host"]);
}

/// The lines of a run of `repo` with the run id `id`, finished.
fn finished_run(id: &str, repo: &str) -> String {
    let start = json!({
        "v": 1, "seq": 1, "ts": "2026-11-21T12:00:00.000Z", "run": id, "type": "run.started",
        "tone": "info", "profiles": [], "host": {}, "origin": {"repo": repo, "host": "devbox"},
    });
    let end = json!({
        "v": 1, "seq": 2, "ts": "2026-11-21T12:00:01.000Z", "run": id, "type": "run.finished",
        "tone": "success", "outcome": "succeeded",
    });
    format!("{start}\n{end}\n")
}

/// Sets the modification time of `file` to `age` ago.
fn aged(file: &Path, age: Duration) {
    let file = fs::File::options().write(true).open(file).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

impl Setup {
    /// A repository with the remote `example/a`.
    fn example() -> Setup {
        let setup = Setup::repository();
        setup.git(&[
            "remote",
            "add",
            "origin",
            "https://example.invalid/example/a.git",
        ]);
        setup
    }

    /// A finished run of `repo` in the directory of the user, `age` old.
    fn old_run(&self, id: &str, repo: &str, age: Duration) -> PathBuf {
        let file = self.write(&format!("{EVENTS}/{id}.jsonl"), &finished_run(id, repo));
        aged(&file, age);
        file
    }
}

#[test]
fn a_run_deletes_the_oldest_run_files_of_its_repository() {
    let s = Setup::example();
    let oldest = s.old_run("oldest", "example/a", 3 * DAY);
    s.write(&format!("{EVENTS}/oldest.commands/c.json"), "{}");
    let second = s.old_run("second", "example/a", 2 * DAY);
    for n in 0..99 {
        s.old_run(&format!("r{n}"), "example/a", DAY);
    }
    // older than all of them, and none of them a run file of this repository
    let other = s.old_run("other", "example/b", 4 * DAY);
    let kept = [
        "not a run id.jsonl",
        ".hidden.jsonl",
        "kept.json",
        "kept.jsonl.bak",
    ]
    .map(|name| {
        let file = s.write(&format!("{EVENTS}/{name}"), &finished_run("x", "example/a"));
        aged(&file, 4 * DAY);
        file
    });

    let out = s.run(&s.script(""), &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    // 101 finished runs and this one: the two oldest go, with their commands
    assert!(!oldest.exists());
    assert!(!second.exists());
    assert!(!oldest.with_extension("commands").exists());
    assert!(other.exists());
    for file in &kept {
        assert!(file.exists(), "{}", file.display());
    }
    assert_eq!(s.files(EVENTS).len(), 99 + 1 + 1 + kept.len());
}

#[test]
fn nothing_is_deleted_in_a_legacy_directory() {
    let s = Setup::example();
    let legacy = s.path("work/.git/.agents/events");
    for n in 0..101 {
        let id = format!("r{n}");
        let file = s.write(
            &format!("work/.git/.agents/events/{id}.jsonl"),
            &finished_run(&id, "example/a"),
        );
        aged(&file, DAY);
    }
    let env = [("AGENT_EVENTS_DIR", legacy.to_str().unwrap())];
    let out = s.run(&s.script(""), &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(s.files("work/.git/.agents/events").len(), 102);
}

/// The case `retention-per-repository` of agent-events, among enough younger runs that the limit
/// reaches its old runs.
#[test]
fn only_files_the_case_of_agent_events_allows_are_deleted() {
    let case = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/agent-events/retention-per-repository");
    let expected: Value =
        serde_json::from_str(&fs::read_to_string(case.join("expected.json")).unwrap()).unwrap();
    // the times of the case are all of November and December 2026, at 11:50 or 12:00
    let age = |mtime: &str| {
        let day = |time: &str| {
            let month: u32 = time[5..7].parse().unwrap();
            let day: u32 = time[8..10].parse().unwrap();
            day + if month == 12 { 30 } else { 0 }
        };
        let minutes = |time: &str| {
            let hour: u32 = time[11..13].parse().unwrap();
            hour * 60 + time[14..16].parse::<u32>().unwrap()
        };
        let now = expected["now"].as_str().unwrap();
        let minutes = (day(now) - day(mtime)) * 24 * 60 + minutes(now) - minutes(mtime);
        Duration::from_secs(u64::from(minutes) * 60)
    };
    assert_eq!(expected["writer"]["repo"], "example/a");
    let s = Setup::example();
    let files = expected["files"].as_object().unwrap();
    for (name, file) in files {
        let text = fs::read_to_string(case.join(name)).unwrap();
        let name = name.strip_prefix("shared/").unwrap();
        let copy = s.write(&format!("{EVENTS}/{name}"), &text);
        aged(&copy, age(file["mtime"].as_str().unwrap()));
    }
    // with this run and the three ended ones of the case, two are beyond the limit
    for n in 0..98 {
        s.old_run(&format!("r{n}"), "example/a", DAY);
    }

    let out = s.run(&s.script(""), &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    let deleted: Vec<&String> = files
        .keys()
        .filter(|name| {
            let name = name.strip_prefix("shared/").unwrap();
            !s.path(EVENTS).join(name).exists()
        })
        .collect();
    assert_eq!(
        deleted,
        [
            "shared/a-abandoned-40-days.jsonl",
            "shared/a-finished-31-days.jsonl"
        ]
    );
    let allowed = expected["mayDelete"].as_array().unwrap();
    for name in deleted {
        assert!(allowed.contains(&json!(name)), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn a_failed_delete_is_a_warning_and_the_run_succeeds() {
    use std::os::unix::fs::PermissionsExt;

    let s = Setup::example();
    let stuck = s.old_run("stuck", "example/a", 2 * DAY);
    for n in 0..99 {
        s.old_run(&format!("r{n}"), "example/a", DAY);
    }
    // nothing can be removed from a directory without write permission
    let commands = stuck.with_extension("commands");
    s.write(&format!("{EVENTS}/stuck.commands/c.json"), "{}");
    fs::set_permissions(&commands, fs::Permissions::from_mode(0o500)).unwrap();
    // root removes it all the same
    let denied = fs::write(commands.join("probe"), "").is_err();
    let out = s.run(&s.script(""), &[], &[("FAKE_STDOUT", "answer")]);
    fs::set_permissions(&commands, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(out.stdout, b"answer");
    if denied {
        assert!(
            stderr(&out).starts_with("warning: old run files were not deleted:"),
            "{}",
            stderr(&out)
        );
        assert!(stderr(&out).contains("stuck.commands"), "{}", stderr(&out));
        assert!(stuck.exists());
    }
}
