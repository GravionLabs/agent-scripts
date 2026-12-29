//! The agent-events run of a script run (GravionLabs/agent-events: `SPEC.md` and the `jsonl-file`
//! binding): `<dir>/<run>.jsonl` in the one directory of the user, with the start of the run and its
//! `origin`, one task for the script, its progress while the harness runs and the end of both;
//! `AGENT_EVENTS_DIR` names another directory. Nothing of the prompt or of the answer is written.
//! A failure never reaches the run: it is kept as a warning.
//!
//! After the end of its run the writer deletes the old run files of its repository, as
//! [`retention`](crate::retention) chooses them.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::format::Script;
use crate::origin::{self, Found};
use crate::retention::{self, Origin, Run};
use crate::run::{Blocked, Outcome, Status};
use crate::{changes, process};

/// The id of the one task of a run.
const TASK: &str = "script";
/// A longer harness or model id stays out: a line has at most 16384 bytes.
const MAX_ID: usize = 256;
/// The time without an event after which a progress event is written: a reader calls a run without
/// an end abandoned when its last event is an hour old.
const PROGRESS: Duration = Duration::from_secs(5 * 60);

/// The longest line of a run file, with its `\n`.
const MAX_LINE: u64 = 16_385;

/// The writer of one run file.
pub(crate) struct Events {
    /// `None` after the first failure: no line follows a lost one, so `seq` has no gap.
    file: Option<File>,
    path: PathBuf,
    /// The `origin` of the run, once its file is there.
    origin: Option<Origin>,
    run: String,
    seq: u64,
    warning: Option<String>,
    /// The time between progress events.
    interval: Duration,
    /// When the last line was written.
    written: Instant,
}

/// [`PROGRESS`], or the shorter `given` in milliseconds (`AGENT_SCRIPTS_PROGRESS_MS`, for tests).
/// Anything but a positive number is ignored.
fn interval(given: Option<&OsStr>) -> Duration {
    given
        .and_then(OsStr::to_str)
        .and_then(|ms| ms.parse().ok())
        .filter(|&ms| ms > 0)
        .map_or(PROGRESS, |ms| PROGRESS.min(Duration::from_millis(ms)))
}

/// The directory of the run files: `given` (it must be absolute), else the one directory of the user
/// of the binding, from the variables `var` and the home directory `home`. A variable that is empty
/// or relative is ignored.
fn directory(
    windows: bool,
    given: Option<&Path>,
    var: impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf, String> {
    if let Some(given) = given {
        return if given.is_absolute() {
            Ok(given.to_owned())
        } else {
            Err(format!(
                "AGENT_EVENTS_DIR: {} is not an absolute path",
                given.display()
            ))
        };
    }
    let absolute = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if windows {
        absolute("LOCALAPPDATA")
    } else {
        absolute("XDG_STATE_HOME").or_else(|| {
            home.filter(|h| h.is_absolute())
                .map(|h| h.join(".local").join("state"))
        })
    };
    base.map(|base| base.join("agent-events"))
        .ok_or_else(|| "there is no directory of the user for the run files".to_owned())
}

/// The one line git answered; `None` for a failure or no answer.
fn answer(dir: &Path, search: Option<&OsStr>, args: &[&str]) -> Option<String> {
    let out = changes::git(dir, search, args)?;
    let line = String::from_utf8_lossy(&out);
    let line = line.strip_suffix('\n').unwrap_or(&line);
    (!line.is_empty()).then(|| line.to_owned())
}

/// The `origin` of a run in `dir`. Outside a git working tree it has the host only.
fn origin_of(dir: &Path, search: Option<&OsStr>) -> Map<String, Value> {
    let host = gethostname::gethostname();
    let host = host.to_string_lossy();
    let common = answer(
        dir,
        search,
        &[
            "rev-parse",
            "--is-inside-work-tree",
            "--path-format=absolute",
            "--git-common-dir",
        ],
    );
    let common = common.as_deref().and_then(|out| out.strip_prefix("true\n"));
    let in_tree = |args: &[&str]| common.and_then(|_| answer(dir, search, args));
    let remote = in_tree(&["remote", "get-url", "origin"]);
    let branch = in_tree(&["symbolic-ref", "--quiet", "HEAD"]);
    let worktree = in_tree(&["rev-parse", "--show-toplevel"]);
    origin::origin(&Found {
        remote: remote.as_deref(),
        common_dir: common,
        branch: branch
            .as_deref()
            .and_then(|head| head.strip_prefix("refs/heads/")),
        worktree: worktree.as_deref(),
        host: Some(&host),
    })
}

/// A run id of the spec: it is the name of the file, so it has no path separator.
fn is_run_id(id: &str) -> bool {
    id.len() <= 128
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The UTC time `millis` after 1970 in RFC 3339.
fn timestamp(millis: u128) -> String {
    let seconds = u64::try_from(millis / 1000).unwrap_or(u64::MAX);
    let (day, time) = (seconds / 86_400, seconds % 86_400);
    // the civil date of a day number, in years that start in March (a leap day ends them)
    let z = day + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        time / 3600,
        time / 60 % 60,
        time % 60,
        millis % 1000
    )
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// The `origin` of a `run.started`; `None` without one, or with a `repo` that is no name.
fn read_origin(origin: Option<&Value>) -> Option<Origin> {
    let origin = origin?.as_object()?;
    let repo = match origin.get("repo") {
        None => None,
        Some(repo) => Some(repo.as_str().filter(|r| !r.is_empty())?.to_owned()),
    };
    let host = origin
        .get("host")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(Origin { repo, host })
}

/// The run of the file `path`, when its `run.started` can be read and it belongs to a writer of
/// `repo`.
fn read_run(path: &Path, id: &str, repo: Option<&str>, now: SystemTime) -> Option<Run> {
    let file = File::open(path).ok()?;
    // one `now` for all files, so their ages keep the order of their modification times
    let age = now.duration_since(file.metadata().ok()?.modified().ok()?);
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    (&mut reader)
        .take(MAX_LINE)
        .read_until(b'\n', &mut line)
        .ok()?;
    let start: Value = serde_json::from_slice(line.strip_suffix(b"\n")?).ok()?;
    let origin = read_origin(start.get("origin"));
    if start["type"] != "run.started" || !retention::is_of(origin.as_ref(), repo) {
        return None;
    }
    let pid = start["host"]["jsonl-file.pid"]
        .as_str()
        .and_then(|pid| pid.parse().ok());
    let mut finished = false;
    loop {
        line.clear();
        reader.read_until(b'\n', &mut line).ok()?;
        // a line without its `\n` is not written yet
        let Some(event) = line.strip_suffix(b"\n") else {
            break;
        };
        if serde_json::from_slice::<Value>(event).is_ok_and(|e| e["type"] == "run.finished") {
            finished = true;
            break;
        }
    }
    Some(Run {
        id: id.to_owned(),
        origin,
        finished,
        pid,
        // a time ahead of the clock is a change just now
        age: age.unwrap_or_default(),
    })
}

/// Deletes `<id>.commands/` and then `<id>.jsonl` of `dir`, so a failure leaves no commands without
/// their run. What another writer has deleted in the meantime is no failure.
fn delete(dir: &Path, id: &str) -> Result<(), String> {
    let gone = |result: io::Result<()>, path: &Path| match result {
        // the error of a delete that another writer was faster with is not always `NotFound`
        Err(e) if !matches!(fs::symlink_metadata(path), Err(m) if m.kind() == io::ErrorKind::NotFound) => {
            Err(format!("{}: {e}", path.display()))
        }
        _ => Ok(()),
    };
    let commands = dir.join(format!("{id}.commands"));
    // a file or a link of that name is not the commands of the run
    if fs::symlink_metadata(&commands).is_ok_and(|m| m.is_dir()) {
        gone(fs::remove_dir_all(&commands), &commands)?;
    }
    let file = dir.join(format!("{id}.jsonl"));
    gone(fs::remove_file(&file), &file)
}

/// Deletes the run files of `dir` that a writer with `origin` has beyond the limit; returns a
/// warning for what could not be done.
fn prune(dir: &Path, origin: &Origin) -> Option<String> {
    let failed = |e: String| Some(format!("old run files were not deleted: {e}"));
    let entries = dir
        .canonicalize()
        .and_then(|real| Ok((real, fs::read_dir(dir)?)));
    let (real, entries) = match entries {
        Ok(entries) => entries,
        Err(e) => return failed(format!("{}: {e}", dir.display())),
    };
    // nothing is deleted in the legacy directory of a repository, also when it was given
    if real.ends_with(Path::new(".agents").join("events")) {
        return None;
    }
    let repo = origin.repo.as_deref();
    let now = SystemTime::now();
    let runs: Vec<Run> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = name.to_str()?.strip_suffix(".jsonl")?;
            is_run_id(id)
                .then(|| read_run(&entry.path(), id, repo, now))
                .flatten()
        })
        .collect();
    let old = retention::beyond_limit(&runs, repo, origin.host.as_deref(), process::alive);
    let errors: Vec<String> = old
        .iter()
        .filter_map(|run| delete(dir, &run.id).err())
        .collect();
    let first = errors.first()?;
    match errors.len() {
        1 => failed(first.clone()),
        count => failed(format!("{first} (and {} more)", count - 1)),
    }
}

/// A run id no other run has, on this or another host: a UUIDv7.
fn new_run_id() -> String {
    Uuid::now_v7().to_string()
}

impl Events {
    /// Creates the file of a run of `script` in `dir` and writes the start of the run and of its
    /// task. `id` and `given` are the run id and the directory the caller wants.
    pub(crate) fn start(
        dir: &Path,
        search: Option<&OsStr>,
        given: Option<&Path>,
        id: Option<&str>,
        script: &Script,
    ) -> Events {
        let events = directory(
            cfg!(windows),
            given,
            |name| std::env::var_os(name),
            std::env::home_dir(),
        );
        let run = id.map_or_else(new_run_id, str::to_owned);
        let opened = events.and_then(|events| {
            if !is_run_id(&run) {
                return Err(format!("{run:?} is not a run id"));
            }
            let path = events.join(format!("{run}.jsonl"));
            // a file that is there belongs to another writer, and a run starts only once
            fs::create_dir_all(&events)
                .and_then(|()| File::options().append(true).create_new(true).open(&path))
                .map_err(|e| format!("{}: {e}", path.display()))
                .map(|file| (file, path))
        });
        let (file, path, warning) = match opened {
            Ok((file, path)) => (Some(file), path, None),
            Err(e) => (
                None,
                PathBuf::new(),
                Some(format!("no events are written: {e}")),
            ),
        };
        // without git the run is written, with less of its origin
        let warning = warning.or_else(|| {
            let e = process::resolve("git", search).err()?;
            Some(format!("the events do not name the repository: {e}"))
        });
        let mut events = Events {
            file,
            path,
            origin: None,
            run,
            seq: 0,
            warning,
            interval: interval(std::env::var_os("AGENT_SCRIPTS_PROGRESS_MS").as_deref()),
            written: Instant::now(),
        };
        let subject = json!({
            "kind": "agent-scripts.script",
            "id": script.name,
            "title": script.name,
        });
        let mut agent = Map::new();
        let ids = [
            ("harness", Some(&script.harness)),
            ("model", script.model.as_ref()),
        ];
        for (key, value) in ids {
            if let Some(value) = value.filter(|v| v.len() <= MAX_ID) {
                agent.insert(key.into(), json!(value));
            }
        }
        let origin = origin_of(dir, search);
        if events.file.is_some() {
            // the rules of retention take the origin as it is written
            events.origin = read_origin(Some(&Value::Object(origin.clone())));
        }
        events.write(
            "run.started",
            "info",
            json!({
                "profiles": [],
                "host": { "jsonl-file.pid": std::process::id().to_string() },
                "agent": agent,
                "subject": subject,
                "origin": origin,
            }),
        );
        events.write(
            "task.started",
            "info",
            json!({ "task": TASK, "subject": subject }),
        );
        events
    }

    /// Writes the progress of the task when the last line is as old as the interval. It is called
    /// while the harness runs. The runner cannot tell how far the agent is: none of one is done.
    pub(crate) fn tick(&mut self) {
        if self.written.elapsed() >= self.interval {
            self.write(
                "progress",
                "info",
                json!({ "task": TASK, "done": 0, "total": 1 }),
            );
        }
    }

    /// Writes the end of the task and of the run, then deletes old run files; returns the warning
    /// of the run's events. The tools a triggered run dropped are named on both ends.
    pub(crate) fn finish(mut self, ended: &Outcome) -> Option<String> {
        let status = ended.record.status;
        let (outcome, reason, tone) = match status {
            Status::Ok => ("succeeded", "done", "success"),
            Status::Cancelled => ("cancelled", status.as_str(), "warning"),
            Status::Error | Status::Failed | Status::Timeout | Status::Refused => {
                ("failed", status.as_str(), "danger")
            }
        };
        let mut end = json!({ "outcome": outcome, "reason": reason });
        match &ended.blocked {
            Some(Blocked::NeedsDecision) => end["reason"] = json!("needs-decision"),
            Some(Blocked::Denied(tools)) => {
                end["reason"] = json!("tool-denied");
                end["text"] = json!(format!("denied tool: {}", tools.join(", ")));
            }
            None => {}
        }
        let dropped = &ended.record.dropped_tools;
        if !dropped.is_empty() {
            // a line has at most 16384 bytes
            let mut room = 4096;
            let named: Vec<&String> = dropped
                .iter()
                .take_while(|tool| {
                    let fits = tool.len() < room;
                    room = room.saturating_sub(tool.len() + 1);
                    fits
                })
                .collect();
            end["agent-scripts.droppedTools"] = json!(named);
        }
        let mut task = end.clone();
        task["task"] = json!(TASK);
        self.write("task.finished", tone, task);
        self.write("run.finished", tone, end);
        let pruned = self
            .origin
            .as_ref()
            .zip(self.path.parent())
            .and_then(|(origin, dir)| prune(dir, origin));
        let warnings: Vec<String> = self.warning.into_iter().chain(pruned).collect();
        (!warnings.is_empty()).then(|| warnings.join("; "))
    }

    /// Appends one event as one line in a single write.
    fn write(&mut self, kind: &str, tone: &str, mut event: Value) {
        let Some(file) = &mut self.file else { return };
        self.written = Instant::now();
        self.seq += 1;
        event["v"] = json!(1);
        event["seq"] = json!(self.seq);
        event["ts"] = json!(timestamp(now()));
        event["run"] = json!(self.run);
        event["type"] = json!(kind);
        event["tone"] = json!(tone);
        if let Err(e) = file.write_all(format!("{event}\n").as_bytes()) {
            self.file = None;
            self.warning = Some(format!(
                "the events stop here: {}: {e}",
                self.path.display()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_rfc_3339() {
        for (millis, text) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_399_999, "2000-02-28T23:59:59.999Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_709_251_200_001, "2024-03-01T00:00:00.001Z"),
            (1_798_761_599_000, "2026-12-31T23:59:59.000Z"),
            (4_107_542_400_000, "2100-03-01T00:00:00.000Z"),
        ] {
            assert_eq!(timestamp(millis), text);
        }
    }

    #[test]
    fn run_ids() {
        let id = new_run_id();
        assert!(is_run_id(&id), "{id}");
        assert_eq!(Uuid::parse_str(&id).unwrap().get_version_num(), 7);
        assert_ne!(new_run_id(), new_run_id());
        for id in ["", ".a", "-a", "a/b", "a\\b", "a b", &"a".repeat(129)] {
            assert!(!is_run_id(id), "{id:?}");
        }
    }

    #[test]
    fn the_directory_of_the_run_files() {
        let base = std::env::temp_dir();
        let (state, local, home) = (base.join("state"), base.join("local"), base.join("home"));
        let in_home = home.join(".local").join("state").join("agent-events");
        let dir = |windows, value: Option<&OsStr>, home: Option<&Path>| {
            let var = |name: &str| {
                assert_eq!(
                    name,
                    ["XDG_STATE_HOME", "LOCALAPPDATA"][usize::from(windows)]
                );
                value.map(OsStr::to_owned)
            };
            directory(windows, None, var, home.map(Path::to_owned))
        };
        // Linux and macOS
        assert_eq!(
            dir(false, Some(state.as_os_str()), Some(&home)),
            Ok(state.join("agent-events"))
        );
        for ignored in [Some("relative"), Some(""), None] {
            let ignored = ignored.map(OsStr::new);
            assert_eq!(dir(false, ignored, Some(&home)), Ok(in_home.clone()));
            for no_home in [None, Some(Path::new("")), Some(Path::new("relative"))] {
                assert!(dir(false, ignored, no_home).is_err());
            }
            // Windows has no fallback in the home
            assert!(dir(true, ignored, Some(&home)).is_err());
        }
        assert_eq!(
            dir(true, Some(local.as_os_str()), None),
            Ok(local.join("agent-events"))
        );
    }

    #[test]
    fn a_given_directory_replaces_that_of_the_user() {
        let given = std::env::temp_dir().join("given");
        for windows in [false, true] {
            let dir = |path: &Path| directory(windows, Some(path), |_| None, None);
            assert_eq!(dir(&given), Ok(given.clone()));
            let error = dir(Path::new("relative")).unwrap_err();
            assert!(error.contains("not an absolute path"), "{error}");
        }
    }

    #[test]
    fn the_interval_can_only_be_shortened() {
        let given = |text: &str| interval(Some(OsStr::new(text)));
        assert_eq!(interval(None), Duration::from_secs(300));
        assert_eq!(given("250"), Duration::from_millis(250));
        for ignored in ["", "0", "-1", "1.5", "5s", "300001", "18446744073709551615"] {
            assert_eq!(given(ignored), PROGRESS, "{ignored:?}");
        }
    }

    #[test]
    fn nothing_follows_a_failed_write() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("r.jsonl");
        fs::write(&path, "").unwrap();
        let mut events = Events {
            // a file that is open for reading only
            file: Some(File::open(&path).unwrap()),
            path: path.clone(),
            origin: None,
            run: "r".into(),
            seq: 0,
            warning: None,
            interval: Duration::ZERO,
            written: Instant::now(),
        };
        // the progress of a long run is the line that fails
        events.tick();
        assert!(events.file.is_none());
        assert_eq!(events.seq, 1);
        events.tick();
        assert_eq!(events.seq, 1);
        let ended = Outcome::new(Status::Ok, None);
        let warning = events.finish(&ended).expect("a warning");
        assert!(warning.contains("r.jsonl"), "{warning}");
        assert_eq!(fs::read_to_string(path).unwrap(), "");
    }

    #[test]
    fn what_is_read_of_a_run_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("r.jsonl");
        let start = r#"{"type":"run.started","host":{"jsonl-file.pid":"7"},"origin":{"repo":"o/r","host":"box"}}"#;
        let end = r#"{"type":"run.finished"}"#;
        let read = |text: String| {
            fs::write(&path, text).unwrap();
            read_run(&path, "r", Some("o/r"), SystemTime::now())
        };
        let run = read(format!("{start}\nnot JSON\n{end}\n")).expect("a run");
        assert_eq!((run.finished, run.pid), (true, Some(7)));
        assert_eq!(run.origin.unwrap().host.as_deref(), Some("box"));
        // an end without its line feed is not written yet
        assert!(!read(format!("{start}\n{end}")).unwrap().finished);
        // no `run.started` that can be read, or one that names no repository of this writer
        for text in [
            String::new(),
            start.to_owned(),
            format!("not JSON\n{start}\n"),
            format!("{end}\n{start}\n"),
            format!("{}\n", start.replace("o/r", "o/other")),
            format!("{}\n", start.replace(r#""o/r""#, "1")),
        ] {
            assert!(read(text.clone()).is_none(), "{text:?}");
        }
        // a `repo` that is no name does not make a run one without a repository
        fs::write(&path, format!("{}\n", start.replace(r#""o/r""#, "null"))).unwrap();
        assert!(read_run(&path, "r", None, SystemTime::now()).is_none());
    }

    #[test]
    fn two_writers_that_delete_at_once_both_succeed() {
        let dir = tempfile::tempdir().expect("temp dir");
        for n in 0..200 {
            let start = r#"{"type":"run.started","origin":{"repo":"o/r"}}"#;
            let text = format!("{start}\n{{\"type\":\"run.finished\"}}\n");
            fs::write(dir.path().join(format!("r{n}.jsonl")), text).unwrap();
            fs::create_dir(dir.path().join(format!("r{n}.commands"))).unwrap();
        }
        let origin = Origin {
            repo: Some("o/r".into()),
            host: None,
        };
        let warnings = std::thread::scope(|scope| {
            let writers = [(); 2].map(|()| scope.spawn(|| prune(dir.path(), &origin)));
            writers.map(|writer| writer.join().unwrap())
        });
        assert_eq!(warnings, [None, None]);
        // what one has deleted before the other is no failure
        assert_eq!(delete(dir.path(), "gone"), Ok(()));
        // 100 runs with their commands: neither writer deleted more than the limit asks for
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 200);
    }
}
