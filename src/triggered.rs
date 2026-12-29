//! The limits of a triggered run (ADR 0020 "Tools of a triggered run" and "A run cannot ask"): a
//! run a host started without a user action. Everything here is decided by the runner; what it
//! cannot prove to be inside the bounds is dropped or refused.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::dir;
use crate::run::Host;

/// How the last line of an answer starts when the agent needs a decision of the user.
pub const NEEDS_DECISION: &str = "NEEDS-DECISION:";

/// A path with one of these components, compared without case, is never written: such a file runs
/// code or instructs later agents.
const PROTECTED: [&str; 12] = [
    ".git",
    ".agents",
    ".claude",
    ".poimen",
    ".vscode",
    ".github",
    ".husky",
    ".envrc",
    ".mcp.json",
    "claude.md",
    "claude.local.md",
    "agents.md",
];

/// The prompt of a triggered run: `prompt` and the fixed instruction.
pub(crate) fn instructed(prompt: &str) -> String {
    format!(
        "{prompt}\n\n---\nThis run was started by a trigger: nobody watches it and nobody can answer you. If a decision of the user is needed, do not guess: end your answer with a last line that starts with `{NEEDS_DECISION}`, followed by your question."
    )
}

/// Whether the last line of the answer carries the marker. Markdown around it does not hide it.
pub(crate) fn needs_decision(text: &str) -> bool {
    const DECORATION: &[char] = &['*', '_', '`', '>', '#', '-', ' ', '\t'];
    text.lines()
        .rev()
        .map(|line| line.trim().trim_start_matches(DECORATION))
        // closing fences and the like say nothing
        .find(|line| !line.is_empty())
        .is_some_and(|line| {
            line.get(..NEEDS_DECISION.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(NEEDS_DECISION))
        })
}

/// A name as a file system that ignores case (and, on Windows, trailing dots, spaces and the name
/// of a stream) would take it.
fn folded(name: &str) -> String {
    let name = name.split(':').next().unwrap_or_default();
    name.trim_end_matches(['.', ' '])
        // upper case first: it also folds letters such as the long s
        .to_uppercase()
        .to_lowercase()
}

/// The first component of `path` that is never written.
pub(crate) fn protected_component(path: &Path) -> Option<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .find(|c| PROTECTED.contains(&folded(c).as_str()))
        .map(|c| c.into_owned())
}

/// `path` with the symlinks of what exists of it resolved.
fn real(path: &Path) -> PathBuf {
    for existing in path.ancestors() {
        if let Ok(resolved) = existing.canonicalize() {
            let rest = path.strip_prefix(existing).unwrap_or(Path::new(""));
            let joined = if rest.as_os_str().is_empty() {
                resolved
            } else {
                resolved.join(rest)
            };
            return plain(joined);
        }
    }
    path.to_owned()
}

/// Without the `\\?\` that Windows puts before a resolved path of a drive.
fn plain(path: PathBuf) -> PathBuf {
    if cfg!(windows)
        && let Some(rest) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\"))
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.into();
    }
    path
}

/// Refuses an output file of a triggered run that is, or leads to, a path that is never written.
pub(crate) fn check_output(file: &Path) -> Result<(), String> {
    for path in [file.to_owned(), real(file)] {
        if let Some(component) = protected_component(&path) {
            return Err(format!(
                "{}: a triggered run writes nothing below {component:?}",
                file.display()
            ));
        }
    }
    Ok(())
}

/// Whether `path` is `base` or lies below it, compared without case.
fn within(path: &Path, base: &Path) -> bool {
    let fold = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| folded_case(&c.as_os_str().to_string_lossy()))
            .collect()
    };
    fold(path).starts_with(&fold(base))
}

fn folded_case(name: &str) -> String {
    name.to_uppercase().to_lowercase()
}

/// The user configuration of poimen, the runner and the harness: directories and files.
fn configuration(host: &Host, home: Option<&Path>) -> Vec<PathBuf> {
    let mut all = Vec::new();
    if let Some(home) = home {
        for path in [
            ".claude",
            ".claude.json",
            ".claude/settings.json",
            ".claude/CLAUDE.md",
            // poimen keeps its files there on every system
            ".config/poimen",
            ".config/poimen/config.json",
            ".config/poimen-rc",
            ".config/poimen-rc/config.json",
        ] {
            all.push(home.join(path));
        }
    }
    if let Some(claude) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        let claude = PathBuf::from(claude);
        all.push(claude.join("settings.json"));
        all.push(claude);
    }
    // also the directory that is not in use: the run must not fill the one that counts later
    for runner in dir::all_config_dirs() {
        all.push(runner.join("config.json"));
        all.push(runner.join("scripts"));
        all.push(runner);
    }
    if let Some(file) = &host.config_file {
        all.push(file.clone());
    }
    all.extend(host.user_scripts.clone());
    all
}

/// The directory of a triggered run: `dir` with its symlinks resolved. Refused when it is or holds
/// the home directory, or holds or lies in the user configuration.
pub(crate) fn directory(dir: &Path, host: &Host) -> Result<PathBuf, String> {
    let resolved = dir
        .canonicalize()
        .map(plain)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let refuse = |what: &str| {
        Err(format!(
            "{}: a triggered run does not start in {what}",
            resolved.display()
        ))
    };
    let home = dirs::home_dir();
    let Some(home) = home.as_deref().filter(|h| h.is_absolute()) else {
        return refuse("any directory while the home directory is unknown");
    };
    if within(&real(home), &resolved) || within(home, &resolved) {
        return refuse("the home directory or a directory that holds it");
    }
    for config in configuration(host, Some(home)) {
        for path in [real(&config), config] {
            if within(&path, &resolved) || within(&resolved, &path) {
                return refuse("a directory that holds, or lies in, the user configuration");
            }
        }
    }
    Ok(resolved)
}

/// `dir` as a permission rule of claude writes an absolute path (`//path`, on Windows `//c/path`).
/// An error when a rule could mean more than this directory.
pub(crate) fn rule_path(dir: &Path) -> Result<String, String> {
    let unfit = || {
        format!(
            "{}: its name cannot be written into a permission rule that stays inside it",
            dir.display()
        )
    };
    let mut text = dir.to_str().ok_or_else(unfit)?.to_owned();
    if cfg!(windows) {
        let bytes = text.as_bytes();
        if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
            return Err(unfit());
        }
        let drive = char::from(bytes[0].to_ascii_lowercase());
        text = format!("/{drive}{}", text[2..].replace('\\', "/"));
    }
    let glob = |c: char| c.is_control() || "*?[]{}\\".contains(c);
    if !text.starts_with('/') || text.contains(glob) {
        return Err(unfit());
    }
    Ok(format!("/{}", text.trim_end_matches('/')))
}

/// The scope of a rule of a script as a path below the directory `root` (a [`rule_path`]); `None`
/// when it cannot be proven to stay below it.
pub(crate) fn scope_below(root: &str, scope: &str) -> Option<String> {
    let relative = match scope.strip_prefix(root) {
        Some(rest) => rest.strip_prefix('/')?,
        None => {
            let mut rest = scope;
            while let Some(shorter) = rest.strip_prefix("./") {
                rest = shorter;
            }
            rest
        }
    };
    let unclear = relative.is_empty()
        || relative.starts_with(['/', '~', '!'])
        || relative.contains(|c: char| c.is_control() || c == '\\')
        || relative.as_bytes().get(1) == Some(&b':')
        || relative.split('/').any(|part| part == "..");
    (!unclear).then(|| format!("{root}/{relative}"))
}

/// `name` as a pattern that matches it in every case.
fn any_case(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// The settings of the call: the rules `allow`, and no write to a protected path below `root`.
pub(crate) fn settings(root: &str, allow: &[String]) -> String {
    let deny: Vec<String> = PROTECTED
        .iter()
        .flat_map(|name| {
            let name = any_case(name);
            [
                format!("Edit({root}/**/{name})"),
                format!("Edit({root}/**/{name}/**)"),
            ]
        })
        .collect();
    json!({ "permissions": { "allow": allow, "deny": deny } }).to_string()
}

/// What claude reports at the end of a call with `--output-format json`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub text: String,
    /// The tools whose calls were denied, each once.
    pub denied: Vec<String>,
    /// The harness says that the call failed.
    pub failed: bool,
}

/// Reads the report; an error when it does not say whether a tool call was denied.
pub(crate) fn report(stdout: &[u8]) -> Result<Report, String> {
    let value: Value = serde_json::from_slice(stdout)
        .map_err(|e| format!("the harness gave no result to check: {e}"))?;
    let denials = value
        .get("permission_denials")
        .and_then(Value::as_array)
        .ok_or("the harness gave no result to check: it has no permission_denials")?;
    let mut denied: Vec<String> = Vec::new();
    for denial in denials {
        let tool = denial
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        if !denied.contains(&tool) {
            denied.push(tool);
        }
    }
    let text = value.get("result").and_then(Value::as_str);
    let failed = value.get("is_error") != Some(&Value::Bool(false)) || text.is_none();
    Ok(Report {
        text: text.unwrap_or_default().to_owned(),
        denied,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths_at_any_depth_and_in_any_case() {
        for path in [
            ".git/config",
            ".GIT",
            "a/.Git/x",
            "a/b/.claude/settings.json",
            ".agents/scripts/s.md",
            ".poimen",
            ".vscode/tasks.json",
            ".GitHub/workflows/ci.yml",
            ".husky/pre-commit",
            "a/.envrc",
            ".mcp.json",
            "sub/Claude.md",
            "CLAUDE.local.md",
            "docs/agents.MD",
            ".git./x",
            ".git /x",
            ".git::$INDEX_ALLOCATION",
            ".agent\u{17f}/x",
            ".hus\u{212a}y",
        ] {
            assert!(protected_component(Path::new(path)).is_some(), "{path}");
        }
        for path in [
            "a/git",
            ".gitignore",
            ".gitattributes",
            "claude.md.bak",
            "AGENTS",
            "x.claude/y",
            "docs/github/a",
        ] {
            assert_eq!(protected_component(Path::new(path)), None, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_output_file_does_not_reach_a_protected_path_through_a_symlink() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let dir = tmp.path().canonicalize().unwrap();
        std::fs::create_dir_all(dir.join(".github")).unwrap();
        std::fs::create_dir(dir.join("docs")).unwrap();
        std::os::unix::fs::symlink(".github", dir.join("link")).unwrap();
        assert!(check_output(&dir.join("docs/a.md")).is_ok());
        assert!(check_output(&dir.join("link/a.md")).is_err());
        assert!(check_output(&dir.join("docs/.Claude/a.md")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_directory_is_resolved_and_never_the_home_or_the_configuration() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path().canonicalize().unwrap();
        for dir in ["work", "dotfiles/runner", "dotfiles/runner/scripts"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::os::unix::fs::symlink(root.join("work"), root.join("link")).unwrap();
        let host = Host {
            config_file: Some(root.join("dotfiles/runner/config.json")),
            user_scripts: Some(root.join("dotfiles/runner/scripts")),
            ..Host::default()
        };
        assert_eq!(directory(&root.join("link"), &host), Ok(root.join("work")));
        for dir in ["dotfiles", "dotfiles/runner", "dotfiles/runner/scripts"] {
            assert!(directory(&root.join(dir), &host).is_err(), "{dir}");
        }
        let home = dirs::home_dir().expect("a home directory");
        for dir in [home.as_path(), Path::new("/")] {
            assert!(directory(dir, &Host::default()).is_err(), "{dir:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_rule_path_names_one_directory() {
        assert_eq!(rule_path(Path::new("/a b/(c)")).unwrap(), "//a b/(c)");
        for dir in ["/a*", "/a?", "/[a]", "/{a}", "/a\\b", "/a\nb", "a"] {
            assert!(rule_path(Path::new(dir)).is_err(), "{dir}");
        }
    }

    #[test]
    fn only_a_scope_that_stays_below_the_directory_is_kept() {
        for (scope, below) in [
            ("docs/**", "//w/docs/**"),
            ("./a.md", "//w/a.md"),
            ("*.md", "//w/*.md"),
            ("//w/a", "//w/a"),
        ] {
            assert_eq!(scope_below("//w", scope).as_deref(), Some(below), "{scope}");
        }
        for scope in [
            "",
            "./",
            "/etc/**",
            "//etc/**",
            "//wx/a",
            "//w",
            "//w/../a",
            "~/a",
            "!a",
            "../a",
            "a/../../b",
            "..\\a",
            "C:/a",
            ".//etc",
        ] {
            assert_eq!(scope_below("//w", scope), None, "{scope}");
        }
    }

    #[test]
    fn the_marker_counts_on_the_last_line_only() {
        for text in [
            "NEEDS-DECISION: which one?",
            "done\nneeds-decision: x\n\n",
            "a\n**NEEDS-DECISION:** x",
            "a\n> NEEDS-DECISION: x",
            "```\nNEEDS-DECISION: x\n```\n",
        ] {
            assert!(needs_decision(text), "{text:?}");
        }
        for text in [
            "",
            "NEEDS-DECISION: x\nbut I went on",
            "I print NEEDS-DECISION: when unsure",
            "NEEDS-DECISION",
            "ääääääääääääääää",
        ] {
            assert!(!needs_decision(text), "{text:?}");
        }
    }

    #[test]
    fn a_report_says_what_was_denied() {
        let got = report(
            br#"{"is_error":false,"result":"r","permission_denials":[{"tool_name":"Write"},{"tool_name":"Write"},{}]}"#,
        )
        .unwrap();
        assert_eq!(got.text, "r");
        assert_eq!(got.denied, ["Write", "unknown"]);
        assert!(!got.failed);
        for failed in [
            r#"{"is_error":true,"result":"r","permission_denials":[]}"#,
            r#"{"result":"r","permission_denials":[]}"#,
            r#"{"is_error":false,"permission_denials":[]}"#,
        ] {
            assert!(report(failed.as_bytes()).unwrap().failed, "{failed}");
        }
        for none in ["", "answer", r#"{"result":"r","is_error":false}"#] {
            assert!(report(none.as_bytes()).is_err(), "{none}");
        }
    }
}
