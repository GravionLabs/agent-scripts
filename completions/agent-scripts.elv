
use builtin;
use str;

set edit:completion:arg-completer[agent-scripts] = {|@words|
    fn spaces {|n|
        builtin:repeat $n ' ' | str:join ''
    }
    fn cand {|text desc|
        edit:complex-candidate $text &display=$text' '(spaces (- 14 (wcswidth $text)))$desc
    }
    var command = 'agent-scripts'
    for word $words[1..-1] {
        if (str:has-prefix $word '-') {
            break
        }
        set command = $command';'$word
    }
    var completions = [
        &'agent-scripts'= {
            cand -h 'Print help'
            cand --help 'Print help'
            cand -V 'Print version'
            cand --version 'Print version'
            cand run 'Run a script with its harness in print mode'
            cand show 'Print what `run` would do, and do nothing of it'
            cand new 'Write a new script from a template'
            cand validate 'Check a script file; exit code 2 with the reasons when it is invalid'
            cand list 'List the project and user scripts'
            cand completions 'Print the completion script of a shell'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'agent-scripts;run'= {
            cand --dir 'The working directory of the run [default: the current directory]'
            cand --input 'A value of a declared input; may be given more than once'
            cand --file 'The value of {file}'
            cand --selection 'The value of {selection}'
            cand --selection-file 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for'
            cand --expect-sha256 'Refuse the script unless the SHA-256 of its content is this hex value'
            cand --no-input 'Never ask for a missing input'
            cand --json 'Print the result record as JSON instead of the text'
            cand --no-events 'Write no agent-events run'
            cand --triggered 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied'
            cand -h 'Print help (see more with ''--help'')'
            cand --help 'Print help (see more with ''--help'')'
        }
        &'agent-scripts;show'= {
            cand --dir 'The working directory of the run [default: the current directory]'
            cand --input 'A value of a declared input; may be given more than once'
            cand --file 'The value of {file}'
            cand --selection 'The value of {selection}'
            cand --selection-file 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for'
            cand --expect-sha256 'Refuse the script unless the SHA-256 of its content is this hex value'
            cand --no-input 'Never ask for a missing input'
            cand --json 'Print the result record as JSON instead of the text'
            cand --no-events 'Write no agent-events run'
            cand --triggered 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied'
            cand -h 'Print help (see more with ''--help'')'
            cand --help 'Print help (see more with ''--help'')'
        }
        &'agent-scripts;new'= {
            cand --harness 'The harness of the script'
            cand --user 'Write it to the user scripts directory instead'
            cand --force 'Overwrite an existing file'
            cand -h 'Print help (see more with ''--help'')'
            cand --help 'Print help (see more with ''--help'')'
        }
        &'agent-scripts;validate'= {
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'agent-scripts;list'= {
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'agent-scripts;completions'= {
            cand -h 'Print help'
            cand --help 'Print help'
        }
        &'agent-scripts;help'= {
            cand run 'Run a script with its harness in print mode'
            cand show 'Print what `run` would do, and do nothing of it'
            cand new 'Write a new script from a template'
            cand validate 'Check a script file; exit code 2 with the reasons when it is invalid'
            cand list 'List the project and user scripts'
            cand completions 'Print the completion script of a shell'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'agent-scripts;help;run'= {
        }
        &'agent-scripts;help;show'= {
        }
        &'agent-scripts;help;new'= {
        }
        &'agent-scripts;help;validate'= {
        }
        &'agent-scripts;help;list'= {
        }
        &'agent-scripts;help;completions'= {
        }
        &'agent-scripts;help;help'= {
        }
    ]
    $completions[$command]
}
