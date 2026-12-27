//! The size of the text for coding agents: every `AGENTS.md` and every reference file under
//! `docs/agents-md-refs/`, and that each reference file is named. CI runs this with the other tests.
//! The test of the repository only reads it.

use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

const BUDGET: usize = 8000;
const REFS: &str = "docs/agents-md-refs";
/// Directories that hold no file of this repository.
const SKIPPED: &[&str] = &[".git", ".worktrees", ".claude", "node_modules", "target"];

/// The Markdown files below `dir`, as paths below `root` with `/`.
fn markdown(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("a readable directory") {
        let entry = entry.expect("a directory entry");
        let path = entry.path();
        if entry.file_type().expect("a file type").is_dir() {
            if !SKIPPED.iter().any(|name| entry.file_name() == *name) {
                markdown(root, &path, out);
            }
        } else if path.extension().is_some_and(|x| x == "md") {
            let below: Vec<_> = path
                .strip_prefix(root)
                .expect("a path below the root")
                .iter()
                .map(|part| part.to_string_lossy())
                .collect();
            out.push(below.join("/"));
        }
    }
}

/// The text with `\n` line ends, so that a checkout with `\r\n` counts the same.
fn text(path: PathBuf) -> String {
    fs::read_to_string(path)
        .expect("a UTF-8 file")
        .replace("\r\n", "\n")
}

/// Whether `text` holds `path` as a whole path, not as the end of a longer one.
fn names(text: &str, path: &str) -> bool {
    text.match_indices(path).any(|(at, _)| {
        !text[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '/' | '-' | '_'))
    })
}

/// What is wrong with the files for agents below `root`, each with what to do.
fn problems(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    markdown(root, root, &mut files);
    files.sort();
    // the directory of each AGENTS.md ("" for the root) with its text
    let agents: Vec<(&str, String)> = files
        .iter()
        .filter_map(|file| {
            let dir = file.strip_suffix("AGENTS.md")?;
            (dir.is_empty() || dir.ends_with('/')).then(|| (dir, text(root.join(file))))
        })
        .collect();

    let mut out = Vec::new();
    for file in &files {
        let is_agents = file == "AGENTS.md" || file.ends_with("/AGENTS.md");
        let is_ref = file.starts_with(&format!("{REFS}/")) || file.contains(&format!("/{REFS}/"));
        if !is_agents && !is_ref {
            continue;
        }
        let characters = text(root.join(file)).chars().count();
        if characters > BUDGET {
            let remedy = if is_ref {
                "split it by topic or remove what the code already says".to_string()
            } else {
                format!("move what only some tasks need to {REFS}/<topic>.md")
            };
            out.push(format!(
                "{file}: {characters} characters, the limit is {BUDGET}: {remedy}"
            ));
        }
        let named = |(dir, text): &(&str, String)| {
            file.strip_prefix(dir).is_some_and(|path| names(text, path))
        };
        if is_ref && !agents.iter().any(named) {
            out.push(format!(
                "{file}: no AGENTS.md names it: add \"Before <task>, read `{file}`\" to AGENTS.md, or delete the file"
            ));
        }
    }
    out
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
    fs::write(path, text).expect("the file");
}

#[test]
fn the_files_for_agents_of_the_repository_are_small_and_named() {
    let found = problems(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}

#[test]
fn a_file_over_the_limit_fails() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    // characters, not bytes, and a `\r\n` is one of them
    let full = format!("{}\r\n", "ä".repeat(BUDGET - 1));
    let over = "a".repeat(BUDGET + 1);
    let named = format!("Before a task, read `{REFS}/a.md`.");
    write(root, "AGENTS.md", &full);
    write(root, "sub/AGENTS.md", &named);
    write(root, &format!("sub/{REFS}/a.md"), &full);
    write(root, "target/AGENTS.md", &over);
    write(root, "docs/long.md", &over);
    assert_eq!(problems(root), Vec::<String>::new());

    write(root, "AGENTS.md", &over);
    write(root, "sub/AGENTS.md", &format!("{named}{over}"));
    write(root, &format!("sub/{REFS}/a.md"), &over);
    let found = problems(root);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found[0].starts_with("AGENTS.md: 8001 characters"),
        "{found:?}"
    );
    assert!(found[0].contains("move what only some tasks need"));
    assert!(found[1].starts_with("sub/AGENTS.md: "), "{found:?}");
    assert!(found[2].starts_with("sub/docs/agents-md-refs/a.md: 8001"));
    assert!(found[2].contains("split it by topic"));
}

#[test]
fn a_reference_file_that_no_agents_md_names_fails() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let file = format!("{REFS}/a.md");
    write(root, &file, "a rule");
    // the file of another directory is not this one
    write(root, "AGENTS.md", &format!("read `sub/{file}`"));
    let found = problems(root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("docs/agents-md-refs/a.md: no AGENTS.md names it"));
    assert!(found[0].contains("or delete the file"));

    write(root, "AGENTS.md", &format!("Before a task, read `{file}`."));
    assert_eq!(problems(root), Vec::<String>::new());
}
