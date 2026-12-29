//! Missing inputs and `{selection}` from stdin, with the fake harness. The terminal tests give the
//! binary a pseudo terminal of their own.

use std::io::{self, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use agent_scripts::prompt::Prompter;
use agent_scripts::run::{self, Host, Request, Status};

use crate::run::{Setup, text};

/// Two required inputs, declared against the order of the alphabet.
const FRONT: &str = "inputs:\n  zeta: { description: The last letter }\n  alpha: { required: true, default: first }";

fn piped(s: &Setup, args: &[&str], stdin: &[u8]) -> std::process::Output {
    let script = s.path("scripts/s.md");
    let mut child = s
        .command(script.to_str().unwrap(), args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the agent-scripts binary starts");
    // the binary may end without reading all of it
    let _ = child.stdin.take().unwrap().write_all(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn the_selection_is_read_from_stdin_up_to_its_end() {
    let s = Setup::new();
    s.script("", "<{selection}>");
    let out = piped(&s, &["--selection-file", "-"], b"two\nlines\n");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(s.argv().pop().unwrap(), "<two\nlines\n>");
}

#[test]
fn a_selection_from_stdin_over_the_prompt_limit_is_refused() {
    let s = Setup::new();
    s.script("", "{selection}");
    let out = piped(&s, &["--selection-file", "-"], &vec![b'a'; 256 * 1024 + 1]);
    assert_eq!(out.status.code(), Some(6), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("over 256 KiB"));
    assert!(!s.started());
}

#[test]
fn a_selection_from_stdin_that_is_no_text_is_a_usage_error() {
    let s = Setup::new();
    s.script("", "{selection}");
    let out = piped(&s, &["--selection-file", "-"], &[0xff, 0xfe]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("standard input"));
    assert!(!s.started());
}

#[test]
fn without_a_terminal_a_missing_input_is_a_usage_error() {
    let s = Setup::new();
    s.script(FRONT, "{zeta} {alpha}");
    for args in [&[][..], &["--no-input"]] {
        let out = piped(&s, args, b"answer\n");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("missing required input \"zeta\""),
            "{stderr}"
        );
        assert!(!stderr.contains("The last letter"), "{stderr}");
    }
    assert!(!s.started());
}

struct Answers<'a> {
    answers: Vec<&'static str>,
    asked: Vec<String>,
    cancel: Option<&'a AtomicBool>,
}

impl Prompter for Answers<'_> {
    fn ask(&mut self, question: &str) -> io::Result<Option<String>> {
        self.asked.push(question.to_owned());
        if let Some(cancel) = self.cancel {
            cancel.store(true, Ordering::SeqCst);
        }
        Ok((!self.answers.is_empty()).then(|| self.answers.remove(0).to_owned()))
    }
}

fn prompted(
    s: &Setup,
    triggered: bool,
    answers: &mut Answers,
    cancel: &AtomicBool,
) -> run::Outcome {
    let request = Request {
        script: s.path("scripts/s.md").to_str().unwrap().to_owned(),
        dir: s.path("work"),
        triggered,
        ..Request::default()
    };
    let host = Host {
        config_file: Some(s.path("config/config.json")),
        state_dir: Some(s.path("state")),
        ..Host::default()
    };
    run::run_prompting(&request, &host, cancel, answers)
}

fn answers(answers: &[&'static str]) -> Answers<'static> {
    Answers {
        answers: answers.to_vec(),
        asked: Vec::new(),
        cancel: None,
    }
}

#[test]
fn a_host_that_prompts_runs_with_the_answers() {
    let s = Setup::new();
    s.script(FRONT, "{zeta} {alpha}");
    let mut given = answers(&["z", ""]);
    let outcome = prompted(&s, false, &mut given, &AtomicBool::new(false));
    assert_eq!(outcome.record.status, Status::Ok, "{:?}", outcome.reason);
    assert_eq!(given.asked, ["zeta (The last letter): ", "alpha [first]: "]);
}

#[test]
fn the_end_of_the_answers_and_a_cancel_start_no_harness() {
    let s = Setup::new();
    s.script(FRONT, "{zeta} {alpha}");
    let outcome = prompted(&s, false, &mut answers(&[]), &AtomicBool::new(false));
    assert_eq!(outcome.record.status, Status::Refused);
    assert!(outcome.usage);

    let cancel = AtomicBool::new(false);
    let mut given = answers(&[]);
    given.cancel = Some(&cancel);
    let outcome = prompted(&s, false, &mut given, &cancel);
    assert_eq!(outcome.record.status, Status::Cancelled);
    assert!(!s.started());
}

#[test]
fn a_triggered_run_never_asks() {
    let s = Setup::new();
    s.script(FRONT, "{zeta} {alpha}");
    let mut given = answers(&["z", "a"]);
    let outcome = prompted(&s, true, &mut given, &AtomicBool::new(false));
    assert_eq!(outcome.record.status, Status::Refused);
    assert!(given.asked.is_empty());
}

/// The binary on a pseudo terminal.
#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::process::{Child, Output};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;

    /// The two ends of a new pseudo terminal: ours and that of the child.
    // there is no pseudo terminal in std
    #[allow(unsafe_code)]
    fn openpty() -> (File, File) {
        let (mut ours, mut theirs) = (0, 0);
        // SAFETY: openpty writes two descriptors into the given integers; the null pointers ask for
        // the default name, settings and size. Each new descriptor gets one owner.
        unsafe {
            let done = libc::openpty(
                &mut ours,
                &mut theirs,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            assert_eq!(done, 0, "openpty: {}", io::Error::last_os_error());
            let (ours, theirs) = (File::from_raw_fd(ours), File::from_raw_fd(theirs));
            // the processes of other tests must not hold the terminal open
            for end in [&ours, &theirs] {
                assert_eq!(
                    libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC),
                    0
                );
            }
            (ours, theirs)
        }
    }

    struct Terminal {
        child: Child,
        keys: File,
        screen: Arc<Mutex<Vec<u8>>>,
    }

    impl Terminal {
        /// `run` of the script of `s` with stdin and stderr on a new terminal.
        fn start(s: &Setup, args: &[&str]) -> Terminal {
            let (ours, theirs) = openpty();
            let script = s.path("scripts/s.md");
            let child = s
                .command(script.to_str().unwrap(), args)
                .stdin(theirs.try_clone().unwrap())
                .stderr(theirs)
                .stdout(Stdio::piped())
                .spawn()
                .expect("the agent-scripts binary starts");
            let screen = Arc::new(Mutex::new(Vec::new()));
            let (mut shown, read) = (ours.try_clone().unwrap(), screen.clone());
            std::thread::spawn(move || {
                let mut buffer = [0; 1024];
                // ends with an error or nothing once the child has closed its end
                while let Ok(n @ 1..) = shown.read(&mut buffer) {
                    read.lock().unwrap().extend_from_slice(&buffer[..n]);
                }
            });
            Terminal {
                child,
                keys: ours,
                screen,
            }
        }

        fn shown(&self) -> String {
            text(&self.screen.lock().unwrap())
        }

        /// Waits until the terminal shows `what` for the `times`th time.
        fn expect(&self, what: &str, times: usize) {
            let started = Instant::now();
            while self.shown().matches(what).count() < times {
                assert!(
                    started.elapsed() < Duration::from_secs(20),
                    "{what:?} not in {:?}",
                    self.shown()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn types(&mut self, keys: &str) {
            self.keys.write_all(keys.as_bytes()).unwrap();
        }

        fn end(mut self) -> Output {
            let started = Instant::now();
            while self.child.try_wait().unwrap().is_none() {
                if started.elapsed() > Duration::from_secs(20) {
                    let _ = self.child.kill();
                    panic!("still running: {:?}", self.shown());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            self.child.wait_with_output().unwrap()
        }
    }

    #[test]
    fn asks_in_the_order_of_the_script_and_again_without_a_default() {
        let s = Setup::new();
        s.script(FRONT, "{zeta} {alpha}");
        let mut terminal = Terminal::start(&s, &[]);
        terminal.expect("zeta (The last letter): ", 1);
        assert!(!terminal.shown().contains("alpha"));
        terminal.types("\n");
        terminal.expect("zeta (The last letter): ", 2);
        terminal.types("two words\n");
        terminal.expect("alpha [first]: ", 1);
        terminal.types("\n");
        let out = terminal.end();
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(s.argv().pop().unwrap(), "two words first");
    }

    #[test]
    fn ctrl_d_cancels_with_exit_2() {
        let s = Setup::new();
        s.script(FRONT, "{zeta} {alpha}");
        let mut terminal = Terminal::start(&s, &[]);
        terminal.expect("zeta (The last letter): ", 1);
        terminal.types("\u{4}");
        terminal.expect("cancelled at the prompt", 1);
        assert_eq!(terminal.end().status.code(), Some(2));
        assert!(!s.started());
    }

    #[test]
    fn a_signal_ends_a_waiting_question() {
        let s = Setup::new();
        s.script(FRONT, "{zeta} {alpha}");
        let terminal = Terminal::start(&s, &[]);
        terminal.expect("zeta (The last letter): ", 1);
        // the signal and process calls have no safe form in std
        #[allow(unsafe_code)]
        // SAFETY: kill sends a signal to our own child.
        unsafe {
            libc::kill(terminal.child.id() as libc::pid_t, libc::SIGINT)
        };
        assert_eq!(terminal.end().status.code(), Some(130));
        assert!(!s.started());
    }

    #[test]
    fn no_input_and_a_selection_from_stdin_never_ask() {
        for args in [&["--no-input"][..], &["--selection-file", "-"]] {
            let s = Setup::new();
            s.script(FRONT, "{zeta} {alpha}");
            let mut terminal = Terminal::start(&s, args);
            // ends the selection, where one is read
            terminal.types("\u{4}");
            terminal.expect("missing required input", 1);
            assert!(!terminal.shown().contains("The last letter"));
            assert_eq!(terminal.end().status.code(), Some(2), "{args:?}");
        }
    }
}
