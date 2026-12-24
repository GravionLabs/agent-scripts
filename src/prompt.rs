//! Asking for the inputs a run is missing. The runner decides what to ask and what an answer means;
//! a [`Prompter`] only shows the question and reads the line, so no terminal is needed to test it.

use std::collections::BTreeMap;
use std::io;

use crate::format::{Input, Script};

/// Somebody who answers the questions of a run.
pub trait Prompter {
    /// Shows `question` and returns the line typed, without its line break; `None` at the end of the
    /// input.
    fn ask(&mut self, question: &str) -> io::Result<Option<String>>;
}

/// `name (description) [default]: `. The texts come from a file that may be of a repository: they
/// stay on one line and carry no terminal escapes.
fn question(name: &str, input: &Input) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };
    let mut question = clean(name);
    if let Some(description) = &input.description {
        question.push_str(&format!(" ({})", clean(description)));
    }
    if let Some(default) = &input.default {
        question.push_str(&format!(" [{}]", clean(default)));
    }
    question.push_str(": ");
    question
}

/// Asks for each required input of `script` that `values` lacks, in the order of the script. An
/// empty answer leaves the input to its default, or asks again when it has none. The error says why
/// there is no answer.
pub(crate) fn fill(
    script: &Script,
    values: &mut BTreeMap<String, String>,
    prompter: &mut dyn Prompter,
) -> Result<(), String> {
    for name in &script.input_order {
        let Some(input) = script.inputs.get(name) else {
            continue;
        };
        if !input.required || values.contains_key(name) {
            continue;
        }
        let question = question(name, input);
        loop {
            match prompter.ask(&question) {
                Ok(Some(answer)) if !answer.is_empty() => {
                    values.insert(name.clone(), answer);
                }
                Ok(Some(_)) if input.default.is_none() => continue,
                Ok(Some(_)) => {}
                Ok(None) => return Err(format!("cancelled at the prompt for the input {name:?}")),
                Err(e) => return Err(format!("cannot ask for the input {name:?}: {e}")),
            }
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Gives the answers in turn, then the end of the input.
    #[derive(Default)]
    struct Fake {
        answers: Vec<io::Result<Option<String>>>,
        asked: Vec<String>,
    }

    impl Fake {
        fn new(answers: &[&str]) -> Fake {
            Fake {
                answers: answers.iter().map(|a| Ok(Some(a.to_string()))).collect(),
                asked: Vec::new(),
            }
        }
    }

    impl Prompter for Fake {
        fn ask(&mut self, question: &str) -> io::Result<Option<String>> {
            self.asked.push(question.to_owned());
            if self.answers.is_empty() {
                return Ok(None);
            }
            self.answers.remove(0)
        }
    }

    fn script(front: &str) -> Script {
        let text = format!("---\n{front}\n---\np\n");
        crate::format::parse(Path::new("s.md"), &text).expect("a valid script")
    }

    fn values(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn asks_for_the_missing_required_inputs_in_the_order_of_the_script() {
        let script = script(
            "inputs:\n  zeta: { description: The last letter }\n  given: {}\n  optional: { required: false }\n  defaulted: { default: d }\n  alpha: { required: true, default: a }",
        );
        let mut fake = Fake::new(&["z", "typed"]);
        let mut got = values(&[("given", "g")]);
        fill(&script, &mut got, &mut fake).unwrap();
        assert_eq!(fake.asked, ["zeta (The last letter): ", "alpha [a]: "]);
        assert_eq!(
            got,
            values(&[("given", "g"), ("zeta", "z"), ("alpha", "typed")])
        );
    }

    #[test]
    fn an_empty_answer_takes_the_default_or_asks_again() {
        let script = script("inputs:\n  a: { required: true, default: d }\n  b: {}");
        let mut fake = Fake::new(&["", "", "", "x"]);
        let mut got = BTreeMap::new();
        fill(&script, &mut got, &mut fake).unwrap();
        assert_eq!(fake.asked, ["a [d]: ", "b: ", "b: ", "b: "]);
        // `a` has no value, so the expansion uses its default
        assert_eq!(got, values(&[("b", "x")]));
    }

    #[test]
    fn the_end_of_the_input_or_a_failed_read_stops_asking() {
        let script = script("inputs:\n  a: {}\n  b: {}");
        let mut fake = Fake::new(&[]);
        let reason = fill(&script, &mut BTreeMap::new(), &mut fake).unwrap_err();
        assert_eq!(reason, "cancelled at the prompt for the input \"a\"");
        assert_eq!(fake.asked.len(), 1);

        let mut fake = Fake::default();
        fake.answers.push(Err(io::Error::other("broken")));
        let reason = fill(&script, &mut BTreeMap::new(), &mut fake).unwrap_err();
        assert_eq!(reason, "cannot ask for the input \"a\": broken");
    }

    #[test]
    fn a_question_carries_no_terminal_escapes() {
        let script = script(
            "inputs:\n  a: { description: \"x\\e[31m\\ny\", default: \"\\a\", required: true }",
        );
        let mut fake = Fake::new(&[""]);
        fill(&script, &mut BTreeMap::new(), &mut fake).unwrap();
        assert_eq!(fake.asked, ["a (x [31m y) [ ]: "]);
    }

    #[test]
    fn a_workflow_is_asked_in_the_order_of_its_file() {
        let text = "---\nengine: claude\non:\n  workflow_dispatch:\n    inputs:\n      zeta: { required: true }\n      alpha: { required: true }\n---\np\n";
        let script = crate::gh_aw::parse(Path::new("w.md"), text).expect("a valid workflow");
        let mut fake = Fake::new(&["1", "2"]);
        fill(&script, &mut BTreeMap::new(), &mut fake).unwrap();
        assert_eq!(fake.asked, ["zeta: ", "alpha: "]);
    }
}
