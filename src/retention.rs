//! Which run files a writer deletes, by the retention rules of the `jsonl-file` binding of
//! agent-events. It reads no file and no clock: the writer (`events`) tells it what is in the
//! directory.

use std::cmp::Reverse;
use std::time::Duration;

/// The finished or abandoned runs that are kept of one repository.
const KEPT: usize = 100;
/// The time without a change after which a run without an end is abandoned.
const HOUR: Duration = Duration::from_secs(60 * 60);

/// The `origin` of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Origin {
    /// `None` for a run outside a repository.
    pub(crate) repo: Option<String>,
    pub(crate) host: Option<String>,
}

/// What the `run.started`, the other lines and the file of one run tell.
#[derive(Debug, Clone)]
pub(crate) struct Run {
    /// The run id.
    pub(crate) id: String,
    /// `None` for a run without `origin`, or without a readable `run.started`.
    pub(crate) origin: Option<Origin>,
    /// It has a `run.finished`.
    pub(crate) finished: bool,
    /// The `jsonl-file.pid` of the writer.
    pub(crate) pid: Option<u32>,
    /// The time since the file changed.
    pub(crate) age: Duration,
}

/// Whether a run with `origin` belongs to the writer of the repository `repo`; `None` is a writer
/// outside a repository. A run without `origin` belongs to no writer.
pub(crate) fn is_of(origin: Option<&Origin>, repo: Option<&str>) -> bool {
    origin.is_some_and(|origin| origin.repo.as_deref() == repo)
}

/// The runs a writer of `repo` on `host` deletes: of its finished or abandoned runs those beyond
/// [`KEPT`], the oldest first. `alive` says whether a process of this host is running.
pub(crate) fn beyond_limit<'a>(
    runs: &'a [Run],
    repo: Option<&str>,
    host: Option<&str>,
    alive: impl Fn(u32) -> bool,
) -> Vec<&'a Run> {
    let ended = |run: &Run| {
        // a process id says nothing on another host
        let here = host.is_some() && run.origin.as_ref().and_then(|o| o.host.as_deref()) == host;
        run.finished || run.age >= HOUR || (here && run.pid.is_some_and(|pid| !alive(pid)))
    };
    let mut own: Vec<&Run> = runs
        .iter()
        .filter(|run| is_of(run.origin.as_ref(), repo) && ended(run))
        .collect();
    own.sort_by_key(|run| (Reverse(run.age), &run.id));
    own.truncate(own.len().saturating_sub(KEPT));
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: Option<&str> = Some("o/r");
    const DAY: u64 = 24 * 60 * 60;

    fn run(id: &str, seconds: u64) -> Run {
        Run {
            id: id.into(),
            origin: Some(Origin {
                repo: REPO.map(Into::into),
                host: Some("box".into()),
            }),
            finished: true,
            pid: None,
            age: Duration::from_secs(seconds),
        }
    }

    /// `count` finished runs, younger than a day.
    fn recent(count: u64) -> Vec<Run> {
        (0..count).map(|n| run(&format!("r{n:03}"), n)).collect()
    }

    /// The ids chosen by a writer of `repo` on `box`, where only the process 1 is running.
    fn chosen<'a>(runs: &'a [Run], repo: Option<&str>) -> Vec<&'a str> {
        beyond_limit(runs, repo, Some("box"), |pid| pid == 1)
            .into_iter()
            .map(|run| run.id.as_str())
            .collect()
    }

    #[test]
    fn only_what_is_beyond_100_goes_the_oldest_first() {
        for count in [0, 1, 99, 100] {
            assert!(chosen(&recent(count), REPO).is_empty(), "{count}");
        }
        assert_eq!(chosen(&recent(101), REPO), ["r100"]);
        assert_eq!(chosen(&recent(103), REPO), ["r102", "r101", "r100"]);
    }

    /// The run `old`, older than the 100 others, after `change`: whether it is deleted.
    fn goes(change: impl FnOnce(&mut Run)) -> bool {
        let mut runs = recent(100);
        let mut old = run("old", DAY);
        change(&mut old);
        runs.push(old);
        chosen(&runs, REPO) == ["old"]
    }

    #[test]
    fn a_running_run_and_the_runs_of_others_stay() {
        assert!(goes(|_| {}));
        // running: not finished, changed within the hour, its process is there
        assert!(!goes(|r| {
            r.finished = false;
            r.age = Duration::from_secs(3599);
            r.pid = Some(1);
        }));
        for origin in [
            None,
            Some(Origin::default()),
            Some(Origin {
                repo: Some("o/other".into()),
                host: Some("box".into()),
            }),
        ] {
            assert!(!goes(|r| r.origin = origin));
        }
    }

    #[test]
    fn a_run_without_an_end_is_abandoned_by_each_rule_of_the_binding() {
        // the age in seconds; the 100 others are younger than 100
        let unfinished = |age: u64, pid: Option<u32>, host: Option<&str>| {
            goes(|r| {
                r.finished = false;
                r.age = Duration::from_secs(age);
                r.pid = pid;
                r.origin.as_mut().unwrap().host = host.map(Into::into);
            })
        };
        // one hour without a change, whatever the process
        assert!(unfinished(3600, Some(1), Some("box")));
        assert!(unfinished(3600, None, Some("box")));
        // the process of this host is gone
        assert!(unfinished(200, Some(2), Some("box")));
        assert!(!unfinished(200, Some(1), Some("box")));
        assert!(!unfinished(200, None, Some("box")));
        // on another host, or an unknown one, the age alone counts
        for host in [Some("elsewhere"), None] {
            assert!(!unfinished(200, Some(2), host), "{host:?}");
            assert!(unfinished(3600, Some(1), host), "{host:?}");
        }
    }

    #[test]
    fn a_writer_outside_a_repository_takes_the_runs_without_repo() {
        let mut runs = recent(101);
        for r in &mut runs {
            r.origin.as_mut().unwrap().repo = None;
        }
        runs.push(run("of-a-repository", DAY));
        let mut without_origin = run("without-origin", DAY);
        without_origin.origin = None;
        runs.push(without_origin);
        assert_eq!(chosen(&runs, None), ["r100"]);
    }
}
