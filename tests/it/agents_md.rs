//! The size of the text for coding agents: every `AGENTS.md`. There are no reference files:
//! `docs/agents-md-refs/` must not exist. CI runs this with the other tests.
//! The test of the repository only reads it.

use std::fs;
use std::path::Path;

use tempfile::TempDir;

/// The most characters of the `AGENTS.md` of the root.
const ROOT_BUDGET: usize = 8000;
/// The most characters of the `AGENTS.md` of a folder.
const NESTED_BUDGET: usize = 2000;
const REFS: &str = "docs/agents-md-refs";
/// Directories that hold no instruction of this repository: other worktrees, skills, packages,
/// build output and the files that tests read.
const SKIPPED: &[&str] = &[
    ".git",
    ".worktrees",
    ".claude",
    ".agents",
    "node_modules",
    "target",
    "fixtures",
];

/// The `AGENTS.md` files below `dir`, as paths below `root` with `/`.
fn agents_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).expect("a readable directory") {
        let entry = entry.expect("a directory entry");
        let path = entry.path();
        if entry.file_type().expect("a file type").is_dir() {
            if !SKIPPED.iter().any(|name| entry.file_name() == *name) {
                agents_files(root, &path, out);
            }
        } else if entry.file_name() == "AGENTS.md" {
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

/// What is wrong with the files for agents below `root`, each with what to do.
fn problems(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    agents_files(root, root, &mut files);
    files.sort();

    let mut out = Vec::new();
    for file in &files {
        let budget = if file == "AGENTS.md" {
            ROOT_BUDGET
        } else {
            NESTED_BUDGET
        };
        // with `\n` line ends, so that a checkout with `\r\n` counts the same
        let text = fs::read_to_string(root.join(file)).expect("a UTF-8 file");
        let characters = text.replace("\r\n", "\n").chars().count();
        if characters > budget {
            out.push(format!(
                "{file}: {characters} characters, the limit is {budget}: remove what the code or a check already says"
            ));
        }
    }
    if root.join(REFS).exists() {
        out.push(format!(
            "{REFS}: reference files are not kept: delete the folder, a rule that must stay goes into the AGENTS.md \
             of the folder it holds for"
        ));
    }
    out
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
    fs::write(path, text).expect("the file");
}

#[test]
fn the_files_for_agents_of_the_repository_are_small_and_without_reference_files() {
    let found = problems(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}

#[test]
fn a_file_over_the_limit_fails() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    // characters, not bytes, and a `\r\n` is one of them
    let full = format!("{}\r\n", "ä".repeat(ROOT_BUDGET - 1));
    let nested = format!("{}\r\n", "ä".repeat(NESTED_BUDGET - 1));
    let over = "a".repeat(ROOT_BUDGET + 1);
    write(root, "AGENTS.md", &full);
    write(root, "sub/AGENTS.md", &nested);
    write(root, "target/AGENTS.md", &over);
    write(root, "tests/fixtures/x/AGENTS.md", &over);
    write(root, "docs/long.md", &over);
    assert_eq!(problems(root), Vec::<String>::new());

    write(root, "AGENTS.md", &over);
    write(root, "sub/AGENTS.md", &"a".repeat(NESTED_BUDGET + 1));
    let found = problems(root);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("AGENTS.md: 8001 characters, the limit is 8000"),
        "{found:?}"
    );
    assert!(found[0].contains("remove what the code or a check already says"));
    assert!(
        found[1].starts_with("sub/AGENTS.md: 2001 characters, the limit is 2000"),
        "{found:?}"
    );
}

#[test]
fn the_folder_of_reference_files_fails() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    write(root, "AGENTS.md", "a rule");
    assert_eq!(problems(root), Vec::<String>::new());

    write(root, &format!("{REFS}/a.md"), "a rule");
    let found = problems(root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("docs/agents-md-refs: reference files are not kept"));
    assert!(found[0].contains("delete the folder"));
}
