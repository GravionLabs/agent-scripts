//! Running a script (ADR 0019 "Runner"): one read of the file, the checks, the harness in print
//! mode, the output target and the result record. [`plan`] stops before the harness starts and says
//! what a run would do.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::events::Events;
use crate::expand::{self, ExpandError, Values};
use crate::file_id::{self, FileId};
use crate::format::{Issue, Script, Target};
use crate::harness::{self, Call, Harness};
use crate::prompt::{self, Prompter};
use crate::{changes, dir, output, process, triggered};

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// The harness exited non-zero, or the output target failed.
    Error,
    /// The harness could not be started.
    Failed,
    Timeout,
    Cancelled,
    /// Not started by the runner.
    Refused,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Error => "error",
            Status::Failed => "failed",
            Status::Timeout => "timeout",
            Status::Cancelled => "cancelled",
            Status::Refused => "refused",
        }
    }
}

/// The result record of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub status: Status,
    /// The exit code of the harness; `None` when it did not start or a signal ended it.
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    /// The answer of the agent.
    pub text: String,
    /// Relative to the repository root; `None` outside a git working tree or without a start.
    pub changed_files: Option<Vec<String>>,
    pub output_error: Option<String>,
    /// The tool entries of the script a triggered run did not give to the agent, as written.
    pub dropped_tools: Vec<String>,
}

impl Record {
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("status".into(), json!(self.status.as_str()));
        if let Some(code) = self.exit_code {
            map.insert("exitCode".into(), json!(code));
        }
        map.insert("durationMs".into(), json!(self.duration_ms));
        map.insert("text".into(), json!(self.text));
        if let Some(files) = &self.changed_files {
            map.insert("changedFiles".into(), json!(files));
        }
        if let Some(error) = &self.output_error {
            map.insert("outputError".into(), json!(error));
        }
        if !self.dropped_tools.is_empty() {
            map.insert("droppedTools".into(), json!(self.dropped_tools));
        }
        Value::Object(map)
    }
}

/// Something a triggered run would have needed a user for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// The agent asks for a decision in the last line of its answer.
    NeedsDecision,
    /// The harness denied calls of these tools.
    Denied(Vec<String>),
}

/// A run: the record and what a host shows beside it.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub record: Record,
    /// Why the status is not `ok`, when the runner knows.
    pub reason: Option<String>,
    /// Why a triggered run that the harness finished is an `error`.
    pub blocked: Option<Blocked>,
    /// The run was refused because the caller gave too little (a required input): a usage error.
    pub usage: bool,
    /// The warnings of the script file.
    pub warnings: Vec<Issue>,
    /// What the harness wrote to its standard error.
    pub stderr: String,
    /// Why the events of the run are missing or incomplete, or old run files were not deleted. It
    /// changes nothing else of the run.
    pub events_warning: Option<String>,
}

impl Outcome {
    pub(crate) fn new(status: Status, reason: Option<String>) -> Outcome {
        Outcome {
            record: Record {
                status,
                exit_code: None,
                duration_ms: 0,
                text: String::new(),
                changed_files: None,
                output_error: None,
                dropped_tools: Vec::new(),
            },
            reason,
            blocked: None,
            usage: false,
            warnings: Vec::new(),
            stderr: String::new(),
            events_warning: None,
        }
    }
}

fn refused(reason: impl Into<String>) -> Outcome {
    Outcome::new(Status::Refused, Some(reason.into()))
}

/// What one run is asked to do.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The path of a script file, or the name of a project or user script. A name has only
    /// lowercase letters, digits and `-`; write `./name` for a file without `.md` in its name.
    pub script: String,
    /// The working directory of the run.
    pub dir: PathBuf,
    /// `{file}`, as the prompt gets it.
    pub file: Option<String>,
    /// `{selection}`.
    pub selection: Option<String>,
    pub inputs: BTreeMap<String, String>,
    /// The issue or pull request of a gh-aw run, for its `${{ github.* }}` expressions.
    pub event: Option<expand::Event>,
    /// Refuse a file whose content has another SHA-256 (hex).
    pub expect_sha256: Option<String>,
    /// Nobody started or watches this run (a schedule): it runs with the limits of ADR 0020, or is
    /// refused. See [`crate::triggered`].
    pub triggered: bool,
    /// The `PATH` of the run, a list as the operating system writes it: the harness and `git` are
    /// looked up in it, and both get it as their `PATH`. Without one it is the `PATH` of this
    /// process. For a host whose own `PATH` is short, such as a GUI app.
    pub path: Option<OsString>,
}

/// What the program that runs scripts brings.
#[derive(Debug, Clone, Default)]
pub struct Host {
    /// Definitions that replace those of the user config and the built-ins by id.
    pub harnesses: Vec<Harness>,
    /// The user config file with `harnesses`.
    pub config_file: Option<PathBuf>,
    /// The directory of the user scripts.
    pub user_scripts: Option<PathBuf>,
    /// The directory of the run locks. Without one nothing runs.
    pub state_dir: Option<PathBuf>,
    /// The host applies the target `replace` itself, with the text of the record. Without it such a
    /// script is refused.
    pub replace: bool,
    /// Write an agent-events run.
    pub events: bool,
    /// The directory of the run files, an absolute path; without one the directory of the user of the
    /// agent-events `jsonl-file` binding, such as `~/.local/state/agent-events`.
    pub events_dir: Option<PathBuf>,
    /// The id of that run; without one the runner makes one.
    pub events_run: Option<String>,
}

impl Host {
    /// The files and directories of the user.
    pub fn user() -> Host {
        // resolved once: both are in one directory, also while it is being created
        let config = dir::user_config_dir();
        Host {
            harnesses: Vec::new(),
            config_file: config.as_ref().map(|d| d.join("config.json")),
            user_scripts: config.map(|d| d.join("scripts")),
            state_dir: dir::state_dir(),
            replace: false,
            events: true,
            events_dir: std::env::var_os("AGENT_EVENTS_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
            events_run: std::env::var_os("AGENT_EVENTS_RUN")
                .filter(|id| !id.is_empty())
                .map(|id| id.to_string_lossy().into_owned()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The script file of a path or a name.
fn locate(request: &Request, host: &Host) -> Result<(PathBuf, Option<String>), String> {
    let script = &request.script;
    let is_name = !script.is_empty()
        && script
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !is_name {
        return Ok((PathBuf::from(script), None));
    }
    let root = dir::project_root(&request.dir);
    let entries =
        dir::list_root(Some(&root), host.user_scripts.as_deref()).map_err(|e| e.to_string())?;
    let mut named = entries.into_iter().filter(|e| e.name() == script);
    // several files of one name are all invalid; the first one tells why
    let entry = named
        .next()
        .ok_or_else(|| format!("unknown script {script:?}"))?;
    // a script and a workflow of one name: the file alone looks valid, so the name decides here
    if let Some(other) = named.find(|e| e.kind != entry.kind) {
        return Err(format!(
            "{script:?} names both a script and a gh-aw workflow ({}); run one by its path",
            match other.script {
                Ok(s) => s.file,
                Err(i) => i.file,
            }
            .display()
        ));
    }
    let file = match entry.script {
        Ok(s) => s.file,
        Err(i) => i.file,
    };
    Ok((file, Some(script.clone())))
}

fn reasons(file: &Path, errors: &[Issue]) -> String {
    let errors: Vec<String> = errors.iter().map(Issue::to_string).collect();
    format!("{}: invalid: {}", file.display(), errors.join("; "))
}

/// Reads the script once and checks it: the content whose hash is compared is the content that runs.
/// Returns the script, the file it was read from and the identity of that file. The identity is its
/// own only while the file is held: afterwards the system may give it to a new file.
fn load(request: &Request, host: &Host) -> Result<(Script, File, FileId), Box<Outcome>> {
    let (file, name) = locate(request, host).map_err(|e| Box::new(refused(e)))?;
    let unreadable = |e: std::io::Error| Box::new(refused(format!("{}: {e}", file.display())));
    let canonical = file
        .canonicalize()
        .map_err(|e| unreadable(dir::explain_link(&file, e)))?;
    if !canonical.is_file() {
        return Err(Box::new(refused(format!("{}: not a file", file.display()))));
    }
    let mut handle = File::open(&canonical).map_err(unreadable)?;
    let id = file_id::of(&handle).map_err(unreadable)?;
    let mut bytes = Vec::new();
    handle.read_to_end(&mut bytes).map_err(unreadable)?;
    if let Some(expected) = &request.expect_sha256 {
        let actual = hex(&Sha256::digest(&bytes));
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(Box::new(refused(format!(
                "{}: its SHA-256 is {actual}, not the expected {expected}",
                file.display()
            ))));
        }
    }
    let script = match dir::load_bytes(&file, bytes).map_err(unreadable)? {
        Ok(script) => script,
        Err(invalid) => {
            let mut outcome = refused(reasons(&invalid.file, &invalid.errors));
            outcome.warnings = invalid.warnings;
            return Err(Box::new(outcome));
        }
    };
    if name.is_some_and(|n| n != script.name) {
        return Err(Box::new(refused(format!(
            "{}: changed while it was looked up",
            file.display()
        ))));
    }
    Ok((script, handle, id))
}

const NO_STATE_DIR: &str = "there is no state directory for the run lock";

fn millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The lock of a run, released when dropped.
struct RunLock(File);

impl Drop for RunLock {
    fn drop(&mut self) {
        // closing the file alone would leave the lock to a copy of the handle, which a process that
        // another thread starts at this moment holds until its exec
        let _ = self.0.unlock();
    }
}

/// Takes the lock of the script file `id`, one for all its hard links. The operating system releases
/// it with the lock file, so a run that crashed leaves none.
fn lock(state_dir: Option<&Path>, id: FileId) -> Result<RunLock, String> {
    let locks = state_dir.ok_or(NO_STATE_DIR)?.join("locks");
    fs::create_dir_all(&locks).map_err(|e| format!("{}: {e}", locks.display()))?;
    let path = locks.join(format!("{:x}-{:x}.lock", id.volume, id.index));
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(RunLock(file)),
        Err(TryLockError::WouldBlock) => Err("a run of this script is already running".into()),
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

/// Runs the script of `request` and returns when it ended. Setting `cancel` ends the run.
pub fn run(request: &Request, host: &Host, cancel: &AtomicBool) -> Outcome {
    run_with(request, host, cancel, None)
}

/// Like [`run`], and asks `prompter` for each required input the request has no value of, in the
/// order of the script, before the run starts (see [`crate::prompt`]). A triggered run never asks.
/// The end of the input refuses the run as a usage error; `cancel` set while asking cancels it.
pub fn run_prompting(
    request: &Request,
    host: &Host,
    cancel: &AtomicBool,
    prompter: &mut dyn Prompter,
) -> Outcome {
    run_with(request, host, cancel, Some(prompter))
}

fn run_with(
    request: &Request,
    host: &Host,
    cancel: &AtomicBool,
    prompter: Option<&mut dyn Prompter>,
) -> Outcome {
    let mut started = Instant::now();
    // the file is held until the end of the run, see `load`
    let (script, _file, id) = match load(request, host) {
        Ok(loaded) => loaded,
        Err(outcome) => return *outcome,
    };
    let mut answered;
    let mut request = request;
    // how asking ended; `None` when nothing was to ask
    let mut asked = None;
    if let Some(prompter) = prompter.filter(|_| !request.triggered) {
        answered = request.clone();
        asked = Some(prompt::fill(&script, &mut answered.inputs, prompter));
        request = &answered;
        // the time somebody takes to answer is not part of the run
        started = Instant::now();
    }
    let mut events = host.events.then(|| {
        Events::start(
            &request.dir,
            request.path.as_deref(),
            host.events_dir.as_deref(),
            host.events_run.as_deref(),
            &script,
        )
    });
    let mut progress = || {
        if let Some(events) = &mut events {
            events.tick();
        }
    };
    let mut outcome = match asked {
        Some(_) if cancel.load(Ordering::SeqCst) => Outcome::new(Status::Cancelled, None),
        Some(Err(reason)) => {
            let mut outcome = refused(reason);
            outcome.usage = true;
            outcome
        }
        _ => execute(&script, id, request, host, cancel, &mut progress),
    };
    outcome.events_warning = events.and_then(|events| events.finish(&outcome));
    outcome.warnings = script.warnings;
    outcome.record.duration_ms = millis(started);
    outcome
}

/// What a run of a request would do: everything that is settled before the harness starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The argv of the harness; the program as the definition writes it.
    pub argv: Vec<String>,
    /// The working directory of the run, absolute.
    pub dir: PathBuf,
    pub timeout: Duration,
    pub target: Target,
    /// The file the targets `file` and `append` write.
    pub output_path: Option<PathBuf>,
    /// The expanded prompt, as the harness gets it (of a triggered run with its instruction).
    pub prompt: String,
    /// The prompt goes to the standard input of the harness; `argv` does not hold it.
    pub print_stdin: bool,
    /// The tool entries of the script a triggered run does not give to the agent, as written.
    pub dropped_tools: Vec<String>,
    /// The warnings of the script file.
    pub warnings: Vec<Issue>,
}

impl Plan {
    /// `{ argv, dir, timeout, output: { target, path? }, prompt, printStdin }`, the timeout in
    /// seconds.
    pub fn to_json(&self) -> Value {
        let mut output = Map::new();
        output.insert("target".into(), json!(self.target.as_str()));
        if let Some(path) = &self.output_path {
            output.insert("path".into(), json!(path.to_string_lossy()));
        }
        json!({
            "argv": self.argv,
            "dir": self.dir.to_string_lossy(),
            "timeout": self.timeout.as_secs(),
            "output": output,
            "prompt": self.prompt,
            "printStdin": self.print_stdin,
        })
    }
}

/// What [`run`] would do with `request`, without doing it: it starts no process, writes no file and
/// no events and takes no lock. An error is the outcome [`run`] would have before the harness
/// starts. Not foreseen is what only the lock or the start of the process tell: a run of the script
/// that is already running, a state directory that cannot be written and a program the system does
/// not start.
pub fn plan(request: &Request, host: &Host) -> Result<Plan, Box<Outcome>> {
    let started = Instant::now();
    let (script, _file, _id) = load(request, host)?;
    let failed = |mut outcome: Box<Outcome>| {
        outcome.warnings = script.warnings.clone();
        outcome.record.duration_ms = millis(started);
        outcome
    };
    let prepared = prepare(&script, request, host).map_err(failed)?;
    // in the order of a run: the lock needs a state directory, then the program is looked up
    let startable = if host.state_dir.is_none() {
        Err(refused(NO_STATE_DIR))
    } else {
        prepared
            .argv
            .first()
            .ok_or_else(|| "the harness has no command".to_owned())
            .and_then(|program| process::resolve(program, request.path.as_deref()))
            .map_err(|e| Outcome::new(Status::Failed, Some(e)))
    };
    if let Err(mut outcome) = startable {
        outcome.record.dropped_tools = prepared.dropped;
        return Err(failed(Box::new(outcome)));
    }
    Ok(Plan {
        argv: prepared.argv,
        dir: prepared.dir,
        timeout: script.timeout,
        target: script.output.target,
        output_path: prepared.target.map(|(file, _)| file),
        prompt: prepared.prompt,
        print_stdin: prepared.print_stdin,
        dropped_tools: prepared.dropped,
        warnings: script.warnings,
    })
}

/// The checked parts of one run.
struct Prepared {
    argv: Vec<String>,
    dir: PathBuf,
    /// The output file, and whether to append.
    target: Option<(PathBuf, bool)>,
    prompt: String,
    /// The prompt goes to the standard input.
    print_stdin: bool,
    dropped: Vec<String>,
}

fn execute(
    script: &Script,
    id: FileId,
    request: &Request,
    host: &Host,
    cancel: &AtomicBool,
    running: &mut dyn FnMut(),
) -> Outcome {
    let prepared = match prepare(script, request, host) {
        Ok(prepared) => prepared,
        Err(outcome) => return *outcome,
    };
    let mut outcome = start(
        script,
        id,
        request,
        host,
        cancel,
        &prepared.dir,
        &prepared.argv,
        prepared.print_stdin.then_some(prepared.prompt.as_str()),
        prepared.target,
        running,
    );
    outcome.record.dropped_tools = prepared.dropped;
    outcome
}

/// The planning step of a run: the harness, the directory, the prompt, the output file and the argv.
/// It reads only; [`plan`] relies on that.
fn prepare(script: &Script, request: &Request, host: &Host) -> Result<Prepared, Box<Outcome>> {
    let refusal = |reason: String| Box::new(refused(reason));
    let harness = match harness::find(
        &script.harness,
        &host.harnesses,
        host.config_file.as_deref(),
    ) {
        Ok(harness) => harness,
        Err(e) => return Err(refusal(e)),
    };
    let dir = match std::path::absolute(&request.dir) {
        Ok(dir) if dir.is_dir() => dir,
        _ => {
            return Err(refusal(format!(
                "{}: not a directory",
                request.dir.display()
            )));
        }
    };
    // the permission rules name the directory with its symlinks resolved, and so does `{dir}`
    let (dir, root) = if request.triggered {
        let resolved = triggered::directory(&dir, host)
            .and_then(|dir| triggered::rule_path(&dir).map(|root| (dir, root)));
        match resolved {
            Ok((dir, root)) => (dir, Some(root)),
            Err(e) => return Err(refusal(e)),
        }
    } else {
        (dir, None)
    };
    let values = Values {
        file: request.file.clone(),
        selection: request.selection.clone(),
        dir: dir.to_str().map(str::to_owned),
        inputs: request.inputs.clone(),
        event: request.event.clone(),
    };
    let expanded = |template: &str| {
        expand::expand(template, &script.inputs, &values).map_err(|e| {
            let mut outcome = refused(e.to_string());
            outcome.usage = matches!(e, ExpandError::MissingInput(_) | ExpandError::NoEvent(_));
            Box::new(outcome)
        })
    };
    let prompt = expanded(&script.prompt)?;
    // the output path is settled before the harness starts
    let target = match script.output.target {
        Target::Show => None,
        Target::Replace if host.replace => None,
        Target::Replace => {
            return Err(refusal(
                "the output target replace is not available here".into(),
            ));
        }
        target @ (Target::File | Target::Append) => {
            let path = expanded(script.output.path.as_deref().unwrap_or_default())?;
            let checked = output::resolve(&dir, &path).and_then(|file| {
                if root.is_some() {
                    triggered::check_output(&file)?;
                }
                Ok(file)
            });
            match checked {
                Ok(file) => Some((file, target == Target::Append)),
                Err(e) => return Err(refusal(e)),
            }
        }
    };
    let prompt = match root {
        Some(_) => triggered::instructed(&prompt),
        None => prompt,
    };
    let call = Call {
        model: script.model.as_deref(),
        max_turns: script.max_turns,
        tools: &script.tools,
        prompt: &prompt,
    };
    let built = match &root {
        Some(root) => {
            // every write below a protected directory is denied, so there is nothing to write
            let writes = triggered::protected_component(&dir).is_none();
            harness
                .triggered_argv(call, root, writes)
                .map(|call| (call.argv, call.dropped))
        }
        None => harness.argv(call).map(|argv| (argv, Vec::new())),
    };
    let (argv, dropped) = built.map_err(refusal)?;
    if !harness.print_stdin
        && let Some((program, args)) = argv.split_first()
    {
        // the file that is started; a program that is not found fails later, as it is written
        let file = process::resolve(program, request.path.as_deref());
        let program = file.map_or_else(|_| program.into(), PathBuf::into_os_string);
        // `print_args` are the end of the argv
        let prompt_args = args.len().saturating_sub(harness.print_args.len());
        process::check_length(
            process::Platform::HERE,
            &program.to_string_lossy(),
            args,
            prompt_args,
        )
        .map_err(refusal)?;
    }
    Ok(Prepared {
        argv,
        dir,
        target,
        prompt,
        print_stdin: harness.print_stdin,
        dropped,
    })
}

/// Starts the harness with `argv` in `dir`, with `input` on its standard input, and applies the output `target` (the file, and whether
/// to append). `running` is called while the harness runs.
#[allow(clippy::too_many_arguments)] // the parts of one run that `prepare` has settled
fn start(
    script: &Script,
    id: FileId,
    request: &Request,
    host: &Host,
    cancel: &AtomicBool,
    dir: &Path,
    argv: &[String],
    input: Option<&str>,
    target: Option<(PathBuf, bool)>,
    running: &mut dyn FnMut(),
) -> Outcome {
    // held until the end of the run
    let _lock = match lock(host.state_dir.as_deref(), id) {
        Ok(lock) => lock,
        Err(e) => return refused(e),
    };
    let search = request.path.as_deref();
    let before = changes::snapshot(dir, search, None, request.triggered);
    if cancel.load(Ordering::SeqCst) {
        return Outcome::new(Status::Cancelled, None);
    }
    let finished = match process::run(argv, input, dir, search, script.timeout, cancel, running) {
        Ok(finished) => finished,
        Err(e) => return Outcome::new(Status::Failed, Some(e)),
    };
    let (status, exit_code, reason) = match finished.end {
        // a signal to the runner may end the harness before the runner sees it
        _ if cancel.load(Ordering::SeqCst) => (Status::Cancelled, None, None),
        process::End::Cancelled => (Status::Cancelled, None, None),
        process::End::TimedOut => (
            Status::Timeout,
            None,
            Some(format!(
                "the harness ran longer than {} s",
                script.timeout.as_secs()
            )),
        ),
        process::End::Exited(exit) if exit.success() => (Status::Ok, exit.code(), None),
        process::End::Exited(exit) => (
            Status::Error,
            exit.code(),
            Some(format!("the harness failed: {exit}")),
        ),
    };
    let mut outcome = Outcome::new(status, reason);
    outcome.stderr = String::from_utf8_lossy(&finished.stderr).into_owned();
    outcome.record.exit_code = exit_code;
    outcome.record.text = String::from_utf8_lossy(&finished.stdout).into_owned();
    if request.triggered {
        judge(&mut outcome, &finished.stdout);
    }
    if outcome.record.status == Status::Ok
        && let Some((file, append)) = target
    {
        // asked again: the run may have changed where the path leads
        let allowed = if request.triggered {
            triggered::check_output(&file)
        } else {
            Ok(())
        };
        let text = outcome.record.text.as_bytes();
        if let Err(e) = allowed.and_then(|()| output::write(dir, &file, text, append)) {
            outcome.record.status = Status::Error;
            outcome.reason = Some(e.clone());
            outcome.record.output_error = Some(e);
        }
    }
    outcome.record.changed_files = before.and_then(|before| {
        let after = changes::snapshot(dir, search, Some(&before), request.triggered)?;
        Some(before.changed(&after))
    });
    outcome
}

/// Reads the result of a triggered call: the answer becomes the text, and a run that failed, asks
/// for a decision or had a tool call denied is an `error`. A run that timed out or was cancelled
/// stays as it is.
fn judge(outcome: &mut Outcome, stdout: &[u8]) {
    if !matches!(outcome.record.status, Status::Ok | Status::Error) {
        return;
    }
    let report = match triggered::report(stdout) {
        Ok(report) => report,
        Err(e) => {
            outcome.record.status = Status::Error;
            outcome.reason.get_or_insert(e);
            return;
        }
    };
    outcome.blocked = if triggered::needs_decision(&report.text) {
        Some(Blocked::NeedsDecision)
    } else {
        (!report.denied.is_empty()).then_some(Blocked::Denied(report.denied))
    };
    outcome.record.text = report.text;
    let reason = match &outcome.blocked {
        Some(Blocked::NeedsDecision) => "needs-decision".to_owned(),
        Some(Blocked::Denied(tools)) => format!("denied tool: {}", tools.join(", ")),
        None if report.failed && outcome.record.status == Status::Ok => {
            "the harness reports an error".to_owned()
        }
        None => return,
    };
    outcome.record.status = Status::Error;
    outcome.reason = Some(reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_free_after_a_run_although_a_copy_of_its_handle_lives() {
        let state = tempfile::tempdir().unwrap();
        let id = FileId {
            volume: 1,
            index: 2,
            links: 1,
        };
        let held = lock(Some(state.path()), id).unwrap();
        // a process another thread of the host starts holds such a copy until its exec
        let copy = held.0.try_clone().unwrap();
        drop(held);
        lock(Some(state.path()), id).unwrap();
        drop(copy);
    }
}
