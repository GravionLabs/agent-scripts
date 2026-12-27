//! `agent-scripts show`, with the fake harness in place of every program it could start: the
//! harness, `claude` and `git`. A start of one of them leaves a record.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use agent_scripts::run::{self, Host, Request, Status};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::isolate;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-harness");

struct Setup {
    root: TempDir,
}

impl Setup {
    /// A work directory inside a repository, a user config with fake harnesses, and a `PATH` whose
    /// `git` and `claude` are the fake harness.
    fn new() -> Setup {
        let setup = Setup {
            root: tempfile::tempdir().expect("temp dir"),
        };
        for dir in ["work/.git", "config", "bin", "scripts"] {
            fs::create_dir_all(setup.path(dir)).unwrap();
        }
        for program in ["git", "claude"] {
            let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
            let file = setup.path("bin").join(name);
            // a link: a file just written may be busy when another thread forks
            #[cfg(unix)]
            std::os::unix::fs::symlink(FAKE, file).unwrap();
            #[cfg(not(unix))]
            fs::copy(FAKE, file).unwrap();
        }
        let fake = json!({
            "command": [FAKE],
            "modelArgs": ["--model", "{model}"],
            "printArgs": ["-p", "{prompt}"],
            "toolsArgs": ["--tools", "{tools}"],
            "allowToolArgs": ["--allow", "{tool}"],
            "isolateArgs": ["--isolate"],
        });
        let mut unlimited = fake.clone();
        unlimited.as_object_mut().unwrap().remove("toolsArgs");
        let mut open = fake.clone();
        open.as_object_mut().unwrap().remove("isolateArgs");
        let mut missing = fake.clone();
        missing["command"] = json!(["no-such-program-agent-scripts"]);
        let mut stdin = fake.clone();
        stdin["printArgs"] = json!(["-p"]);
        stdin["printStdin"] = json!(true);
        let config = json!({"harnesses": {
            "fake": fake, "unlimited": unlimited, "open": open, "missing": missing,
            "stdin": stdin,
        }});
        fs::write(setup.path("config/config.json"), config.to_string()).unwrap();
        setup
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.path().join(path)
    }

    fn script(&self, name: &str, front: &str, body: &str) -> String {
        let harness = if front.contains("harness:") {
            ""
        } else {
            "harness: fake\n"
        };
        let file = self.path("scripts").join(format!("{name}.md"));
        fs::write(&file, format!("---\n{harness}{front}\n---\n{body}\n")).unwrap();
        file.to_str().unwrap().to_owned()
    }

    fn call(&self, command: &str, args: &[&str]) -> Output {
        let mut call = Command::new(env!("CARGO_BIN_EXE_agent-scripts"));
        isolate(&mut call, &self.path("home"))
            .arg(command)
            .args(args)
            .current_dir(self.path("work"))
            .env("PATH", self.path("bin"))
            .env("AGENT_SCRIPTS_CONFIG_DIR", self.path("config"))
            .env("AGENT_SCRIPTS_STATE_DIR", self.path("state"))
            .env("FAKE_RECORD", self.path("record"))
            .output()
            .expect("the agent-scripts binary starts")
    }

    /// Every file and directory, with the content of the files.
    fn tree(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn add(dir: &Path, into: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    add(&path, into);
                    into.insert(path, None);
                } else {
                    let content = fs::read(&path).unwrap();
                    into.insert(path, Some(content));
                }
            }
        }
        let mut all = BTreeMap::new();
        add(self.root.path(), &mut all);
        all
    }

    /// `show`, which must change nothing and start nothing.
    fn show(&self, args: &[&str]) -> Output {
        let before = self.tree();
        let out = self.call("show", args);
        assert_eq!(self.tree(), before, "show changed the files");
        assert!(!self.path("record").exists(), "show started a program");
        out
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn parsed(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(&out.stderr)))
}

#[test]
fn show_prints_what_a_run_would_do_and_does_nothing_of_it() {
    let s = Setup::new();
    let script = s.script(
        "plan",
        "model: m1\ntools: [Read]\ntimeout: 90s\ninputs: { who: {} }\noutput: { target: append, path: \"out/{who}.md\" }",
        "For {who}: {file} [{selection}]",
    );
    let args = [
        script.as_str(),
        "--input",
        "who=ops",
        "--file",
        "n.md",
        "--selection",
        "sel",
    ];
    let out = s.show(&[&args[..], &["--json"]].concat());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
    let plan = parsed(&out);
    let dir = plan["dir"].as_str().unwrap().to_owned();
    assert_eq!(
        fs::canonicalize(&dir).unwrap(),
        fs::canonicalize(s.path("work")).unwrap()
    );
    let path = Path::new(&dir).join("out").join("ops.md");
    assert_eq!(
        plan,
        json!({
            "argv": [FAKE, "--isolate", "--model", "m1", "--tools", "Read", "--allow", "Read",
                     "-p", "For ops: n.md [sel]"],
            "dir": dir,
            "timeout": 90,
            "output": { "target": "append", "path": path.to_str().unwrap() },
            "prompt": "For ops: n.md [sel]",
            "printStdin": false,
        })
    );

    let out = s.show(&args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    let (head, prompt) = stdout.split_once("prompt:\n").expect("a prompt");
    assert_eq!(prompt, "For ops: n.md [sel]\n");
    assert_eq!(
        head.lines().collect::<Vec<_>>(),
        [
            format!("argv: {}", plan["argv"]),
            format!("dir: {dir}"),
            "timeout: 90 s".to_owned(),
            format!("output: append {}", path.display()),
        ]
    );

    // the programs on the `PATH` do leave a record when they are started
    let out = s.call("run", &args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(s.path("record").exists());
    // and `git` is one of them: a run asks it before it finds the harness missing
    fs::remove_file(s.path("record")).unwrap();
    let missing = s.script("missing", "harness: missing", "Hi.");
    s.call("run", &[&missing, "--no-events"]);
    let record = fs::read_to_string(s.path("record")).unwrap();
    assert!(record.contains("--no-optional-locks"), "{record}");
}

#[test]
fn show_finds_a_script_by_its_name_and_prints_its_warnings() {
    let s = Setup::new();
    fs::create_dir_all(s.path("work/.agents/scripts")).unwrap();
    fs::write(
        s.path("work/.agents/scripts/hello.md"),
        "---\nharness: fake\ncolor: red\n---\nHi.\n",
    )
    .unwrap();
    let out = s.show(&["hello", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(parsed(&out)["output"], json!({ "target": "show" }));
    assert_eq!(parsed(&out)["timeout"], json!(600));
    assert_eq!(text(&out.stderr), "hello: warning: color: unknown key\n");
}

#[test]
fn show_fails_as_run_fails_before_the_harness_starts() {
    let s = Setup::new();
    let ok = s.script("ok", "", "Hi.");
    let cases: Vec<(Vec<String>, i32)> = [
        (vec!["unknown-name".to_owned()], 6),
        (vec![s.path("none.md").to_str().unwrap().to_owned()], 6),
        (vec![s.script("invalid", "timeout: 3h", "Hi.")], 6),
        (vec![ok.clone(), "--expect-sha256".into(), "00".into()], 6),
        (vec![s.script("nope", "harness: nope", "Hi.")], 6),
        (vec![s.script("unlimited", "harness: unlimited", "Hi.")], 6),
        (vec![s.script("open", "harness: open", "Hi.")], 6),
        (vec![s.script("missing", "harness: missing", "Hi.")], 3),
        (vec![s.script("input", "inputs: { who: {} }", "{who}")], 2),
        (vec![s.script("builtin", "", "{file}")], 6),
        (vec![s.script("option", "model: \"-x\"", "Hi.")], 6),
        (
            vec![s.script("replace", "output: { target: replace }", "Hi.")],
            6,
        ),
        (
            vec![s.script("path", "output: { target: file, path: \"{nope}\" }", "Hi.")],
            6,
        ),
        (
            vec![
                s.script(
                    "escape",
                    "output: { target: file, path: \"{file}\" }",
                    "Hi.",
                ),
                "--file".into(),
                "../x".into(),
            ],
            6,
        ),
        (vec![ok.clone(), "--dir".into(), "no-such-dir".into()], 6),
        (vec![ok.clone(), "--triggered".into()], 6),
        (
            vec![ok.clone(), "--selection-file".into(), "none".into()],
            2,
        ),
        (vec![ok.clone(), "--input".into(), "malformed".into()], 2),
    ]
    .into();
    for (args, code) in cases {
        for json in [false, true] {
            let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
            // the events of `run` are none of the comparison
            args.push("--no-events");
            if json {
                args.push("--json");
            }
            let shown = s.show(&args);
            let ran = s.call("run", &args);
            // `run` may have asked `git` before it found the program missing
            let _ = fs::remove_file(s.path("record"));
            assert_eq!(
                ran.status.code(),
                Some(code),
                "{args:?}: {}",
                text(&ran.stderr)
            );
            assert_eq!(shown.status.code(), Some(code), "{args:?}");
            assert_eq!(text(&shown.stderr), text(&ran.stderr), "{args:?}");
            assert!(!shown.stderr.is_empty(), "{args:?}");
            let record = |out: &Output| {
                let mut record: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
                if let Some(record) = record.as_object_mut() {
                    record.remove("durationMs");
                }
                record
            };
            assert_eq!(record(&shown), record(&ran), "{args:?}");
        }
    }
}

#[test]
fn show_of_a_triggered_run_has_its_limits() {
    let s = Setup::new();
    let script = s.script(
        "triggered",
        "harness: claude\ntools: [Read, Bash]\noutput: { target: file, path: out.md }",
        "Hi.",
    );
    let out = s.show(&[&script, "--triggered", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "warning: not given to a triggered run: Bash\n"
    );
    let plan = parsed(&out);
    let argv: Vec<&str> = plan["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(argv[..2], ["claude", "--restricted"]);
    assert!(
        argv.windows(2).any(|a| a == ["--tools", "Read"]),
        "{argv:?}"
    );
    let prompt = plan["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("Hi.\n\n---\n"), "{prompt}");
    assert!(prompt.contains("NEEDS-DECISION:"), "{prompt}");
    // the built-in claude gets it on the standard input
    assert_eq!(argv.last(), Some(&"-p"));
    assert!(!argv.iter().any(|a| a.contains("NEEDS-DECISION")));
    assert_eq!(plan["printStdin"], json!(true));

    let script = s.script(
        "protected",
        "harness: claude\noutput: { target: file, path: .git/x }",
        "Hi.",
    );
    let out = s.show(&[&script, "--triggered"]);
    assert_eq!(out.status.code(), Some(6), "{}", text(&out.stderr));
}

#[test]
fn a_plan_without_a_state_directory_is_refused_as_a_run_is() {
    let s = Setup::new();
    let request = Request {
        script: s.script("ok", "harness: claude", "Hi."),
        dir: s.path("work"),
        path: Some(s.path("bin").into_os_string()),
        ..Request::default()
    };
    let mut host = Host::default();
    let outcome = run::plan(&request, &host).unwrap_err();
    assert_eq!(outcome.record.status, Status::Refused);
    assert_eq!(
        outcome.reason.as_deref(),
        Some("there is no state directory for the run lock")
    );
    // with one, the program is found on the `PATH` of the request, and nothing creates it
    host.state_dir = Some(s.path("state"));
    let plan = run::plan(&request, &host).unwrap();
    assert_eq!(plan.argv[0], "claude");
    assert!(!s.path("state").exists() && !s.path("record").exists());
}

#[test]
fn show_tells_that_the_prompt_goes_to_the_standard_input() {
    let s = Setup::new();
    let script = s.script("stdin", "harness: stdin", "- {selection}");
    let selection = "a".repeat(200 * 1024);
    fs::write(s.path("selection"), &selection).unwrap();
    let file = s.path("selection");
    let args = [
        script.as_str(),
        "--selection-file",
        file.to_str().unwrap(),
        "--no-events",
    ];
    let out = s.show(&[&args[..], &["--json"]].concat());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let plan = parsed(&out);
    assert_eq!(plan["printStdin"], json!(true));
    assert_eq!(
        plan["argv"],
        json!([FAKE, "--isolate", "--tools", "", "-p"])
    );
    assert_eq!(plan["prompt"], json!(format!("- {selection}")));
    let out = s.show(&args);
    let stdout = text(&out.stdout);
    let (head, prompt) = stdout
        .split_once("prompt (standard input):\n")
        .expect("a prompt for the standard input");
    assert_eq!(prompt, format!("- {selection}\n"));
    assert!(
        head.starts_with(&format!("argv: {}\n", plan["argv"])),
        "{head}"
    );
    // the argv of the run is the one that was shown; without `git` only the harness is recorded
    let git = format!("bin/git{}", std::env::consts::EXE_SUFFIX);
    fs::remove_file(s.path(&git)).unwrap();
    let out = s.call("run", &args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let record = fs::read_to_string(s.path("record")).unwrap();
    let ran: Vec<&str> = record.split_terminator('\0').collect();
    assert_eq!(ran[..ran.len() - 2], ["--isolate", "--tools", "", "-p"]);
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn show_refuses_a_prompt_that_is_too_long_as_run_does() {
    let s = Setup::new();
    let script = s.script("long", "", "{selection}");
    let file = s.path("selection");
    fs::write(&file, "a".repeat(200 * 1024)).unwrap();
    let args = [
        script.as_str(),
        "--selection-file",
        file.to_str().unwrap(),
        "--no-events",
        "--json",
    ];
    let shown = s.show(&args);
    let ran = s.call("run", &args);
    assert!(!s.path("record").exists(), "a program started");
    assert_eq!((shown.status.code(), ran.status.code()), (Some(6), Some(6)));
    assert_eq!(text(&shown.stderr), text(&ran.stderr));
    assert!(text(&shown.stderr).contains("printStdin"));
    assert_eq!(parsed(&shown)["status"], json!("refused"));
}
