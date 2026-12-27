//! Script files on disk (ADR 0019 "Storage and trust"): the project scripts of
//! `.agents/scripts/*.md`, the gh-aw workflows of `.github/workflows/*.md` (poimen ADR 0038), the
//! user scripts of `scripts/*.md` in the user config directory, and the merge of them.
//!
//! A file is read by its place: a `*.md` of a `.github/workflows` directory is a gh-aw file
//! ([`crate::gh_aw`]), any other an agent script ([`crate::format`]).
//!
//! [`create`] writes a new script from a template.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use crate::format::{self, Invalid, Issue, Kind, Script};
use crate::{gh_aw, output};

/// Replaces the user config directory of the runner (an absolute path).
pub const CONFIG_DIR_VAR: &str = "AGENT_SCRIPTS_CONFIG_DIR";
/// Replaces the state directory of the runner (an absolute path).
pub const STATE_DIR_VAR: &str = "AGENT_SCRIPTS_STATE_DIR";
/// The project scripts, relative to the repository root.
pub const PROJECT_SCRIPTS: &str = ".agents/scripts";
/// The gh-aw workflows, relative to the repository root.
pub const GH_AW_WORKFLOWS: &str = ".github/workflows";

/// A loaded script file: valid, or invalid with the reasons.
pub type Loaded = Result<Script, Box<Invalid>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Project,
    User,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Project => "project",
            Source::User => "user",
        }
    }
}

/// One entry of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub source: Source,
    /// [`Kind::GhAw`] for a file of `.github/workflows`, also when it is invalid.
    pub kind: Kind,
    pub script: Loaded,
}

impl Entry {
    pub fn name(&self) -> &str {
        name_of(&self.script)
    }
}

/// The name that counts for a script and a workflow of one name: not the stand-in of a file whose
/// name is unknown.
fn own_name(loaded: &Loaded) -> Option<&str> {
    match loaded {
        Ok(s) => Some(&s.name),
        Err(i) => i.named.then_some(i.name.as_str()),
    }
}

fn name_of(loaded: &Loaded) -> &str {
    match loaded {
        Ok(s) => &s.name,
        Err(i) => &i.name,
    }
}

/// `scripts` in the user config directory ([`user_config_dir`]); `None` when there is none.
pub fn user_scripts_dir() -> Option<PathBuf> {
    user_config_dir().map(|c| c.join("scripts"))
}

/// The user config directory of the runner: the environment variable [`CONFIG_DIR_VAR`] when it is
/// an absolute path, else `agent-scripts` in `%APPDATA%` on Windows and elsewhere in
/// `$XDG_CONFIG_HOME` (an absolute path) or `~/.config`.
///
/// On macOS it is `~/Library/Application Support/agent-scripts`, the directory up to 0.3, when
/// that one holds configuration (`config.json` or `scripts`) and the directory above does not
/// exist; [`old_config_dir`] tells.
pub fn user_config_dir() -> Option<PathBuf> {
    config_dirs().map(|c| c.used)
}

/// The old macOS config directory when it holds configuration (`config.json` or `scripts`) and is
/// another directory than the new one: a host should tell its user. It is also the default
/// [`state_dir`] of macOS, so the run locks in it do not count. `None` on other platforms and with [`CONFIG_DIR_VAR`]. Nothing is printed.
///
/// The old directory is read by the 0.4 releases only; 0.5.0 drops it, and this with it.
pub fn old_config_dir() -> Option<OldConfigDir> {
    config_dirs().and_then(|c| c.old)
}

/// The old config directory beside the new one, see [`old_config_dir`]. Its text is the warning of
/// the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldConfigDir {
    /// `~/Library/Application Support/agent-scripts`.
    pub old: PathBuf,
    /// The directory of the rule.
    pub new: PathBuf,
    /// The old directory is the one in use, because the new one does not exist.
    pub in_use: bool,
}

impl fmt::Display for OldConfigDir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (old, new) = (self.old.display(), self.new.display());
        if self.in_use {
            write!(
                f,
                "the old user config directory {old} is in use and is read by the 0.4 releases only: move its config.json and scripts to {new}"
            )
        } else {
            write!(
                f,
                "the old user config directory {old} is not read, because {new} exists: move what you still need of its config.json and scripts to {new} and remove those two from the old directory"
            )
        }
    }
}

struct ConfigDirs {
    used: PathBuf,
    old: Option<OldConfigDir>,
    /// Every directory that is or could become the one in use.
    all: Vec<PathBuf>,
}

/// The config directories of this process.
fn config_dirs() -> Option<ConfigDirs> {
    resolve(
        std::env::consts::OS,
        from_env(CONFIG_DIR_VAR),
        from_env("XDG_CONFIG_HOME"),
        dirs::home_dir().filter(|h| h.is_absolute()),
        dirs::config_dir(),
    )
}

/// The directories a triggered run must keep out of: the one in use and, on macOS, the other one.
pub(crate) fn all_config_dirs() -> Vec<PathBuf> {
    config_dirs().map_or_else(Vec::new, |c| c.all)
}

/// The rule of [`user_config_dir`] for the platform `os`. `replaced` and `xdg` are absolute paths,
/// `platform` is the config directory the platform names (used on Windows only).
fn resolve(
    os: &str,
    replaced: Option<PathBuf>,
    xdg: Option<PathBuf>,
    home: Option<PathBuf>,
    platform: Option<PathBuf>,
) -> Option<ConfigDirs> {
    let only = |used: PathBuf| ConfigDirs {
        all: vec![used.clone()],
        used,
        old: None,
    };
    if let Some(dir) = replaced {
        return Some(only(dir));
    }
    let base = if os == "windows" {
        platform
    } else {
        xdg.or_else(|| home.as_ref().map(|h| h.join(".config")))
    };
    let new = base.map(|b| b.join("agent-scripts"));
    let old = home
        .filter(|_| os == "macos")
        .map(|h| h.join("Library/Application Support/agent-scripts"));
    let (Some(new), Some(old)) = (new.clone(), old) else {
        return new.map(only);
    };
    let all = vec![new.clone(), old.clone()];
    // a link to nothing is there too: the user put it where the new directory is
    let new_exists =
        !matches!(new.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound);
    let same = matches!(
        (new.canonicalize(), old.canonicalize()),
        (Ok(a), Ok(b)) if a == b
    );
    if same || new == old || !holds_configuration(&old) {
        return Some(ConfigDirs {
            used: new,
            old: None,
            all,
        });
    }
    let used = if new_exists { &new } else { &old }.clone();
    Some(ConfigDirs {
        used,
        old: Some(OldConfigDir {
            old,
            new,
            in_use: !new_exists,
        }),
        all,
    })
}

/// Whether `dir` has an entry of a config directory, also a link to nothing. State such as the run
/// locks is none.
fn holds_configuration(dir: &Path) -> bool {
    dir.is_dir()
        && ["config.json", "scripts"].iter().any(|entry| {
            !matches!(dir.join(entry).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
        })
}

/// The state directory of the runner (the run locks): the environment variable [`STATE_DIR_VAR`]
/// when set, else `agent-scripts` in `dirs::state_dir()`, or in `dirs::data_local_dir()` on a
/// platform without a state directory.
pub fn state_dir() -> Option<PathBuf> {
    from_env(STATE_DIR_VAR).or_else(|| {
        dirs::state_dir()
            .or_else(dirs::data_local_dir)
            .map(|d| d.join("agent-scripts"))
    })
}

/// A directory from the environment; a relative path is ignored, it would depend on where the
/// runner starts.
fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The root of the repository that holds `dir` (the nearest directory with `.git`), else `dir`.
pub fn project_root(dir: &Path) -> PathBuf {
    let mut absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    // `ancestors` cuts components off the text, so a `..` left in it must be resolved first
    if absolute.components().any(|c| c == Component::ParentDir)
        && let Ok(resolved) = absolute.canonicalize()
    {
        absolute = resolved;
    }
    absolute
        .ancestors()
        .find(|a| a.join(".git").exists())
        .unwrap_or(&absolute)
        .to_owned()
}

/// Reads one file and checks it by itself. A file that cannot be read is invalid.
fn read(file: &Path) -> Loaded {
    check_one(file, std::fs::read(file).map_err(|e| explain_link(file, e)))
}

/// Says of the error `e` of reading `file` that it is a link to nothing, when it is one.
pub(crate) fn explain_link(file: &Path, e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::NotFound && file.is_symlink() {
        io::Error::new(e.kind(), "the link target does not exist")
    } else {
        e
    }
}

/// Whether `path` counts as a file of its directory: a file, also through a link, or a link that
/// cannot be followed. Such a link is read, so it is listed as invalid and, in a project, replaces
/// the user script of the same name.
fn is_file_or_broken_link(path: &Path) -> bool {
    std::fs::metadata(path).map_or_else(|_| path.is_symlink(), |m| m.is_file())
}

/// Checks what was read from `file` by itself.
fn check_one(file: &Path, bytes: io::Result<Vec<u8>>) -> Loaded {
    let text = bytes.and_then(|b| {
        String::from_utf8(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.utf8_error()))
    });
    match text {
        Ok(text) if gh_aw::is_workflow_path(file) => gh_aw::parse(file, &text),
        Ok(text) => format::parse(file, &text),
        Err(e) => Err(Box::new(Invalid {
            file: file.to_owned(),
            name: format::file_stem(file),
            named: false,
            harness: None,
            errors: vec![Issue::new("file", format!("cannot be read: {e}"))],
            warnings: Vec::new(),
        })),
    }
}

/// The text of a new script of `harness`.
fn template(harness: &str) -> String {
    // a JSON string is a YAML string, whatever the id
    let harness = serde_json::Value::from(harness).to_string();
    format!(
        r#"---
# An agent script: one saved call of an agent. Its name is the file name without `.md`.
# `agent-scripts validate` checks it, `agent-scripts show` says what a run would do.
description: What this script does
# The agent CLI that runs the script.
harness: {harness}
# A model of the harness; without it the default of the harness.
# model: sonnet
# The only tools the agent has, and they run without a prompt: names or rules of the harness.
tools: []
# Values of the prompt, given with `--input name=value` and written there as the name in braces.
# inputs:
#   topic:
#     description: What to write about
#     default: this project
# Where the answer goes: show, file or append (with `path`), or replace (a host only).
output:
  target: show
timeout: 10m
---

Replace this text with the task of the agent. It runs in {{dir}}.
"#
    )
}

/// Where [`create`] writes a script.
#[derive(Debug, Clone, Copy)]
pub enum Place<'a> {
    /// [`PROJECT_SCRIPTS`] of this repository root.
    Project(&'a Path),
    /// This directory of the user scripts.
    User(&'a Path),
}

/// Writes the script `name` from the template and returns its file. The text is checked as
/// [`load`] would check the file before anything is written. An existing file is replaced only with
/// `force`, and then the file itself: a link is not followed. An error is the reason why nothing
/// was written.
pub fn create(place: Place<'_>, name: &str, harness: &str, force: bool) -> Result<PathBuf, String> {
    if !format::is_name(name) {
        return Err(format!(
            "{name:?} is not a valid name ({})",
            format::NAME_RULE
        ));
    }
    let directory = match place {
        Place::Project(root) => root.join(PROJECT_SCRIPTS),
        Place::User(directory) => directory.to_owned(),
    };
    let file = directory.join(format!("{name}.md"));
    let at = |e: io::Error| format!("{}: {e}", file.display());
    let exists = || format!("{}: exists already; --force overwrites it", file.display());
    if let Place::Project(root) = place {
        // the repository may link `.agents` to anywhere
        output::contained(root, &directory)
            .map_err(|e| format!("the script directory cannot be used: {e}"))?;
        let workflow = root.join(GH_AW_WORKFLOWS).join(format!("{name}.md"));
        if is_file_or_broken_link(&workflow) && is_gh_aw_file(&workflow) {
            return Err(format!(
                "{name:?} is the name of the workflow {}",
                workflow.display()
            ));
        }
    }
    if !force && file.symlink_metadata().is_ok() {
        return Err(exists());
    }
    let text = template(harness);
    if let Err(invalid) = load_bytes(&file, text.clone().into_bytes()).map_err(at)? {
        let reasons: Vec<String> = invalid.errors.iter().map(Issue::to_string).collect();
        return Err(format!(
            "{}: would be invalid: {}",
            file.display(),
            reasons.join("; ")
        ));
    }
    std::fs::create_dir_all(&directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    // with `force` the text is written beside the file and moved over it, so a failure loses nothing
    let target = if force {
        directory.join(format!(".{name}.md.{}.tmp", std::process::id()))
    } else {
        file.clone()
    };
    let mut handle = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists if !force => exists(),
            _ => format!("{}: {e}", target.display()),
        })?;
    let written = handle.write_all(text.as_bytes()).and_then(|()| {
        drop(handle);
        if force {
            std::fs::rename(&target, &file)
        } else {
            Ok(())
        }
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&target);
        return Err(at(e));
    }
    Ok(file)
}

/// The `*.md` files of `dir`, one level, sorted; empty when `dir` does not exist. In a
/// `.github/workflows` directory only the files with gh-aw frontmatter.
fn script_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "md")
            && is_file_or_broken_link(&path)
            && (!gh_aw::is_workflow_path(&path) || is_gh_aw_file(&path))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Whether the file of `.github/workflows` is a gh-aw file; one that cannot be read is listed, so
/// its error shows.
fn is_gh_aw_file(file: &Path) -> bool {
    std::fs::read(file).map_or(true, |bytes| {
        String::from_utf8(bytes).map_or(true, |text| gh_aw::is_workflow(&text))
    })
}

/// Makes every script invalid whose name another file of the same directory claims too, also by
/// the stand-in of a file whose name is unknown: a run by name would else depend on the file order.
fn reject_duplicates(scripts: Vec<Loaded>) -> Vec<Loaded> {
    let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in &scripts {
        let file = match s {
            Ok(s) => &s.file,
            Err(i) => &i.file,
        };
        let file = file.file_name().unwrap_or_default().to_string_lossy();
        files
            .entry(name_of(s).to_owned())
            .or_default()
            .push(file.into_owned());
    }
    files.values_mut().for_each(|f| f.sort());
    scripts
        .into_iter()
        .map(|s| {
            let Some(all) = files.get(name_of(&s)) else {
                return s;
            };
            if all.len() < 2 {
                return s;
            }
            let error = Issue::new(
                "name",
                format!(
                    "{:?} is used by more than one script of this directory: {}",
                    name_of(&s),
                    all.join(", ")
                ),
            );
            Err(match s {
                Ok(script) => Box::new(script.into_invalid(error)),
                Err(mut invalid) => {
                    invalid.errors.push(error);
                    invalid
                }
            })
        })
        .collect()
}

/// Loads the scripts of one directory, in the order of their file names.
pub fn scan(dir: &Path) -> io::Result<Vec<Loaded>> {
    let scripts = script_files(dir)?.iter().map(|f| read(f)).collect();
    Ok(reject_duplicates(scripts))
}

/// Loads the script file `file`, including the check against the other scripts of its directory.
/// An error means that the file or its directory cannot be read.
pub fn load(file: &Path) -> io::Result<Loaded> {
    std::fs::metadata(file).map_err(|e| explain_link(file, e))?;
    in_directory(file, read(file))
}

/// As [`load`], for the content `bytes` the caller already read from `file`: the file itself is not
/// read again.
pub fn load_bytes(file: &Path, bytes: Vec<u8>) -> io::Result<Loaded> {
    in_directory(file, check_one(file, Ok(bytes)))
}

/// Checks `loaded` against the other scripts of the directory of `file`.
fn in_directory(file: &Path, loaded: Loaded) -> io::Result<Loaded> {
    let parent = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    // only a `*.md` file is a script of its directory
    if file.extension().is_none_or(|x| x != "md") {
        return Ok(loaded);
    }
    let own = file.file_name();
    let mut all: Vec<Loaded> = script_files(parent)?
        .iter()
        .filter(|f| f.file_name() != own)
        .map(|f| read(f))
        .collect();
    all.push(loaded);
    Ok(reject_duplicates(all)
        .pop()
        .expect("the file itself is in the list"))
}

/// The scripts of both directories, sorted by name. A project script replaces the user script of
/// the same name, also when it is invalid: it never falls back to another prompt.
pub fn list(project: Option<&Path>, user: Option<&Path>) -> io::Result<Vec<Entry>> {
    merge(
        entries(project, Source::Project)?,
        entries(user, Source::User)?,
    )
}

/// As [`list`], for the project of the repository root `root`: its agent scripts of
/// [`PROJECT_SCRIPTS`] and its gh-aw workflows of [`GH_AW_WORKFLOWS`], each workflow marked
/// [`Kind::GhAw`]. A name that both have is invalid in both.
pub fn list_root(root: Option<&Path>, user: Option<&Path>) -> io::Result<Vec<Entry>> {
    let mut project = Vec::new();
    if let Some(root) = root {
        let scripts = entries(Some(&root.join(PROJECT_SCRIPTS)), Source::Project)?;
        let workflows = entries(Some(&root.join(GH_AW_WORKFLOWS)), Source::Project)?;
        let clash = |e: &Entry, others: &[Entry]| {
            own_name(&e.script)
                .is_some_and(|n| others.iter().any(|o| own_name(&o.script) == Some(n)))
        };
        let reason = |e: &Entry| {
            Issue::new(
                "name",
                format!(
                    "{:?} is used by a script of {PROJECT_SCRIPTS} and a workflow of {GH_AW_WORKFLOWS}",
                    e.name()
                ),
            )
        };
        let mark = |list: &[Entry], others: &[Entry]| -> Vec<Entry> {
            list.iter()
                .cloned()
                .map(|mut e| {
                    if clash(&e, others) {
                        let error = reason(&e);
                        e.script = Err(match e.script {
                            Ok(script) => Box::new(script.into_invalid(error)),
                            Err(mut invalid) => {
                                invalid.errors.push(error);
                                invalid
                            }
                        });
                    }
                    e
                })
                .collect()
        };
        project = mark(&scripts, &workflows);
        project.append(&mut mark(&workflows, &scripts));
    }
    merge(project, entries(user, Source::User)?)
}

/// The entries of the scripts of `dir`.
fn entries(dir: Option<&Path>, source: Source) -> io::Result<Vec<Entry>> {
    let Some(dir) = dir else {
        return Ok(Vec::new());
    };
    let scripts =
        scan(dir).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
    Ok(scripts
        .into_iter()
        .map(|script| {
            let file = match &script {
                Ok(s) => &s.file,
                Err(i) => &i.file,
            };
            let kind = if gh_aw::is_workflow_path(file) {
                Kind::GhAw
            } else {
                Kind::AgentScript
            };
            Entry {
                source,
                kind,
                script,
            }
        })
        .collect())
}

/// The project entries and the user entries a project entry does not replace, sorted by name.
fn merge(mut out: Vec<Entry>, mut users: Vec<Entry>) -> io::Result<Vec<Entry>> {
    users.retain(|u| !out.iter().any(|p| p.name() == u.name()));
    out.append(&mut users);
    out.sort_by(|a, b| a.name().cmp(b.name()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule for `os` with the home `home`, without `XDG_CONFIG_HOME`.
    fn at(os: &str, home: &Path) -> ConfigDirs {
        let platform = Some(home.join("roaming"));
        resolve(os, None, None, Some(home.to_owned()), platform).unwrap()
    }

    fn old_of(home: &Path) -> PathBuf {
        home.join("Library/Application Support/agent-scripts")
    }

    #[test]
    fn each_platform_has_one_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        for (os, used) in [
            ("linux", ".config/agent-scripts"),
            ("macos", ".config/agent-scripts"),
            ("windows", "roaming/agent-scripts"),
        ] {
            let dirs = at(os, home);
            assert_eq!(dirs.used, home.join(used), "{os}");
            assert_eq!(dirs.old, None, "{os}");
        }
        for (os, used) in [
            ("linux", "xdg/agent-scripts"),
            ("macos", "xdg/agent-scripts"),
            ("windows", "roaming/agent-scripts"),
        ] {
            let dirs = resolve(
                os,
                None,
                Some(home.join("xdg")),
                Some(home.to_owned()),
                Some(home.join("roaming")),
            )
            .unwrap();
            assert_eq!(dirs.used, home.join(used), "{os}");
        }
        assert!(resolve("linux", None, None, None, None).is_none());
    }

    #[test]
    fn the_old_directory_counts_on_macos_only_and_while_the_new_one_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let (old, new) = (old_of(home), home.join(".config/agent-scripts"));
        std::fs::create_dir_all(old.join("scripts")).unwrap();

        let dirs = at("macos", home);
        assert_eq!(dirs.used, old);
        assert_eq!(
            dirs.old,
            Some(OldConfigDir {
                old: old.clone(),
                new: new.clone(),
                in_use: true,
            })
        );
        assert_eq!(dirs.all, [new.clone(), old.clone()]);
        for os in ["linux", "windows"] {
            assert_eq!(at(os, home).old, None, "{os}");
            assert_ne!(at(os, home).used, old, "{os}");
        }

        std::fs::create_dir_all(&new).unwrap();
        let dirs = at("macos", home);
        assert_eq!(dirs.used, new);
        assert!(!dirs.old.unwrap().in_use);
        assert_eq!(dirs.all, [new, old]);
    }

    #[test]
    fn the_old_directory_counts_only_when_it_holds_configuration() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let (old, new) = (old_of(home), home.join(".config/agent-scripts"));
        std::fs::create_dir_all(old.join("locks")).unwrap();

        for new_exists in [false, true] {
            if new_exists {
                std::fs::create_dir_all(&new).unwrap();
            }
            let dirs = at("macos", home);
            assert_eq!(dirs.used, new);
            assert_eq!(dirs.old, None);
            // still one a triggered run keeps out of
            assert_eq!(dirs.all, [new.clone(), old.clone()]);
        }

        std::fs::write(old.join("config.json"), "{}").unwrap();
        assert!(at("macos", home).old.is_some());
    }

    #[test]
    fn a_replaced_directory_does_not_look_at_the_old_one() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        std::fs::create_dir_all(old_of(home).join("scripts")).unwrap();
        for os in ["linux", "macos", "windows"] {
            let replaced = home.join("replaced");
            let dirs = resolve(
                os,
                Some(replaced.clone()),
                Some(home.join("xdg")),
                Some(home.to_owned()),
                None,
            )
            .unwrap();
            assert_eq!(dirs.used, replaced, "{os}");
            assert_eq!(dirs.old, None, "{os}");
            assert_eq!(dirs.all, [replaced], "{os}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_between_the_two_is_one_directory() {
        use std::os::unix::fs::symlink;

        for new_is_the_link in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path();
            let (old, new) = (old_of(home), home.join(".config/agent-scripts"));
            let (real, link) = if new_is_the_link {
                (&old, &new)
            } else {
                (&new, &old)
            };
            std::fs::create_dir_all(real.join("scripts")).unwrap();
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(real, link).unwrap();
            let dirs = at("macos", home);
            assert_eq!(dirs.used, new);
            assert_eq!(dirs.old, None);
        }
    }
}
