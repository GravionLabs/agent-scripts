# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_agent_scripts_global_optspecs
    string join \n h/help V/version
end

function __fish_agent_scripts_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_agent_scripts_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_agent_scripts_using_subcommand
    set -l cmd (__fish_agent_scripts_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -s h -l help -d 'Print help'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -s V -l version -d 'Print version'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "run" -d 'Run a script with its harness in print mode'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "show" -d 'Print what `run` would do, and do nothing of it'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "new" -d 'Write a new script from a template'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "validate" -d 'Check a script file; exit code 2 with the reasons when it is invalid'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "list" -d 'List the project and user scripts'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "completions" -d 'Print the completion script of a shell'
complete -c agent-scripts -n "__fish_agent_scripts_needs_command" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l dir -d 'The working directory of the run [default: the current directory]' -r -F
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l input -d 'A value of a declared input; may be given more than once' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l file -d 'The value of {file}' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l selection -d 'The value of {selection}' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l selection-file -d 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for' -r -F
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l expect-sha256 -d 'Refuse the script unless the SHA-256 of its content is this hex value' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l no-input -d 'Never ask for a missing input'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l json -d 'Print the result record as JSON instead of the text'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l no-events -d 'Write no agent-events run'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -l triggered -d 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand run" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l dir -d 'The working directory of the run [default: the current directory]' -r -F
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l input -d 'A value of a declared input; may be given more than once' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l file -d 'The value of {file}' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l selection -d 'The value of {selection}' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l selection-file -d 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for' -r -F
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l expect-sha256 -d 'Refuse the script unless the SHA-256 of its content is this hex value' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l no-input -d 'Never ask for a missing input'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l json -d 'Print the result record as JSON instead of the text'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l no-events -d 'Write no agent-events run'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -l triggered -d 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand show" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand new" -l harness -d 'The harness of the script' -r
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand new" -l user -d 'Write it to the user scripts directory instead'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand new" -l force -d 'Overwrite an existing file'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand new" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand validate" -s h -l help -d 'Print help'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand list" -s h -l help -d 'Print help'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand completions" -s h -l help -d 'Print help'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "run" -d 'Run a script with its harness in print mode'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "show" -d 'Print what `run` would do, and do nothing of it'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "new" -d 'Write a new script from a template'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "validate" -d 'Check a script file; exit code 2 with the reasons when it is invalid'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "list" -d 'List the project and user scripts'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "completions" -d 'Print the completion script of a shell'
complete -c agent-scripts -n "__fish_agent_scripts_using_subcommand help; and not __fish_seen_subcommand_from run show new validate list completions help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
