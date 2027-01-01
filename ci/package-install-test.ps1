# Installs Delego's package for the current user, uses it and uninstalls it (M7 T7.6), in a test
# install folder and with a test data folder under target\package-test. Run after
# `bash ci/package.sh`; on Silviu's computer only with his yes at that moment (M7: nothing is
# installed without it).
#   1. Refused: an install into a folder that holds a Delego database.
#   2. A silent install (/S, no shortcuts with /NS) puts exactly the desktop, the engine, the
#      reader, the verifier and the uninstaller in the folder, and registers it under Apps for the current user.
#   3. The installed engine starts Core on the test data folder, and Core answers healthy with
#      this version, and reads a PDF with the installed reader (M10 T10.7); then the installed
#      desktop starts Core from beside itself.
#   4. A silent uninstall removes the programs, the folder and the registration, and leaves the
#      data folder exactly as it was.
# It never runs where Delego is already installed for this user, and it puts back the one
# registry key the installer leaves behind (the folder chosen) when it was not there before.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File ci\package-install-test.ps1 [-Installer <setup.exe>]
param([string]$Installer = "")

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Delego"
# The bundler's manufacturer is the identifier's second part (local.delego.desktop).
$manufacturerKey = "HKCU:\Software\delego"
$productKey = "$manufacturerKey\Delego"

function Fail([string]$why) {
    throw "package-install-test: $why"
}

function Get-Version {
    $inSection = $false
    foreach ($line in Get-Content (Join-Path $root "Cargo.toml")) {
        if ($line.StartsWith("[")) { $inSection = ($line.Trim() -eq "[workspace.package]"); continue }
        if ($inSection -and $line -match '^version = "(.+)"') { return $Matches[1] }
    }
    Fail "no version in Cargo.toml"
}

# Every file under $dir with its SHA-256, as one text to compare.
function Get-Listing([string]$dir) {
    $lines = Get-ChildItem -LiteralPath $dir -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
        $relative = $_.FullName.Substring($dir.Length)
        "$relative $((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash)"
    }
    return ($lines -join "`n")
}

# Runs the installed engine's ctl; returns its first JSON line, or $null when it fails.
function Invoke-Ctl([string]$engine, [string]$data, [string[]]$arguments) {
    # Windows PowerShell turns a native command's standard error into errors, which "Stop" would
    # throw; ctl says on it that Core is not there yet, which is expected while waiting.
    $ErrorActionPreference = "Continue"
    $output = & $engine --role ctl --data-dir $data @arguments 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    return ($output | Select-Object -First 1 | ConvertFrom-Json)
}

function Wait-Healthy([string]$engine, [string]$data, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        $answer = Invoke-Ctl $engine $data @("health")
        if ($null -ne $answer) { return $answer }
        Start-Sleep -Milliseconds 250
    }
    Fail "Core did not answer within $seconds s"
}

# Stops every process started from $dir (the desktop, Core and its worker).
function Stop-From([string]$dir) {
    $prefix = $dir.TrimEnd("\") + "\"
    Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    $deadline = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $deadline) {
        $left = Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) }
        if (-not $left) { return }
        Start-Sleep -Milliseconds 200
    }
    Fail "processes from $dir did not stop"
}

function Wait-Uninstalled([string]$dir, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if (-not (Test-Path $uninstallKey) -and -not (Test-Path -LiteralPath $dir)) { return }
        Start-Sleep -Milliseconds 250
    }
    Fail "the uninstaller did not finish within $seconds s"
}

$version = Get-Version
if ($Installer -eq "") {
    $Installer = Join-Path $root "target\release\bundle\nsis\Delego_${version}_x64-setup.exe"
}
if (-not (Test-Path -LiteralPath $Installer)) { Fail "no installer at $Installer; run bash ci/package.sh" }
if (Test-Path $uninstallKey) {
    Fail "Delego is installed for this user ($((Get-ItemProperty $uninstallKey).InstallLocation)); this test would replace it, so it does not run"
}
$productKeyBefore = Test-Path $productKey
$manufacturerKeyBefore = Test-Path $manufacturerKey

$work = Join-Path $root "target\package-test"
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
$installDir = Join-Path $work "install"
$data = Join-Path $work "data"
$refusedDir = Join-Path $work "a-data-folder"
New-Item -ItemType Directory -Force -Path $data, $refusedDir | Out-Null

try {
    Write-Output "== an install into a folder that holds a Delego database is refused"
    Set-Content -LiteralPath (Join-Path $refusedDir "delego.db") -Value "" -Encoding ascii
    $refused = Start-Process -FilePath $Installer -ArgumentList "/S", "/NS", "/D=$refusedDir" -Wait -PassThru
    if ($refused.ExitCode -eq 0) { Fail "the installer installed into a data folder" }
    if (Test-Path -LiteralPath (Join-Path $refusedDir "delego-desktop.exe")) { Fail "the desktop was copied into a data folder" }
    if (Test-Path $uninstallKey) { Fail "a refused install registered itself" }
    Write-Output "refused, exit code $($refused.ExitCode)"

    Write-Output "== a silent install for the current user"
    $installed = Start-Process -FilePath $Installer -ArgumentList "/S", "/NS", "/D=$installDir" -Wait -PassThru
    if ($installed.ExitCode -ne 0) { Fail "the installer exited with $($installed.ExitCode)" }
    $files = (Get-ChildItem -LiteralPath $installDir -Recurse -File | ForEach-Object { $_.FullName.Substring($installDir.Length + 1) } | Sort-Object) -join ", "
    if ($files -ne "delego-desktop.exe, delego-engine.exe, delego-reader.exe, delego-verify.exe, uninstall.exe") { Fail "installed: $files" }
    $registered = Get-ItemProperty $uninstallKey
    if ($registered.DisplayVersion -ne $version) { Fail "registered version $($registered.DisplayVersion), not $version" }
    if ($registered.InstallLocation.Trim('"') -ne $installDir) { Fail "registered at $($registered.InstallLocation)" }
    Write-Output "installed: $files; registered as Delego $version"

    Write-Output "== the installed verifier runs on its own (M7 T7.10)"
    $verifier = Start-Process -FilePath (Join-Path $installDir "delego-verify.exe") -ArgumentList $refusedDir -Wait -PassThru -WindowStyle Hidden
    if ($verifier.ExitCode -ne 1) { Fail "the verifier exited with $($verifier.ExitCode) for a folder that is not a bundle, not 1" }
    Write-Output "a folder that is not a bundle does not verify, exit code 1"

    $engine = Join-Path $installDir "delego-engine.exe"
    Write-Output "== the installed engine starts Core on a test data folder"
    $core = Start-Process -FilePath $engine -ArgumentList "--role", "core", "--data-dir", $data -WindowStyle Hidden -PassThru
    $health = Wait-Healthy $engine $data 60
    if ($health.body.version -ne $version) { Fail "Core answered version $($health.body.version), not $version" }
    Write-Output "Core healthy, version $($health.body.version)"
    # One of W7's synthetic files: the reader starts only contained, from beside the engine.
    $read = Invoke-Ctl $engine $data @("document", "add", (Join-Path $root "fixtures\w7\files\contract-nordvik-hosting.pdf"))
    if ($read.body.read_from.format -ne "PDF") { Fail "the installed reader did not read a PDF" }
    Write-Output "the installed reader read a PDF: $($read.body.passages) passages"
    Stop-From $installDir
    if (-not $core.HasExited) { Fail "Core did not stop" }

    Write-Output "== the installed desktop starts Core from beside itself"
    $desktop = Start-Process -FilePath (Join-Path $installDir "delego-desktop.exe") -ArgumentList "--data-dir", $data -PassThru
    $health = Wait-Healthy $engine $data 60
    $cores = Get-Process -Name "delego-engine" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $engine }
    if (-not $cores) { Fail "the Core that answered is not the installed engine" }
    Write-Output "the desktop's Core is $engine, version $($health.body.version)"
    Stop-From $installDir
    if (-not $desktop.HasExited) { Fail "the desktop did not stop" }

    $before = Get-Listing $data
    Write-Output "== a silent uninstall"
    $uninstaller = Start-Process -FilePath (Join-Path $installDir "uninstall.exe") -ArgumentList "/S" -Wait -PassThru
    if ($uninstaller.ExitCode -ne 0) { Fail "the uninstaller exited with $($uninstaller.ExitCode)" }
    Wait-Uninstalled $installDir 60
    $after = Get-Listing $data
    if ($after -ne $before) { Fail "uninstalling changed the data folder" }
    if (-not (Test-Path -LiteralPath (Join-Path $data "delego.db"))) { Fail "the data folder lost its database" }
    Write-Output "uninstalled: the folder and its registration are gone; the data folder is as it was"
    Write-Output "package-install-test: passed"
}
finally {
    if (Test-Path -LiteralPath $installDir) { Stop-From $installDir }
    if ((Test-Path $uninstallKey) -and ((Get-ItemProperty $uninstallKey).InstallLocation.Trim('"') -eq $installDir)) {
        Start-Process -FilePath (Join-Path $installDir "uninstall.exe") -ArgumentList "/S" -Wait | Out-Null
        try { Wait-Uninstalled $installDir 60 } catch { Write-Output $_ }
    }
    if (-not $productKeyBefore -and (Test-Path $productKey)) { Remove-Item -LiteralPath $productKey -Recurse -Force }
    if (-not $manufacturerKeyBefore -and (Test-Path $manufacturerKey)) {
        if (-not (Get-ChildItem $manufacturerKey) -and -not (Get-ItemProperty $manufacturerKey).PSObject.Properties.Where({ $_.Name -notlike "PS*" })) {
            Remove-Item -LiteralPath $manufacturerKey -Force
        }
    }
}
