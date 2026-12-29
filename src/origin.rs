//! `origin` of `run.started` as the `jsonl-file` binding of agent-events says, from what git and the
//! system answered. It reads nothing itself.

use std::path::Path;

use serde_json::{Map, Value};

/// A longer value stays out: a line has at most 16384 bytes.
const MAX_VALUE: usize = 4096;

/// What git and the system answered; `None` for what they could not tell.
#[derive(Debug, Default)]
pub(crate) struct Found<'a> {
    /// The URL of the remote `origin`.
    pub(crate) remote: Option<&'a str>,
    /// `<git-common-dir>`, absolute; `None` outside a repository.
    pub(crate) common_dir: Option<&'a str>,
    /// The checked out branch.
    pub(crate) branch: Option<&'a str>,
    /// The top of the worktree.
    pub(crate) worktree: Option<&'a str>,
    /// The host name of the machine.
    pub(crate) host: Option<&'a str>,
}

/// The object `origin`: a value that does not exist is left out, never empty.
pub(crate) fn origin(found: &Found) -> Map<String, Value> {
    let repo = found.common_dir.map(|common| {
        found
            .remote
            .and_then(named)
            .unwrap_or_else(|| directory_of(common))
    });
    [
        ("repo", repo.as_deref()),
        ("branch", found.branch),
        ("worktree", found.worktree),
        ("host", found.host),
    ]
    .into_iter()
    .filter_map(|(key, value)| {
        let value = value.filter(|v| !v.is_empty() && v.len() <= MAX_VALUE)?;
        Some((key.to_owned(), Value::from(value)))
    })
    .collect()
}

/// The absolute path of the repository: the directory that holds `common` when that is named `.git`.
fn directory_of(common: &str) -> String {
    let path = Path::new(common);
    let holder = path
        .parent()
        .filter(|_| path.file_name().is_some_and(|name| name == ".git"))
        .and_then(Path::to_str);
    holder.unwrap_or(common).to_owned()
}

/// `owner/repo` of the URL of a remote; `None` when it names no host, or no path. A user name,
/// password or token of the URL is never part of it: a path that could hold one is `None`.
fn named(url: &str) -> Option<String> {
    let path = if let Some((scheme, rest)) = url.split_once("://") {
        // `<helper>::<address>` is an address of a remote helper, which may be anything
        if scheme.eq_ignore_ascii_case("file") || scheme.contains(':') {
            return None;
        }
        // an `@` after the first `/` may end a password that holds a `/`, also behind a `?` or `#`
        if rest
            .split_once('/')
            .is_some_and(|(_, tail)| tail.contains('@'))
        {
            return None;
        }
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next().unwrap_or_default();
        if host.is_empty() {
            return None;
        }
        path
    } else {
        // the short form of scp, `[user@]host:path`, has no slash before its colon
        let start = url.find("@[").map_or(0, |at| at + 1);
        let start = if url[start..].starts_with('[') {
            start + url[start..].find(']')?
        } else {
            0
        };
        let colon = start + url[start..].find(':')?;
        let (host, path) = (&url[..colon], &url[colon + 1..]);
        // one letter is a drive of Windows
        if host.len() < 2 || host.contains(['/', '\\']) || path.starts_with(':') {
            return None;
        }
        path
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    (!path.is_empty() && !path.contains('@')).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn repo(remote: Option<&str>) -> Value {
        let found = Found {
            remote,
            common_dir: Some("/home/u/code/tool/.git"),
            ..Found::default()
        };
        origin(&found)["repo"].clone()
    }

    #[test]
    fn a_remote_with_a_host_names_owner_and_repository() {
        for url in [
            "https://github.com/o/r",
            "https://github.com/o/r.git",
            "https://github.com/o/r.git/",
            "https://ghp_token@github.com/o/r.git",
            "https://user:pass@word@github.com:8443/o/r.git",
            "https://github.com/o/r.git?token=secret",
            "ssh://git@github.com/o/r.git",
            "ssh://git@[::1]:22/o/r",
            "git@github.com:o/r.git",
            "github.com:o/r",
            "git@github.com:/o/r",
            "git@[::1]:o/r.git",
        ] {
            assert_eq!(repo(Some(url)), "o/r", "{url}");
        }
        assert_eq!(repo(Some("https://gitlab.com/g/sub/r.git")), "g/sub/r");
    }

    #[test]
    fn a_remote_without_a_host_names_the_directory_of_the_repository() {
        for url in [
            None,
            Some(""),
            Some("/srv/git/r.git"),
            Some("../r.git"),
            Some("./a:b"),
            Some(r"C:\git\r"),
            Some("C:/git/r"),
            Some("file:///srv/git/r.git"),
            Some("file://server/srv/git/r.git"),
            Some("https:///o/r"),
            Some("https://github.com"),
            Some("https://github.com/.git"),
            Some("ext::sh -c run"),
            Some("hg::https://host/o/r"),
        ] {
            assert_eq!(repo(url), "/home/u/code/tool", "{url:?}");
        }
    }

    #[test]
    fn no_credential_of_a_badly_written_url_is_kept() {
        for url in [
            "https://user:pa/secret@github.com/o/r",
            "https://user:pa#secret@github.com/o/r",
            "https://user:pa?secret@github.com/o/r",
            "https://user:pa/sec#ret@github.com/o/r",
            "https://user:pa/sec?ret@github.com/o/r",
            "user:secret@github.com:o/r",
        ] {
            assert_eq!(repo(Some(url)), "/home/u/code/tool", "{url}");
        }
    }

    #[test]
    fn a_repository_that_is_not_named_git_is_its_own_directory() {
        let found = Found {
            common_dir: Some("/srv/git/r.git"),
            ..Found::default()
        };
        assert_eq!(
            Value::from(origin(&found)),
            json!({"repo": "/srv/git/r.git"})
        );
    }

    #[test]
    fn what_does_not_exist_is_left_out() {
        let found = Found {
            remote: Some("git@github.com:o/r"),
            branch: Some(""),
            worktree: None,
            host: Some("box"),
            common_dir: None,
        };
        assert_eq!(Value::from(origin(&found)), json!({"host": "box"}));
        let long = "a".repeat(MAX_VALUE + 1);
        let found = Found {
            branch: Some(&long),
            ..Found::default()
        };
        assert!(origin(&found).is_empty());
    }
}
