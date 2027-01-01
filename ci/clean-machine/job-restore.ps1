# The clean-machine workflow's second job (M7 T7.14, gates Q15 and Q21's bundle), on another fresh
# Windows: first the run bundle job 1 exported is checked with the verifier alone, before
# anything of Delego is installed; then Delego version N is installed, job 1's backup is
# restored into an empty data folder, and Q15's results are checked: the same runs, artifact
# and pending approval; every key and token listed for re-entry; and the task that was in its
# model call goes on, once its key is entered again, in a new model segment, because its opaque
# provider state was sealed with DPAPI on the other computer and does not open here.
#
# A rehearsal on the computer that made the backup passes -SameComputer: there the sealed state
# opens, so the task goes on in the same segment.
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File ci\clean-machine\job-restore.ps1
#          -NPackage <N.delego-package> -Verifier <delego-verify.exe> -From <job 1's -Out>
#          -Work <empty folder> [-Programs <folder>] [-SameComputer] [-Port 47321]
param(
    [string]$NPackage = "",
    [Parameter(Mandatory = $true)][string]$Verifier,
    [Parameter(Mandatory = $true)][string]$From,
    [Parameter(Mandatory = $true)][string]$Work,
    [string]$Programs = "",
    [switch]$SameComputer,
    [int]$Port = 47321
)

. "$PSScriptRoot\common.ps1"

$Work = [IO.Path]::GetFullPath($Work)
$From = [IO.Path]::GetFullPath($From)
$Verifier = [IO.Path]::GetFullPath($Verifier)
if ((Test-Path -LiteralPath $Work) -and @(Get-ChildItem -LiteralPath $Work -Force).Count -gt 0) { Fail "$Work is not empty" }
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$facts = Get-Content -LiteralPath (Join-Path $From "facts.json") -Raw | ConvertFrom-Json
$bundle = Join-Path (Join-Path $From "bundle") $facts.bundle
$backup = Join-Path (Join-Path $From "backup") $facts.backup
$data = Join-Path $Work "data"
$control = Join-Path $Work "model"
$modelLog = Join-Path $Work "model-calls-job2.jsonl"
$providerKey = "delego/provider/cm-fake"
$accountToken = "delego/account/cm-repo"

Step "the bundle verifies with the verifier alone, before anything is installed (Q21)"
if (-not $Programs -and (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Delego")) { Fail "Delego is installed for this user; this job needs a clean machine" }
& $Verifier $bundle
if ($LASTEXITCODE -ne 0) { Fail "the bundle did not verify (exit $LASTEXITCODE)" }
# One byte changed in the first event's time: the chain must break there.
$changed = Join-Path $Work "changed-bundle"
Copy-Item -LiteralPath $bundle -Destination $changed -Recurse
$events = Join-Path $changed "run\events.jsonl"
$text = [IO.File]::ReadAllText($events)
$at = $text.IndexOf('"created_at":') + '"created_at":'.Length
while (-not [char]::IsDigit($text[$at])) { $at++ }
$digit = [int]::Parse($text[$at].ToString())
$text = $text.Substring(0, $at) + (($digit + 1) % 10).ToString() + $text.Substring($at + 1)
[IO.File]::WriteAllText($events, $text, (New-Object Text.UTF8Encoding $false))
$ErrorActionPreference = "Continue"
$said = & $Verifier $changed 2>&1
$code = $LASTEXITCODE
$ErrorActionPreference = "Stop"
if ($code -ne 1) { Fail "a bundle with a changed byte gave exit $code, not 1" }
Write-Host "a changed byte is refused: $($said -join ' ')"

if ($Programs) {
    Step "a rehearsal: a copy of the programs in $Programs, nothing installed"
    $install = Join-Path $Work "programs"
    New-Item -ItemType Directory -Force -Path $install | Out-Null
    foreach ($exe in "delego-desktop.exe", "delego-engine.exe", "delego-reader.exe") { Copy-Item -LiteralPath (Join-Path $Programs $exe) -Destination $install }
} else {
    Step "version N installed silently for this user"
    $installer = Join-Path $Work "Delego_N_setup.exe"
    $manifest = Export-Installer $NPackage $installer
    if ($manifest.version -ne $facts.version_n) { Fail "the package holds $($manifest.version); job 1 backed up $($facts.version_n)" }
    $install = Join-Path $Work "install"
    Install-Delego $installer $install $manifest.version
}
$engine = Join-Path $install "delego-engine.exe"

try {
    Step "job 1's backup restored into an empty data folder"
    $ErrorActionPreference = "Continue"
    $restored = & $engine --role restore --data-dir $data --from $backup 2>&1
    $code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    if ($code -ne 0) { Fail "the restore failed (exit $code): $($restored -join ' ')" }
    Write-Host ($restored -join "`n")

    Step "the fake model on 127.0.0.1:$Port, and Core on the restored folder"
    New-Item -ItemType Directory -Force -Path $control | Out-Null
    $model = Start-FakeModel $Port $control $modelLog
    $core = Start-Process -FilePath $engine -ArgumentList "--role", "core", "--data-dir", "`"$data`"" -WindowStyle Hidden -PassThru
    $health = Wait-Ctl $engine $data @("health") { param($body) $body } "Core did not answer" 120
    Write-Host "Core $($health.version) answers"

    # Only what version N can say: `database check` and `run export` came after it (M7 T7.10,
    # T7.11); the restore itself checked every file against the backup's manifest.
    Step "the artifact and the runs are as they were"
    $artifact = (Ctl $engine $data @("artifact", "show", $facts.artifact_id)).body
    if (-not $artifact) { Fail "the report's artifact is not there" }
    $report = (Ctl $engine $data @("run", "show", $facts.report_run)).body
    if ($report.status -ne "SUCCEEDED") { Fail "the report task is $($report.status)" }
    foreach ($run in $facts.report_run, $facts.publish_run, $facts.hold_run) {
        $verified = (Ctl $engine $data @("events", "verify", $run)).body
        if ($verified.broken) { Fail "the chain of $run is broken: $($verified.broken)" }
        Write-Host "$run`: $($verified.events) events, unbroken"
    }

    Step "the approval still waits, for the same digest"
    $still = (Ctl $engine $data @("approval", "list")).body.approvals | Where-Object { $_.approval_id -eq $facts.approval_id }
    if (-not $still) { Fail "the approval $($facts.approval_id) no longer waits" }
    if ($still.digest -ne $facts.approval_digest) { Fail "the approval's digest changed: $($still.digest)" }

    Step "every key and token is listed for re-entry: none travelled with the backup"
    $credentials = (Ctl $engine $data @("key", "list")).body.credentials
    foreach ($name in $providerKey, $accountToken) {
        $listed = $credentials | Where-Object { $_.credential_ref -eq $name }
        if (-not $listed) { Fail "$name is not listed" }
        if ($listed.status -ne "MISSING") { Fail "$name is $($listed.status), not MISSING" }
    }
    Write-Host ($credentials | ForEach-Object { "$($_.kind) $($_.name): $($_.status)" }) -Separator "`n"

    Step "the task that was in its model call waits for its provider's key"
    Wait-Run $engine $data $facts.hold_run { param($run) $run.waiting_reason -eq "PROVIDER_UNAVAILABLE" } "the held task did not wait for its provider" 180 | Out-Null

    Step "the key entered again; the task goes on and ends"
    Set-TestCredential $providerKey (New-TestValue)
    Ctl $engine $data @("provider", "resume", "cm-fake") | Out-Null
    $ended = Wait-Run $engine $data $facts.hold_run { param($run) $run.status -ne "QUEUED" -and $run.status -ne "ACTIVE" -and $run.status -ne "WAITING" } "the held task did not end" 180
    if ($ended.status -ne "SUCCEEDED") { Fail "the held task ended $($ended.status): $($ended | ConvertTo-Json -Depth 8 -Compress)" }

    $calls = @(Get-ModelCalls $modelLog | Where-Object { $_.marker -eq "cm-hold" -and $_.step -ge 1 })
    if ($calls.Count -eq 0) { Fail "the fake model saw no call of the held task" }
    $events = @((Ctl $engine $data @("run", "watch", $facts.hold_run)).body.events)
    $segments = @($events | Where-Object { $_.kind -eq "model.segment_started" })
    Write-Host "the held task's events: $(($events | ForEach-Object { $_.kind }) -join ', ')"
    if ($SameComputer) {
        Step "on the same computer its opaque state opened: the same segment"
        if ($segments.Count -ne 0) { Fail "a new segment started on the computer that sealed the state" }
        if (-not $calls[-1].opaque_returned) { Fail "the opaque state was not sent back on the same computer" }
    } else {
        Step "on another computer its opaque state did not open: a new segment, without it (Q15)"
        if ($segments.Count -ne 1) { Fail "$($segments.Count) new segments recorded, not 1" }
        if ($calls[-1].opaque_returned) { Fail "the other computer's opaque state reached the model" }
    }
    Step "job 2 passed"
} finally {
    if ($install -and (Test-Path -LiteralPath $install)) { Stop-From $install }
    if ($model -and -not $model.HasExited) { Stop-Process -Id $model.Id -Force -ErrorAction SilentlyContinue }
    Remove-TestCredential $providerKey
    Remove-TestCredential $accountToken
}
