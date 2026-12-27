//! Directories of scripts, in temporary directories.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use agent_scripts::dir::{self, Source};
use agent_scripts::format::Kind;

use crate::common::isolate;

fn write(dir: &Path, file: &str, text: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(file), text).unwrap();
}

fn script(front: &str, prompt: &str) -> String {
    format!("---\n{front}\n---\n{prompt}\n")
}

#[test]
fn a_project_script_replaces_the_user_script_of_the_same_name() {
    let tmp = tempfile::tempdir().unwrap();
    let (project, user) = (tmp.path().join("project"), tmp.path().join("user"));
    write(&project, "b.md", &script("{}", "project b"));
    write(&project, "other-file.md", &script("name: c", "project c"));
    write(&user, "a.md", &script("{}", "user a"));
    write(&user, "b.md", &script("{}", "user b"));
    write(&user, "c.md", &script("{}", "user c"));

    let list = dir::list(Some(&project), Some(&user)).unwrap();
    let rows: Vec<(&str, Source, &str)> = list
        .iter()
        .map(|e| {
            let s = e.script.as_ref().unwrap();
            (e.name(), e.source, s.prompt.as_str())
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("a", Source::User, "user a"),
            ("b", Source::Project, "project b"),
            ("c", Source::Project, "project c"),
        ]
    );
}

#[test]
fn an_invalid_project_script_still_replaces_the_user_script() {
    let tmp = tempfile::tempdir().unwrap();
    let (project, user) = (tmp.path().join("project"), tmp.path().join("user"));
    write(&project, "a.md", "no frontmatter");
    write(&user, "a.md", &script("{}", "user a"));

    let list = dir::list(Some(&project), Some(&user)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].source, Source::Project);
    assert!(list[0].script.is_err());
}

#[test]
fn only_md_files_of_one_level_are_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let scripts = tmp.path();
    write(scripts, "a.md", &script("{}", "a"));
    write(scripts, "notes.txt", "text");
    write(&scripts.join("sub"), "b.md", &script("{}", "b"));
    fs::create_dir(scripts.join("folder.md")).unwrap();

    let list = dir::scan(scripts).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].as_ref().unwrap().name, "a");
}

#[test]
fn a_missing_directory_has_no_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing");
    assert!(
        dir::list(Some(&missing), Some(&missing))
            .unwrap()
            .is_empty()
    );
    assert!(dir::list(None, None).unwrap().is_empty());
}

#[test]
fn a_directory_that_cannot_be_listed_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("file");
    fs::write(&file, "x").unwrap();
    assert!(dir::list(Some(&file), None).is_err());
}

#[test]
fn both_scripts_of_a_duplicate_name_are_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    // the name of one comes from its file name, the other sets it, and is broken in another way
    write(tmp.path(), "a.md", &script("{}", "first"));
    write(
        tmp.path(),
        "z.md",
        &script("name: a\ntools: Read", "second"),
    );
    write(tmp.path(), "ok.md", &script("{}", "ok"));

    let list = dir::scan(tmp.path()).unwrap();
    let errors: Vec<Vec<&str>> = list
        .iter()
        .map(|s| match s {
            Ok(_) => Vec::new(),
            Err(i) => i.errors.iter().map(|e| e.key.as_str()).collect(),
        })
        .collect();
    assert_eq!(errors, [vec!["name"], vec![], vec!["tools", "name"]]);

    // loading one file alone sees the other one too
    assert!(dir::load(&tmp.path().join("a.md")).unwrap().is_err());
    assert!(dir::load(&tmp.path().join("ok.md")).unwrap().is_ok());
}

#[test]
fn a_stand_in_name_is_a_duplicate_in_both_file_orders() {
    // `foo.md` is invalid and its name unknown: it claims `foo` by its file name
    for broken in ["no frontmatter", "---\nname: My Foo\n---\nbad name\n"] {
        for other in ["a.md", "zz.md"] {
            let tmp = tempfile::tempdir().unwrap();
            write(tmp.path(), "foo.md", broken);
            write(tmp.path(), other, &script("name: foo", "other"));
            write(tmp.path(), "ok.md", &script("{}", "ok"));

            let list = dir::list(Some(tmp.path()), None).unwrap();
            let mut files = [other, "foo.md"];
            files.sort_unstable();
            let reason = format!(
                "\"foo\" is used by more than one script of this directory: {}",
                files.join(", ")
            );
            assert_eq!(list.len(), 3);
            for entry in list.iter().filter(|e| e.name() != "ok") {
                let invalid = entry.script.as_ref().unwrap_err();
                assert_eq!(entry.name(), "foo");
                assert!(
                    invalid
                        .errors
                        .iter()
                        .any(|e| e.key == "name" && e.reason == reason),
                    "{:?}",
                    invalid.errors
                );
            }
            assert!(list.iter().any(|e| e.name() == "ok" && e.script.is_ok()));
            for file in files {
                assert!(
                    dir::load(&tmp.path().join(file)).unwrap().is_err(),
                    "{file}"
                );
            }
        }
    }
}

#[test]
fn a_script_of_an_unknown_format_keeps_its_name() {
    let tmp = tempfile::tempdir().unwrap();
    let (project, user) = (tmp.path().join("project"), tmp.path().join("user"));
    write(
        &project,
        "foo.md",
        &script("format: 2\nname: deploy", "new"),
    );
    write(&user, "deploy.md", &script("{}", "user"));

    let list = dir::list(Some(&project), Some(&user)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].name(), list[0].source),
        ("deploy", Source::Project)
    );
    assert!(list[0].script.is_err());

    // and it is a duplicate of a script with that name in its own directory
    write(&project, "a.md", &script("name: deploy", "a"));
    assert!(dir::load(&project.join("a.md")).unwrap().is_err());
}

#[test]
fn a_file_that_is_not_utf8_is_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.md");
    fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
    let invalid = dir::load(&file).unwrap().unwrap_err();
    assert_eq!(invalid.name, "a");
    assert_eq!(invalid.errors[0].key, "file");
}

#[test]
fn loading_a_missing_file_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(dir::load(&tmp.path().join("missing.md")).is_err());
}

#[test]
fn the_project_root_is_the_directory_with_git() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let deep = root.join("src/deep");
    fs::create_dir_all(&deep).unwrap();
    // a worktree has a `.git` file
    fs::write(root.join(".git"), "gitdir: elsewhere").unwrap();
    assert_eq!(dir::project_root(&deep), root);
    assert_eq!(dir::project_root(&root), root);
}

#[test]
fn dot_dot_is_resolved_before_the_root_is_searched() {
    let tmp = tempfile::tempdir().unwrap();
    // the real path: macOS and Windows reach their temporary directory through links or short names
    let base = tmp.path().canonicalize().unwrap();
    let (repo, plain) = (base.join("repo"), base.join("plain"));
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&plain).unwrap();
    // pushed one by one: `join("../plain")` would keep the `/` on Windows
    let sideways = repo.join("..").join("plain");
    assert_eq!(dir::project_root(&sideways), plain);
    assert_ne!(dir::project_root(&repo.join("..")), repo);
}

/// Links `link` to a target that does not exist. `false`, with the reason on standard error, where
/// this user cannot create symlinks (Windows without the privilege).
fn dangling_link(link: &Path) -> bool {
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    let target = link.with_file_name("no-such-target");
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(target, link) {
        // ERROR_PRIVILEGE_NOT_HELD
        assert_eq!(e.raw_os_error(), Some(1314), "{e}");
        eprintln!("skipped: symlinks cannot be created here: {e}");
        return false;
    }
    true
}

/// The binary with the project of `tmp/repo` and the user directories in `tmp`. The only harness a
/// script of these tests has is the fake one, which records its calls in `tmp/record`.
fn binary(tmp: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-scripts"));
    isolate(&mut command, &tmp.join("home"))
        .args(args)
        .current_dir(tmp.join("repo"))
        .env("AGENT_SCRIPTS_CONFIG_DIR", tmp.join("config"))
        .env("AGENT_SCRIPTS_STATE_DIR", tmp.join("state"))
        .env("FAKE_RECORD", tmp.join("record"))
        .output()
        .expect("the agent-scripts binary starts")
}

#[test]
fn a_dangling_project_link_is_invalid_and_hides_the_user_script() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    fs::create_dir_all(tmp.join("repo/.git")).unwrap();
    let link = tmp.join("repo/.agents/scripts/a.md");
    if !dangling_link(&link) {
        return;
    }
    let fake = serde_json::json!({"harnesses": {"fake": {
        "command": [env!("CARGO_BIN_EXE_fake-harness")],
        "printArgs": ["-p", "{prompt}"],
        "toolsArgs": ["--tools", "{tools}"],
        "allowToolArgs": ["--allow", "{tool}"],
        "isolateArgs": ["--isolate"],
    }}});
    write(&tmp.join("config"), "config.json", &fake.to_string());
    write(
        &tmp.join("config/scripts"),
        "a.md",
        &script("harness: fake", "user a"),
    );
    let reason = "the link target does not exist";

    let out = binary(tmp, &["list"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let row: Vec<&str> = stdout.split_whitespace().take(2).collect();
    assert_eq!(row, ["a", "project"], "{stdout}");
    assert!(
        stdout.contains(&format!("invalid: file: cannot be read: {reason}")),
        "{stdout}"
    );

    // by its name, and by its path
    // exit code 6 is a refused run, 2 an invalid file
    for (args, code) in [(["run", "a"], 6), (["validate", ".agents/scripts/a.md"], 2)] {
        let out = binary(tmp, &args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert!(
            stderr.contains("a.md") && stderr.contains(reason),
            "{stderr}"
        );
    }
    assert!(!tmp.join("record").exists(), "a harness was started");
}

#[test]
fn a_dangling_workflow_link_is_invalid_and_keeps_its_name() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    if !dangling_link(&root.join(".github/workflows/a.md")) {
        return;
    }

    let list = dir::list_root(Some(root), None).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].name(), list[0].kind), ("a", Kind::GhAw));
    assert!(list[0].script.is_err());

    // a new script of that name would clash with it
    let error = dir::create(dir::Place::Project(root), "a", "claude", false).unwrap_err();
    assert!(error.contains("is the name of the workflow"), "{error}");
}

/// The binary with the home `tmp/home` and the user config directory of the platform's rule.
#[cfg(unix)]
fn at_home(tmp: &Path, args: &[&str], env: &[(&str, &Path)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-scripts"));
    isolate(&mut command, &tmp.join("home"))
        .args(args)
        .current_dir(tmp.join("repo"))
        .envs(env.iter().copied())
        .output()
        .expect("the agent-scripts binary starts")
}

/// A home with a repository beside it, and the new and the old macOS config directory in it.
#[cfg(unix)]
fn two_directories(tmp: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    fs::create_dir_all(tmp.join("repo/.git")).unwrap();
    (
        tmp.join("home/.config/agent-scripts"),
        tmp.join("home/Library/Application Support/agent-scripts"),
    )
}

/// The names that `out` lists, and the lines of its standard error.
#[cfg(unix)]
fn listed(out: &Output) -> (Vec<String>, Vec<String>) {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let names = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
        .collect();
    let stderr = String::from_utf8_lossy(&out.stderr);
    (names, stderr.lines().map(str::to_owned).collect())
}

/// Asserts that `stderr` is the one warning about `old` and `new`, with what to do.
#[cfg(target_os = "macos")]
fn warned(stderr: &[String], old: &Path, new: &Path, what: &str) {
    assert_eq!(stderr.len(), 1, "{stderr:?}");
    let line = &stderr[0];
    assert!(line.starts_with("warning: "), "{line}");
    for part in [&old.display().to_string(), &new.display().to_string()] {
        assert!(line.contains(part.as_str()), "{line}");
    }
    assert!(line.contains(what), "{line}");
}

#[cfg(target_os = "macos")]
#[test]
fn the_old_macos_directory_is_used_as_a_whole_until_the_new_one_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let (new, old) = two_directories(tmp);
    // a harness only the old `config.json` defines
    let fake = serde_json::json!({"harnesses": {"mine": {
        "command": [env!("CARGO_BIN_EXE_fake-harness")],
        "printArgs": ["-p", "{prompt}"],
    }}});
    write(&old, "config.json", &fake.to_string());
    write(&old.join("scripts"), "a.md", &script("{}", "a"));

    let (names, stderr) = listed(&at_home(tmp, &["list"], &[]));
    assert_eq!(names, ["a"]);
    warned(&stderr, &old, &new, "move its config.json and scripts to");

    // the new script hides nothing: it goes beside the others, with the harness of the old config
    let out = at_home(tmp, &["new", "b", "--user", "--harness", "mine"], &[]);
    let (printed, stderr) = listed(&out);
    assert_eq!(printed.len(), 1);
    warned(&stderr, &old, &new, "move its config.json and scripts to");
    assert!(old.join("scripts/b.md").is_file());
    assert!(!new.exists(), "the new directory was created");

    // one warning per call, also for a command that fails, and the exit code stays
    let out = at_home(tmp, &["run", "nope", "--json"], &[]);
    assert_eq!(out.status.code(), Some(6), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.matches("old user config directory").count(),
        1,
        "{stderr}"
    );
    let record: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(record["status"], "refused");

    // once both exist, only the new one counts
    write(&new.join("scripts"), "c.md", &script("{}", "c"));
    let (names, stderr) = listed(&at_home(tmp, &["list"], &[]));
    assert_eq!(names, ["c"]);
    warned(&stderr, &old, &new, "is not read");
    // nothing was moved or removed
    for file in ["config.json", "scripts/a.md", "scripts/b.md"] {
        assert!(old.join(file).is_file(), "{file}");
    }
    assert!(!new.join("config.json").exists());

    // a replaced directory: the old one is not looked at
    let replaced = tmp.join("replaced");
    write(&replaced.join("scripts"), "d.md", &script("{}", "d"));
    let env = [("AGENT_SCRIPTS_CONFIG_DIR", replaced.as_path())];
    let (names, stderr) = listed(&at_home(tmp, &["list"], &env));
    assert_eq!(names, ["d"]);
    assert!(stderr.is_empty(), "{stderr:?}");

    // a link makes both one directory
    fs::remove_dir_all(&new).unwrap();
    std::os::unix::fs::symlink(&old, &new).unwrap();
    let (names, stderr) = listed(&at_home(tmp, &["list"], &[]));
    assert_eq!(names, ["a", "b"]);
    assert!(stderr.is_empty(), "{stderr:?}");
}

/// The default state directory of macOS is the old config directory: its run locks are no
/// configuration.
#[cfg(target_os = "macos")]
#[test]
fn the_run_locks_do_not_make_an_old_macos_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let (new, old) = two_directories(tmp);
    // the harness comes from a replaced config directory, so the home stays without configuration
    let replaced = tmp.join("replaced");
    let fake = serde_json::json!({"harnesses": {"fake": {
        "command": [env!("CARGO_BIN_EXE_fake-harness")],
        "printArgs": ["-p", "{prompt}"],
        "toolsArgs": ["--tools", "{tools}"],
        "allowToolArgs": ["--allow", "{tool}"],
        "isolateArgs": ["--isolate"],
    }}});
    write(&replaced, "config.json", &fake.to_string());
    write(
        &tmp.join("repo/.agents/scripts"),
        "a.md",
        &script("harness: fake", "a"),
    );
    let record = tmp.join("record");
    let env = [
        ("AGENT_SCRIPTS_CONFIG_DIR", replaced.as_path()),
        ("FAKE_RECORD", record.as_path()),
    ];
    let out = at_home(tmp, &["run", "a"], &env);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        old.join("locks").is_dir(),
        "the run left no lock in {old:?}"
    );

    let (names, stderr) = listed(&at_home(tmp, &["list"], &[]));
    assert_eq!(names, ["a"]);
    assert!(stderr.is_empty(), "{stderr:?}");
    let (_, stderr) = listed(&at_home(tmp, &["new", "mine", "--user"], &[]));
    assert!(stderr.is_empty(), "{stderr:?}");
    assert!(new.join("scripts/mine.md").is_file());
    assert!(!old.join("scripts").exists());
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn the_macos_directory_is_not_read_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let (_, old) = two_directories(tmp);
    write(&old.join("scripts"), "a.md", &script("{}", "a"));
    let (names, stderr) = listed(&at_home(tmp, &["list"], &[]));
    assert!(
        names.is_empty() && stderr.is_empty(),
        "{names:?} {stderr:?}"
    );
}

#[cfg(unix)]
#[test]
fn xdg_config_home_counts_when_it_is_an_absolute_path() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path();
    let (default, _) = two_directories(tmp);
    write(&default.join("scripts"), "home.md", &script("{}", "a"));
    let xdg = tmp.join("xdg");
    write(
        &xdg.join("agent-scripts/scripts"),
        "xdg.md",
        &script("{}", "a"),
    );

    let env = [("XDG_CONFIG_HOME", xdg.as_path())];
    assert_eq!(listed(&at_home(tmp, &["list"], &env)).0, ["xdg"]);
    // relative from the repository, where it would name the same directory
    let env = [("XDG_CONFIG_HOME", Path::new("../xdg"))];
    assert_eq!(listed(&at_home(tmp, &["list"], &env)).0, ["home"]);
}
