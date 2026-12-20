//! `changedFiles` of a run (ADR 0019 "Output"): the paths git reports as modified or untracked at
//! the end whose content differs from the start. It only reads.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::process;

/// What git reports as changed in a working tree, with the content of each path.
#[derive(Debug)]
pub(crate) struct Snapshot {
    root: PathBuf,
    /// The whole configuration of git: it names programs that `git status` starts.
    config: Vec<u8>,
    /// By the path relative to the root, as the bytes git gives.
    paths: BTreeMap<Vec<u8>, State>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Missing,
    File([u8; 32]),
    Link(PathBuf),
    /// A directory (a submodule, a nested repository) or a file that cannot be read.
    Other,
}

/// Runs `git` in `dir`. With `search` it is looked up there, and it is the `PATH` of the process.
pub(crate) fn git(dir: &Path, search: Option<&OsStr>, args: &[&str]) -> Option<Vec<u8>> {
    configured_git(dir, search, &[], args)
}

/// [`git`] with the settings `config` (`key=value`), which replace those of the repository.
fn configured_git(
    dir: &Path,
    search: Option<&OsStr>,
    config: &[String],
    args: &[&str],
) -> Option<Vec<u8>> {
    let mut command = Command::new(process::resolve("git", search).ok()?);
    if let Some(search) = search {
        command.env("PATH", search);
    }
    // a file system monitor of the repository config would be a program git starts
    command
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(config.iter().flat_map(|setting| ["-c", setting]))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        // a missing object of a partial clone is not fetched: a remote can name a program
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "");
    // `dir` names the repository, not the environment of a git hook
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(name);
    }
    let out = command.output().ok()?;
    out.status.success().then_some(out.stdout)
}

#[cfg(unix)]
pub(crate) fn path_of(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(bytes).into()
}

#[cfg(not(unix))]
pub(crate) fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

fn state(path: &Path) -> State {
    let Ok(meta) = path.symlink_metadata() else {
        return State::Missing;
    };
    if meta.is_symlink() {
        return std::fs::read_link(path).map_or(State::Other, State::Link);
    }
    if !meta.is_file() {
        return State::Other;
    }
    hash(path).map_or(State::Other, State::File)
}

fn hash(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        match file.read(&mut chunk)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&chunk[..n]),
        }
    }
}

/// The settings under which `git status` starts no program of the configuration `config` (the
/// output of `config --list -z`): no hooks and no filters. `None` when a filter cannot be named on
/// the command line.
fn without_programs(config: &[u8]) -> Option<Vec<String>> {
    let mut settings = vec!["core.hooksPath=/dev/null".to_owned()];
    for entry in config.split(|&b| b == 0) {
        let key = entry.split(|&b| b == b'\n').next().unwrap_or_default();
        let Some(rest) = key.strip_prefix(b"filter.") else {
            continue;
        };
        let Some(dot) = rest.iter().rposition(|&b| b == b'.') else {
            continue;
        };
        let name = std::str::from_utf8(&rest[..dot]).ok()?;
        if name.contains('=') {
            return None;
        }
        for (key, value) in [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ] {
            let setting = format!("filter.{name}.{key}={value}");
            if !settings.contains(&setting) {
                settings.push(setting);
            }
        }
    }
    Some(settings)
}

/// The state of the working tree that holds `dir`; `None` outside one. With the snapshot of the
/// start as `before`, also `None` when the git configuration changed since: the agent may have
/// written it, and the programs it names (filters, remotes) would run without the limits of the
/// script. With `guarded` (a triggered run) git starts no hook and no filter at all.
pub(crate) fn snapshot(
    dir: &Path,
    search: Option<&OsStr>,
    before: Option<&Snapshot>,
    guarded: bool,
) -> Option<Snapshot> {
    let top = git(dir, search, &["rev-parse", "--show-toplevel"])?;
    let top = top.strip_suffix(b"\n").unwrap_or(&top);
    let root = path_of(top);
    // listing the configuration starts nothing
    let config = git(dir, search, &["config", "--list", "-z"])?;
    if before.is_some_and(|b| b.config != config) {
        return None;
    }
    let settings = if guarded {
        without_programs(&config)?
    } else {
        Vec::new()
    };
    let status = configured_git(
        dir,
        search,
        &settings,
        &[
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            // git would run in the submodule, with its configuration
            "--ignore-submodules=all",
        ],
    )?;
    // each entry is two letters, a space and the path
    let paths = status
        .split(|&b| b == 0)
        .filter_map(|entry| entry.get(3..))
        .map(|path| (path.to_vec(), state(&root.join(path_of(path)))))
        .collect();
    Some(Snapshot {
        root,
        config,
        paths,
    })
}

impl Snapshot {
    /// The changed paths of the end `end` against this start, relative to the repository root.
    pub(crate) fn changed(&self, end: &Snapshot) -> Vec<String> {
        end.paths
            .iter()
            .filter(|(path, now)| {
                self.root != end.root || self.paths.get(*path).is_none_or(|before| before != *now)
            })
            .map(|(path, _)| String::from_utf8_lossy(path).into_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filter_of_the_configuration_is_switched_off() {
        let config = b"core.bare\nfalse\0filter.a.b.clean\nx\0filter.a.b.required\ntrue\0";
        assert_eq!(
            without_programs(config).unwrap(),
            [
                "core.hooksPath=/dev/null",
                "filter.a.b.clean=",
                "filter.a.b.smudge=",
                "filter.a.b.process=",
                "filter.a.b.required=false",
            ]
        );
        assert_eq!(without_programs(b"filter.a=b.clean\nx\0"), None);
    }
}
