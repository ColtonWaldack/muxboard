# muxboard shell integration for PowerShell: tells muxboard the current folder at every prompt,
# and the command in progress. It runs after the user's profile and wraps the prompt found there.
if ($null -eq $global:MuxboardState) {
    $global:MuxboardState = @{
        Prompt   = $function:prompt
        ReadLine = $function:PSConsoleHostReadLine
        Running  = $false
    }
    # muxboard's own checks type into real shells, and none of that belongs in anyone's history.
    if ($env:MUXBOARD_CHECKS) {
        Set-PSReadLineOption -HistorySaveStyle SaveNothing
        try { Set-PSReadLineOption -PredictionSource None } catch {}
    }

    function global:prompt {
        # These two have to be read before anything else runs.
        $ok = $?
        $code = $global:LASTEXITCODE
        $start = "$([char]27)]"
        $end = "$([char]27)\"
        $marks = ''
        if ($global:MuxboardState.Running) {
            $status = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
            $marks += "${start}6973;done;$status$end"
            $global:MuxboardState.Running = $false
        }
        $folder = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath
        $marks += "${start}9;9;$($folder -replace '[\x00-\x1f]')$end"
        [Console]::Write($marks)
        $global:LASTEXITCODE = $code
        # The user's own prompt may show whether the last command worked, so put that back.
        if (-not $ok) { Write-Error 'failed' -ErrorAction Ignore }
        & $global:MuxboardState.Prompt
    }

    if ($global:MuxboardState.ReadLine) {
        function global:PSConsoleHostReadLine {
            $line = & $global:MuxboardState.ReadLine
            if ("$line".Trim()) {
                $global:MuxboardState.Running = $true
                [Console]::Write("$([char]27)]6973;run;$("$line" -replace '[\x00-\x1f]+', ' ')$([char]27)\")
            }
            $line
        }
    }
}
