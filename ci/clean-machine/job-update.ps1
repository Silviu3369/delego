# The clean-machine workflow's first job (M7 T7.14, gates Q16, and Q15's and Q21's first half):
# on a fresh Windows, install Delego version N from its signed package, give it work through
# its real window (a provider and an account confirmed in the native confirmation, then three
# tasks), back it up and export a run bundle, then update it to N+1 from N+1's signed package
# through Settings -> Engine -> Updates, and check that nothing was lost.
#
# What it leaves in -Out for the second job: the backup, the bundle, and facts.json (the ids it
# made and what it saw).
#
# A rehearsal on a developer's computer installs nothing: -Programs names a folder holding a
# built desktop and engine, and without -UpdatePackage it stops before the update.
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File ci\clean-machine\job-update.ps1
#          -NPackage <N.delego-package> [-UpdatePackage <N+1.delego-package>] [-Programs <folder>]
#          -Work <empty folder> -Out <empty folder> [-Port 47321]
param(
    [string]$NPackage = "",
    [string]$UpdatePackage = "",
    [string]$Programs = "",
    # A rehearsal on a person's computer: Delego notifies quietly (the tray's count only), so
    # its notifications are not left in that person's notification centre.
    [switch]$Quiet,
    [Parameter(Mandatory = $true)][string]$Work,
    [Parameter(Mandatory = $true)][string]$Out,
    [int]$Port = 47321
)

. "$PSScriptRoot\common.ps1"
. "$PSScriptRoot\ui.ps1"

$Work = [IO.Path]::GetFullPath($Work)
$Out = [IO.Path]::GetFullPath($Out)
foreach ($dir in $Work, $Out) {
    if ((Test-Path -LiteralPath $dir) -and @(Get-ChildItem -LiteralPath $dir -Force).Count -gt 0) { Fail "$dir is not empty" }
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
}
$data = Join-Path $Work "data"
$control = Join-Path $Work "model"
$modelLog = Join-Path $Out "model-calls-job1.jsonl"
$tasks = Join-Path $Work "tasks"
New-Item -ItemType Directory -Force -Path $data, $control, $tasks | Out-Null
$ellipsis = [char]0x2026
$providerKey = "delego/provider/cm-fake"
$accountToken = "delego/account/cm-repo"
$facts = [ordered]@{}

if ($Programs) {
    # A copy, so that stopping what was started from it stops nothing else.
    Step "a rehearsal: a copy of the programs in $Programs, nothing installed"
    $install = Join-Path $Work "programs"
    New-Item -ItemType Directory -Force -Path $install | Out-Null
    foreach ($exe in "delego-desktop.exe", "delego-engine.exe", "delego-reader.exe") { Copy-Item -LiteralPath (Join-Path $Programs $exe) -Destination $install }
} else {
    Step "version N's installer, out of its signed package"
    $installer = Join-Path $Work "Delego_N_setup.exe"
    $manifest = Export-Installer $NPackage $installer
    Write-Host "Delego $($manifest.version), installer SHA-256 $($manifest.installer_sha256)"
    if (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Delego") { Fail "Delego is already installed for this user; this job needs a clean machine" }
    $install = Join-Path $Work "install"
    Step "version N installed silently for this user"
    Install-Delego $installer $install $manifest.version
}
$engine = Join-Path $install "delego-engine.exe"
$desktopExe = Join-Path $install "delego-desktop.exe"

try {
    Step "the fake model on 127.0.0.1:$Port"
    $model = Start-FakeModel $Port $control $modelLog

    Step "the desktop on a test data folder"
    # Only the update needs the desktop outside this process's job (its installer must outlive
    # it), so a rehearsal without one starts it here.
    $viaExplorer = ((Get-JobState) -ne "none") -and [bool]$UpdatePackage
    # The window's own WebView2 folder, kept with the test (an installed Delego that the
    # installer starts again uses its default one).
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Work "webview2"
    if ($Quiet) {
        [IO.File]::WriteAllText((Join-Path $data "desktop-settings.json"), '{"format":"delego-desktop-settings/1","notifications":"QUIETLY","close_to_tray":true}')
    }
    $desktop = Start-Desktop $desktopExe $data $viaExplorer
    $ui = $desktop.Id
    Write-Host "the desktop is process $ui"
    # An empty data folder opens on the welcome page (M7 T7.4): Core starts once a new workspace
    # is chosen there.
    Wait-Until $ui "the welcome page" { ((Get-WindowText $ui) -split "`n") -contains "Start a new workspace" } 120
    Press $ui "Start a new workspace"
    $health = Wait-Ctl $engine $data @("health") { param($body) $body } "Core did not answer" 120
    $versionN = $health.version
    $facts.version_n = $versionN
    Write-Host "Core $versionN answers"

    Step "a provider for the fake model, added in the window and confirmed natively"
    Open-Place $ui "Connections" { Invoke-Button $ui "Delego" "Add a provider" }
    Fill $ui "Name (an id you choose)" "cm-fake"
    Fill $ui "Address (base URL)" "http://127.0.0.1:$Port/v1"
    Fill $ui "Key's name in Credential Manager" $providerKey
    Press $ui "Add the provider"
    Confirm-Natively $ui "Delego: confirm a change" "Add cm-fake"
    Wait-Ctl $engine $data @("provider", "list") { param($body) $body.providers | Where-Object { $_.provider_id -eq "cm-fake" } } "the provider was not added" | Out-Null
    Set-TestCredential $providerKey (New-TestValue)

    Step "the fake model enabled and qualified"
    Ctl $engine $data @("model", "enable", "cm-fake", "fake-model") | Out-Null
    $qualified = Ctl $engine $data @("model", "qualify", "cm-fake", "fake-model", "--pause-ms", "0")
    Write-Host "qualified: profile version $($qualified.body.profile_version)"
    Write-Host ($qualified.body.report | ConvertTo-Json -Depth 6 -Compress)

    Step "an account for the repository connector, added in the window and confirmed natively"
    Open-Place $ui "Connections" { Select-Item $ui "Accounts" }
    Press $ui "Add an account"
    Fill $ui "Name (an id you choose)" "cm-repo"
    Fill $ui "Repository (owner/name)" "owner/repository"
    Press $ui "Add the account"
    Confirm-Natively $ui "Delego: confirm a change" "Add cm-repo"
    $account = Wait-Ctl $engine $data @("account", "list") { param($body) ($body.accounts | Where-Object { $_.name -eq "cm-repo" }).account_id } "the account was not added"
    Set-TestCredential $accountToken (New-TestValue)
    $facts.account_id = $account

    $model_ = @{ provider = "cm-fake"; model = "fake-model" }
    $budgets = [ordered]@{ model_calls = 6; tool_calls = 2; total_tokens = 60000; max_output_tokens = 2000; model_attempts = 4 }

    Step "a report written by a task"
    Write-Json (Join-Path $tasks "report.json") ([ordered]@{
        goal = "Write the Q3 report. [cm-report]"
        config = [ordered]@{ system = @(); tools = @("artifact.write"); max_class = "R2"; data_class = "INTERNAL"; budgets = $budgets; model = $model_ }
    })
    $report = Submit-Task $engine $data (Join-Path $tasks "report.json")
    $done = Wait-Run $engine $data $report { param($run) $run.status -ne "QUEUED" -and $run.status -ne "ACTIVE" } "the report task did not end"
    if ($done.status -ne "SUCCEEDED") { Fail "the report task ended $($done.status): $($done | ConvertTo-Json -Depth 8 -Compress)" }
    $artifact = ((Ctl $engine $data @("artifact", "list")).body.artifacts | Select-Object -First 1).artifact_id
    if (-not $artifact) { Fail "the report task wrote no artifact" }
    $facts.report_run = $report
    $facts.artifact_id = $artifact

    Step "its publication, which waits for an approval"
    [IO.File]::WriteAllText((Join-Path $control "artifact"), $artifact)
    Write-Json (Join-Path $tasks "publish.json") ([ordered]@{
        goal = "Publish the Q3 report. [cm-publish]"
        config = [ordered]@{
            system = @(); tools = @(); max_class = "R3"; data_class = "INTERNAL"; budgets = $budgets
            skill = @{ id = "delego/publish-report" }; model = $model_
            connections = @{ "repository.publish" = @{ connection_id = $account } }
            handover = @{ artifact_id = $artifact }
        }
    })
    $publish = Submit-Task $engine $data (Join-Path $tasks "publish.json")
    Wait-Run $engine $data $publish { param($run) $run.waiting_reason -eq "APPROVAL" } "the publication did not ask for its approval" | Out-Null
    $approval = (Ctl $engine $data @("approval", "list")).body.approvals | Where-Object { $_.run_id -eq $publish } | Select-Object -First 1
    if (-not $approval) { Fail "no approval waits for the publication" }
    $facts.publish_run = $publish
    $facts.approval_id = $approval.approval_id
    $facts.approval_digest = $approval.digest
    Write-Host "approval $($approval.approval_id) waits, digest $($approval.digest)"

    Step "a task in its model call, with opaque provider state from its first call"
    New-Item -ItemType File -Force -Path (Join-Path $control "hold") | Out-Null
    Write-Json (Join-Path $tasks "hold.json") ([ordered]@{
        goal = "Write a note, then finish. [cm-hold]"
        config = [ordered]@{ system = @(); tools = @("artifact.write"); max_class = "R2"; data_class = "INTERNAL"; budgets = $budgets; model = $model_ }
    })
    $hold = Submit-Task $engine $data (Join-Path $tasks "hold.json")
    $facts.hold_run = $hold
    $deadline = (Get-Date).AddSeconds(120)
    while (-not (Get-ModelCalls $modelLog | Where-Object { $_.marker -eq "cm-hold" -and $_.step -ge 1 -and $_.held })) {
        if ((Get-Date) -gt $deadline) { Fail "the task never reached its held model call" }
        Start-Sleep -Milliseconds 500
    }
    $sent = Get-ModelCalls $modelLog | Where-Object { $_.marker -eq "cm-hold" -and $_.step -ge 1 -and $_.held } | Select-Object -First 1
    if (-not $sent.opaque_returned) { Fail "the opaque state of the task's first call was not sent back with its second" }

    Step "a backup while it is in its model call and the approval waits (Q15)"
    $backups = Join-Path $Out "backup"
    New-Item -ItemType Directory -Force -Path $backups | Out-Null
    $made = (Ctl $engine $data @("backup", "now", "--to", $backups)).body.backup
    $facts.backup = Split-Path -Leaf $made.folder
    Write-Host "backup $($made.backup_id): $($made.files) files, $($made.bytes) bytes"
    Write-Json (Join-Path $Out "facts.json") $facts

    if (-not $UpdatePackage) {
        if (Test-Path -LiteralPath (Join-Path $install "delego-reader.exe")) {
            Step "a rehearsal: the reader reads a PDF, contained (Q30)"
            Test-Reader $engine $data
        }
        Step "no update package: the rehearsal stops before the update"
        return
    }

    Step "the update to N+1, from its file, through Settings and the native confirmation (Q16)"
    $versionNext = (Export-Installer $UpdatePackage (Join-Path $Work "Delego_N1_setup.exe")).version
    $facts.version_n1 = $versionNext
    Open-Place $ui "Settings" { Invoke-Button $ui "Delego" "Install an update from a file$ellipsis" }
    Wait-Until $ui "the update's file dialog" { Select-File $ui "Delego: install an update from a file" ([IO.Path]::GetFullPath($UpdatePackage)) }
    Confirm-Natively $ui "Delego: confirm an update" "Install $versionNext"
    # Nothing is started from the install folder while the installer replaces its files: Windows
    # refuses to start a file being written, and a ctl started there could hold
    # delego-engine.exe open and stop the install (seen on the first run, 11 Dec 2026). The old
    # desktop closes; the installer starts the new one once every file is in place
    # (`.onInstSuccess`); only then is Core asked.
    $deadline = (Get-Date).AddSeconds(120)
    while (Get-Process -Id $ui -ErrorAction SilentlyContinue) {
        if ((Get-Date) -gt $deadline) { Fail "the desktop of version N did not close for the update`n$(Get-Diagnosis $ui)" }
        Start-Sleep -Milliseconds 500
    }
    $newDesktop = Wait-Desktop $desktopExe 300
    $ui = $newDesktop.Id
    $registered = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Delego"
    if ($registered.DisplayVersion -ne $versionNext) { Fail "Windows registered Delego $($registered.DisplayVersion) after the update" }
    if ($registered.InstallLocation.Trim('"').TrimEnd("\") -ne $install) { Fail "the update installed into $($registered.InstallLocation), not $install" }
    $health = Wait-Ctl $engine $data @("health") { param($body) if ($body.version -eq $versionNext) { $body } else { $null } } "Core $versionNext did not answer after the update" 180
    Remove-Item -LiteralPath (Join-Path $control "hold")
    Write-Host "Delego $versionNext runs from $install; its desktop is process $ui"

    Step "the update recorded, behind its backups"
    $state = (Ctl $engine $data @("update", "show")).body
    if ($state.last.outcome -ne "INSTALLED" -or $state.last.from_version -ne $versionN -or $state.last.to_version -ne $versionNext) {
        Fail "the update ended as $($state.last | ConvertTo-Json -Compress)"
    }
    $kinds = @((Ctl $engine $data @("backup", "list")).body.backups | ForEach-Object { $_.kind })
    foreach ($kind in "BEFORE_UPDATE", "BEFORE_MIGRATION") {
        if ($kinds -notcontains $kind) { Fail "no $kind backup; the backups are: $($kinds -join ', ')" }
    }
    Write-Host "updated from $versionN to $versionNext; backups: $($kinds -join ', ')"

    Step "the approval still waits, for the same digest"
    $still = (Ctl $engine $data @("approval", "list")).body.approvals | Where-Object { $_.approval_id -eq $facts.approval_id }
    if (-not $still) { Fail "the approval $($facts.approval_id) no longer waits" }
    if ($still.digest -ne $facts.approval_digest) { Fail "the approval's digest changed: $($still.digest)" }
    $waiting = (Ctl $engine $data @("run", "show", $publish)).body
    if ($waiting.waiting_reason -ne "APPROVAL") { Fail "the publication is $($waiting.status)/$($waiting.waiting_reason)" }

    Step "the task that was in its model call goes on and ends"
    $ended = Wait-Run $engine $data $hold { param($run) $run.status -ne "QUEUED" -and $run.status -ne "ACTIVE" -and $run.status -ne "WAITING" } "the held task did not end after the update" 180
    if ($ended.status -ne "SUCCEEDED") { Fail "the held task ended $($ended.status): $($ended | ConvertTo-Json -Depth 8 -Compress)" }
    # Answered: released after its hold, or answered at once (neither held nor abandoned).
    $after = @(Get-ModelCalls $modelLog | Where-Object { $_.marker -eq "cm-hold" -and $_.step -ge 1 -and -not $_.held -and -not $_.abandoned })
    if ($after.Count -eq 0) { Fail "the fake model saw no answered call of the held task" }
    if (-not $after[-1].opaque_returned) { Fail "after the update on the same computer, the task's opaque state was not sent back" }

    Step "every chain verifies"
    foreach ($run in $report, $publish, $hold) {
        $verified = (Ctl $engine $data @("events", "verify", $run)).body
        if ($verified.broken) { Fail "the chain of $run is broken: $($verified.broken)" }
        Write-Host "$run`: $($verified.events) events, unbroken"
    }

    # Version N has no bundle export (M7 T7.10 came after it): N+1 exports the report task's.
    Step "the report task's bundle, exported by N+1 (Q21)"
    $bundles = Join-Path $Out "bundle"
    New-Item -ItemType Directory -Force -Path $bundles | Out-Null
    $exported = (Ctl $engine $data @("run", "export", $report, $bundles)).body
    $facts.bundle = Split-Path -Leaf $exported.folder
    Write-Host "exported $($exported.folder): $($exported.artifacts) artifact(s)"

    # Version N may have no reader (M10 T10.7 brought it): N+1's installer puts it there.
    Step "N+1's reader reads a PDF, contained (Q30)"
    Test-Reader $engine $data

    Step "the window of version N+1 says which version runs"
    $running = "Delego $versionNext is running."
    Open-Place $ui "Settings" { ((Get-WindowText $ui) -split "`n") -contains $running }
    $updated = "Updated from $versionN to $versionNext ("
    Wait-Until $ui $updated { @((Get-WindowText $ui) -split "`n" | Where-Object { $_.StartsWith($updated) }).Count -gt 0 }

    # The update above was started by version N's desktop. From M7 T7.15 the desktop starts the
    # installer in its update mode (`/UPDATE`), which leaves the shortcuts as the person left
    # them; version N+1's installer is run here as N+1's desktop will start it for the next
    # update: Core stopped first, the arguments of `delego_client::shell::installer_arguments`.
    Step "the next update keeps the shortcuts as the person left them (T7.15)"
    $desktopLink = Join-Path ([Environment]::GetFolderPath("DesktopDirectory")) "Delego.lnk"
    $startLink = Join-Path ([Environment]::GetFolderPath("Programs")) "Delego.lnk"
    foreach ($link in @($desktopLink, $startLink)) {
        if (-not (Test-Path -LiteralPath $link)) { Fail "no shortcut $link after the update from $versionN" }
    }
    Remove-Item -LiteralPath $desktopLink
    Stop-From $install
    $arguments = "/S /R /UPDATE /ARGS --data-dir `"$([IO.Path]::GetFullPath($data))`""
    # Not `-Wait`: Windows PowerShell's waits for every process the installer started too, and
    # it starts Delego again (seen in the rehearsal, 11 Dec 2026). The handle is taken at once,
    # so the exit code is kept.
    $again = Start-Process -FilePath (Join-Path $Work "Delego_N1_setup.exe") -ArgumentList $arguments -PassThru
    $null = $again.Handle
    $again.WaitForExit()
    if ($again.ExitCode -ne 0) { Fail "version N+1's installer in its update mode ended with $($again.ExitCode)" }
    $ui = (Wait-Desktop $desktopExe 120).Id
    $null = Wait-Ctl $engine $data @("health") { param($body) if ($body.version -eq $versionNext) { $body } else { $null } } "Core $versionNext did not answer after its installer ran again" 180
    if (Test-Path -LiteralPath $desktopLink) { Fail "the installer made the removed desktop shortcut again" }
    if (-not (Test-Path -LiteralPath $startLink)) { Fail "the installer removed the Start menu shortcut" }
    Write-Host "the removed desktop shortcut stayed removed, the Start menu's is there, and Delego started again"

    Write-Json (Join-Path $Out "facts.json") $facts
    Step "job 1 passed"
} finally {
    if ($install -and (Test-Path -LiteralPath $install)) { Stop-From $install }
    if ($model -and -not $model.HasExited) { Stop-Process -Id $model.Id -Force -ErrorAction SilentlyContinue }
    Remove-TestCredential $providerKey
    Remove-TestCredential $accountToken
}
