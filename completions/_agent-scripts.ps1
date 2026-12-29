
using namespace System.Management.Automation
using namespace System.Management.Automation.Language

Register-ArgumentCompleter -Native -CommandName 'agent-scripts' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $commandElements = $commandAst.CommandElements
    $command = @(
        'agent-scripts'
        for ($i = 1; $i -lt $commandElements.Count; $i++) {
            $element = $commandElements[$i]
            if ($element -isnot [StringConstantExpressionAst] -or
                $element.StringConstantType -ne [StringConstantType]::BareWord -or
                $element.Value.StartsWith('-') -or
                $element.Value -eq $wordToComplete) {
                break
        }
        $element.Value
    }) -join ';'

    $completions = @(switch ($command) {
        'agent-scripts' {
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('-V', '-V ', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('--version', '--version', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('run', 'run', [CompletionResultType]::ParameterValue, 'Run a script with its harness in print mode')
            [CompletionResult]::new('show', 'show', [CompletionResultType]::ParameterValue, 'Print what `run` would do, and do nothing of it')
            [CompletionResult]::new('new', 'new', [CompletionResultType]::ParameterValue, 'Write a new script from a template')
            [CompletionResult]::new('validate', 'validate', [CompletionResultType]::ParameterValue, 'Check a script file; exit code 2 with the reasons when it is invalid')
            [CompletionResult]::new('list', 'list', [CompletionResultType]::ParameterValue, 'List the project and user scripts')
            [CompletionResult]::new('completions', 'completions', [CompletionResultType]::ParameterValue, 'Print the completion script of a shell')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'agent-scripts;run' {
            [CompletionResult]::new('--dir', '--dir', [CompletionResultType]::ParameterName, 'The working directory of the run [default: the current directory]')
            [CompletionResult]::new('--input', '--input', [CompletionResultType]::ParameterName, 'A value of a declared input; may be given more than once')
            [CompletionResult]::new('--file', '--file', [CompletionResultType]::ParameterName, 'The value of {file}')
            [CompletionResult]::new('--selection', '--selection', [CompletionResultType]::ParameterName, 'The value of {selection}')
            [CompletionResult]::new('--selection-file', '--selection-file', [CompletionResultType]::ParameterName, 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for')
            [CompletionResult]::new('--expect-sha256', '--expect-sha256', [CompletionResultType]::ParameterName, 'Refuse the script unless the SHA-256 of its content is this hex value')
            [CompletionResult]::new('--no-input', '--no-input', [CompletionResultType]::ParameterName, 'Never ask for a missing input')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Print the result record as JSON instead of the text')
            [CompletionResult]::new('--no-events', '--no-events', [CompletionResultType]::ParameterName, 'Write no agent-events run')
            [CompletionResult]::new('--triggered', '--triggered', [CompletionResultType]::ParameterName, 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'agent-scripts;show' {
            [CompletionResult]::new('--dir', '--dir', [CompletionResultType]::ParameterName, 'The working directory of the run [default: the current directory]')
            [CompletionResult]::new('--input', '--input', [CompletionResultType]::ParameterName, 'A value of a declared input; may be given more than once')
            [CompletionResult]::new('--file', '--file', [CompletionResultType]::ParameterName, 'The value of {file}')
            [CompletionResult]::new('--selection', '--selection', [CompletionResultType]::ParameterName, 'The value of {selection}')
            [CompletionResult]::new('--selection-file', '--selection-file', [CompletionResultType]::ParameterName, 'A file whose content is the value of {selection}; `-` reads it from stdin, and then no input is asked for')
            [CompletionResult]::new('--expect-sha256', '--expect-sha256', [CompletionResultType]::ParameterName, 'Refuse the script unless the SHA-256 of its content is this hex value')
            [CompletionResult]::new('--no-input', '--no-input', [CompletionResultType]::ParameterName, 'Never ask for a missing input')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Print the result record as JSON instead of the text')
            [CompletionResult]::new('--no-events', '--no-events', [CompletionResultType]::ParameterName, 'Write no agent-events run')
            [CompletionResult]::new('--triggered', '--triggered', [CompletionResultType]::ParameterName, 'Run with the limits of a run nobody watches (a schedule): only the file tools of the script, inside the directory of the run, without any settings of the user or the repository. The run is an error when it needs a decision or a tool call is denied')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'agent-scripts;new' {
            [CompletionResult]::new('--harness', '--harness', [CompletionResultType]::ParameterName, 'The harness of the script')
            [CompletionResult]::new('--user', '--user', [CompletionResultType]::ParameterName, 'Write it to the user scripts directory instead')
            [CompletionResult]::new('--force', '--force', [CompletionResultType]::ParameterName, 'Overwrite an existing file')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'agent-scripts;validate' {
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'agent-scripts;list' {
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'agent-scripts;completions' {
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'agent-scripts;help' {
            [CompletionResult]::new('run', 'run', [CompletionResultType]::ParameterValue, 'Run a script with its harness in print mode')
            [CompletionResult]::new('show', 'show', [CompletionResultType]::ParameterValue, 'Print what `run` would do, and do nothing of it')
            [CompletionResult]::new('new', 'new', [CompletionResultType]::ParameterValue, 'Write a new script from a template')
            [CompletionResult]::new('validate', 'validate', [CompletionResultType]::ParameterValue, 'Check a script file; exit code 2 with the reasons when it is invalid')
            [CompletionResult]::new('list', 'list', [CompletionResultType]::ParameterValue, 'List the project and user scripts')
            [CompletionResult]::new('completions', 'completions', [CompletionResultType]::ParameterValue, 'Print the completion script of a shell')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'agent-scripts;help;run' {
            break
        }
        'agent-scripts;help;show' {
            break
        }
        'agent-scripts;help;new' {
            break
        }
        'agent-scripts;help;validate' {
            break
        }
        'agent-scripts;help;list' {
            break
        }
        'agent-scripts;help;completions' {
            break
        }
        'agent-scripts;help;help' {
            break
        }
    })

    $completions.Where{ $_.CompletionText -like "$wordToComplete*" } |
        Sort-Object -Property ListItemText
}
