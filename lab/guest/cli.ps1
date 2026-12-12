# Command-line scenario (scenario key cli, docs/cli.md, roadmap 3r), dot-sourced by run.ps1 right after the s1 snapshot. Keep this file ASCII-only.
# The whole flow through the shipped uni.exe in the elevated guest (the elevated-console route: the protected store, no helper): prepare -> uninstall --seen --quiet (s2) ->
# review --out (s3) -> a second review (a rescan) and apply with the FIRST token, which must exit 2 and change nothing (s3b) -> review --out -> apply --seen (s4) ->
# history --out -> restore --seen (s5). Stdin is an empty file, so no command can be a console and every acting command needs its token. Judged by analyzer rule 42.
# shortcut: the --elevate route (run_elevated from a non-elevated uni.exe) is not run here: the guest token is elevated, so start_mode answers "elevated"; it is the
# owner's manual check (docs/manual-checks.md).

function Invoke-CliScenario {
    $uni = "$bin\uni.exe"
    $empty = "$out\empty-stdin.txt"
    Set-Content $empty '' -Encoding ascii
    function Uni([string]$file, [string[]]$argv) {
        $argv = @($argv | ForEach-Object { if ($_ -match ' ' -and $_ -notmatch '^"') { "`"$_`"" } else { $_ } })
        $proc = Start-Process $uni -ArgumentList $argv -NoNewWindow -PassThru -RedirectStandardInput $empty -RedirectStandardOutput "$out\$file" -RedirectStandardError "$out\$file.err"
        $code = Wait-Exit $proc 15 "uni $($argv -join ' ')"
        $done.exitCodes[$file] = $code
        Step "uni $($argv -join ' ') -> $code"
        return $code
    }
    $null = Lab 'apps.json' @('list')
    $app = @((Read-Json 'apps.json') | Where-Object { $_.displayName -eq $sc.target })
    if ($app.Count -ne 1) { throw "expected one program named '$($sc.target)', found $($app.Count)" }
    if ((Uni 'cli-prepare.json' @('prepare', $app[0].id, '--out', "$out\cli-list.json", '--json')) -ne 0) { throw 'uni prepare failed' }
    if ((Uni 'cli-uninstall.json' @('uninstall', $app[0].id, '--seen', "$out\cli-list.json", '--quiet', '--json')) -ne 0) { throw 'uni uninstall failed' }
    Save-Inventory $out 's2' $T; Step 's2'
    $op = (Read-Json 'cli-uninstall.json').items[0].opId
    if (-not $op) { throw 'the batch record has no operation' }
    if ((Uni 'cli-review1.json' @('review', $op, '--out', "$out\cli-plan1.json", '--json')) -ne 0) { throw 'uni review failed' }
    Save-Inventory $out 's3' $T; Step 's3'
    if ((Uni 'cli-review2.json' @('review', $op, '--out', "$out\cli-plan2.json", '--json')) -ne 0) { throw 'second uni review failed' }
    # the token of the first showing is stale now: exit 2, nothing moves
    $null = Uni 'cli-stale.json' @('apply', $op, '--seen', "$out\cli-plan1.json", '--json')
    Save-Inventory $out 's3b' $T; Step 's3b'
    if ((Uni 'cli-review3.json' @('review', $op, '--out', "$out\cli-plan3.json", '--json')) -ne 0) { throw 'third uni review failed' }
    if ((Uni 'cli-apply.json' @('apply', $op, '--seen', "$out\cli-plan3.json", '--json')) -ne 0) { throw 'uni apply failed' }
    Save-Inventory $out 's4' $T; Step 's4'
    if ((Uni 'cli-history.json' @('history', $op, '--out', "$out\cli-op.json")) -ne 0) { throw 'uni history failed' }
    if ((Uni 'cli-restore.json' @('restore', $op, '--seen', "$out\cli-op.json", '--json')) -ne 0) { throw 'uni restore failed' }
    Save-Inventory $out 's5' $T; Step 's5'
    $null = Lab 'op-final.json' @('show', $op)
}
