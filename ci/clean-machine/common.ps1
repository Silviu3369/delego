# What both jobs of the clean-machine workflow need (M7 T7.14): the installer out of a signed
# package, a silent install, `ctl`, test credentials, the fake model and the desktop.
# Dot-source it: . "$PSScriptRoot\common.ps1"

$ErrorActionPreference = "Stop"

function Fail([string]$why) { throw "clean-machine: $why" }

function Step([string]$what) { Write-Host "== $what" }

# The installer inside an update package (crates/delego-package: "DELEGOPK", the manifest's
# length as 4 bytes little-endian, the manifest, a 64-byte signature, the installer), written to
# $Out once its size and SHA-256 are the manifest's. The signature is Delego's to check, when
# the package is installed as an update; here the manifest only says which installer this is.
function Export-Installer([string]$Package, [string]$Out) {
    $bytes = [IO.File]::ReadAllBytes($Package)
    if ([Text.Encoding]::ASCII.GetString($bytes, 0, 8) -ne "DELEGOPK") { Fail "$Package is not a Delego package" }
    $length = [BitConverter]::ToUInt32($bytes, 8)
    $manifest = [Text.Encoding]::UTF8.GetString($bytes, 12, $length) | ConvertFrom-Json
    $start = 12 + $length + 64
    $size = $bytes.Length - $start
    if ($size -ne $manifest.installer_bytes) { Fail "the installer in $Package has $size bytes, not $($manifest.installer_bytes)" }
    $installer = New-Object byte[] $size
    [Array]::Copy($bytes, $start, $installer, 0, $size)
    $sha = [Security.Cryptography.SHA256]::Create()
    $hex = -join ($sha.ComputeHash($installer) | ForEach-Object { $_.ToString("x2") })
    if ($hex -ne $manifest.installer_sha256) { Fail "the installer in $Package is not the one its manifest names" }
    [IO.File]::WriteAllBytes($Out, $installer)
    return $manifest
}

# A silent install for the current user into $Dir (NSIS: /S silent, /NS no shortcuts, /D the
# folder), checked by what Windows registered.
function Install-Delego([string]$Installer, [string]$Dir, [string]$Version) {
    $done = Start-Process -FilePath $Installer -ArgumentList "/S", "/NS", "/D=$Dir" -Wait -PassThru
    if ($done.ExitCode -ne 0) { Fail "the installer exited with $($done.ExitCode)" }
    $registered = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Delego"
    if ($registered.DisplayVersion -ne $Version) { Fail "Windows registered Delego $($registered.DisplayVersion), not $Version" }
    foreach ($exe in "delego-desktop.exe", "delego-engine.exe") {
        if (-not (Test-Path -LiteralPath (Join-Path $Dir $exe))) { Fail "no $exe in $Dir" }
    }
}

# One of W7's synthetic files added with the engine $Engine: the reader beside it, which starts only
# contained, reads a PDF on this Windows (M10 T10.7, gate Q30).
function Test-Reader([string]$Engine, [string]$Data) {
    $pdf = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..\..\fixtures\w7\files\contract-nordvik-hosting.pdf"))
    $read = (Ctl $Engine $Data @("document", "add", $pdf)).body
    if ($read.read_from.format -ne "PDF") { Fail "the reader did not read a PDF: $($read | ConvertTo-Json -Compress)" }
    $first = (Ctl $Engine $Data @("passage", "show", $read.source_id, "0")).body
    if ($first.place -ne "page 1") { Fail "the PDF's first passage stands at $($first.place), not page 1" }
    Write-Host "a PDF was read: $($read.passages) passages, the first on $($first.place)"
}

# Runs `ctl` with the engine $Engine on the data folder $Data; its answer (the first JSON line),
# or $null when it fails. Windows PowerShell turns a native command's standard error into
# errors, which "Stop" would throw; ctl says there when Core is not there yet.
function Invoke-Ctl([string]$Engine, [string]$Data, [string[]]$Arguments) {
    $ErrorActionPreference = "Continue"
    # Windows refuses to start a program while something writes it (an installer): no answer yet.
    try { $output = & $Engine --role ctl --data-dir $Data @Arguments 2>$null } catch { return $null }
    if ($LASTEXITCODE -ne 0) { return $null }
    return ($output | Select-Object -First 1 | ConvertFrom-Json)
}

# The same, failing with ctl's own words when it does not answer.
function Ctl([string]$Engine, [string]$Data, [string[]]$Arguments) {
    $ErrorActionPreference = "Continue"
    try { $output = & $Engine --role ctl --data-dir $Data @Arguments 2>&1 } catch { Fail "ctl $($Arguments -join ' ') did not start: $($_.Exception.Message)" }
    if ($LASTEXITCODE -ne 0) { Fail "ctl $($Arguments -join ' ') failed: $($output -join ' ')" }
    return ($output | Where-Object { $_ -is [string] -and $_.StartsWith("{") } | Select-Object -First 1 | ConvertFrom-Json)
}

# Asks ctl every half second until $Test answers something other than $null; that answer.
function Wait-Ctl([string]$Engine, [string]$Data, [string[]]$Arguments, [scriptblock]$Test, [string]$What, [int]$Seconds = 120) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    $last = $null
    while ((Get-Date) -lt $deadline) {
        $last = Invoke-Ctl $Engine $Data $Arguments
        if ($null -ne $last) {
            $result = & $Test $last.body
            if ($null -ne $result) { return $result }
        }
        Start-Sleep -Milliseconds 500
    }
    Fail "$What, within $Seconds s; ctl $($Arguments -join ' ') last answered: $($last | ConvertTo-Json -Depth 12 -Compress)"
}

# Submits the task in $File; its run id.
function Submit-Task([string]$Engine, [string]$Data, [string]$File) {
    return (Ctl $Engine $Data @("task", "submit", $File)).body.run_id
}

# A run once $Test answers true for its `run show` body.
function Wait-Run([string]$Engine, [string]$Data, [string]$Run, [scriptblock]$Until, [string]$What, [int]$Seconds = 120) {
    # A closure: inside Wait-Ctl a free variable would find Wait-Ctl's own parameters first.
    $check = { param($body) if (& $Until $body) { $body } else { $null } }.GetNewClosure()
    return Wait-Ctl $Engine $Data @("run", "show", $Run) $check $What $Seconds
}

# The calls that write and delete a generic credential, loaded once per process.
function Use-CredentialCalls {
    if (-not ("CleanMachine.Cred" -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace CleanMachine {
public static class Cred {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct CREDENTIAL {
    public int Flags; public int Type; public string TargetName; public string Comment;
    public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
    public int Persist; public int AttributeCount; public IntPtr Attributes;
    public string TargetAlias; public string UserName;
  }
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern bool CredWrite(ref CREDENTIAL credential, int flags);
  [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern bool CredDelete(string target, int type, int flags);
  public static void Write(string target, string secret) {
    byte[] bytes = System.Text.Encoding.Unicode.GetBytes(secret);
    IntPtr blob = Marshal.AllocHGlobal(bytes.Length);
    try {
      Marshal.Copy(bytes, 0, blob, bytes.Length);
      var credential = new CREDENTIAL {
        Type = 1, TargetName = target, CredentialBlobSize = bytes.Length,
        CredentialBlob = blob, Persist = 2, UserName = "delego"
      };
      if (!CredWrite(ref credential, 0)) { throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error()); }
    } finally { Marshal.FreeHGlobal(blob); }
  }
  public static bool Delete(string target) { return CredDelete(target, 1, 0); }
}
}
'@
    }
}

# Writes a test value as a generic credential named $Target, as save-key.ps1 stores a key
# (UTF-16 text, persisted for this user on this computer). The value is made on the spot and
# is a key to nothing: the fake model and the unused account never check it.
function Set-TestCredential([string]$Target, [string]$Value) {
    Use-CredentialCalls
    [CleanMachine.Cred]::Write($Target, $Value)
}

# Deletes the test credential $Target, also from a process that did not write it (T7.15's
# manual part left two behind when only the writer had the calls loaded).
function Remove-TestCredential([string]$Target) {
    Use-CredentialCalls
    [void][CleanMachine.Cred]::Delete($Target)
}

# A value that is a key to nothing, new each time.
function New-TestValue { return "clean-machine-test-" + [Guid]::NewGuid().ToString("N") }

# Starts the fake model (fake-model.mjs) on 127.0.0.1:$Port; its process once it listens.
function Start-FakeModel([int]$Port, [string]$Control, [string]$Log) {
    $node = (Get-Command node -ErrorAction Stop).Source
    $server = Join-Path $PSScriptRoot "fake-model.mjs"
    $process = Start-Process -FilePath $node -ArgumentList "`"$server`"", "--port", $Port, "--control", "`"$Control`"", "--log", "`"$Log`"" -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        if ((Test-Path -LiteralPath $Log) -and (Select-String -LiteralPath $Log -Pattern '"listening"' -Quiet)) { return $process }
        if ($process.HasExited) { Fail "the fake model exited with $($process.ExitCode)" }
        Start-Sleep -Milliseconds 200
    }
    Fail "the fake model did not listen on 127.0.0.1:$Port"
}

# The fake model's log, one object per call.
function Get-ModelCalls([string]$Log) {
    if (-not (Test-Path -LiteralPath $Log)) { return @() }
    return @(Get-Content -LiteralPath $Log | ForEach-Object { $_ | ConvertFrom-Json })
}

# This process's job: "none", "in a job that lets its children leave", "in a job its children
# cannot leave" or "in a job, limits unreadable" (the innermost job's limits; an outer job of a
# nested chain may still forbid leaving).
function Get-JobState {
    if (-not ("CleanMachine.Job" -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace CleanMachine {
public static class Job {
  [DllImport("kernel32.dll")] static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool result);
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
  [DllImport("kernel32.dll")] static extern bool QueryInformationJobObject(IntPtr job, int infoClass, byte[] info, int length, IntPtr returned);
  // JOBOBJECT_EXTENDED_LIMIT_INFORMATION (class 9) begins with JOBOBJECT_BASIC_LIMIT_INFORMATION,
  // whose LimitFlags is at offset 16 on x64.
  public static string State() {
    bool inJob;
    if (!IsProcessInJob(GetCurrentProcess(), IntPtr.Zero, out inJob)) { return "unknown"; }
    if (!inJob) { return "none"; }
    byte[] info = new byte[144];
    if (!QueryInformationJobObject(IntPtr.Zero, 9, info, info.Length, IntPtr.Zero)) { return "in a job, limits unreadable"; }
    uint flags = BitConverter.ToUInt32(info, 16);
    bool leave = (flags & 0x800) != 0 || (flags & 0x1000) != 0;
    return leave ? "in a job that lets its children leave" : "in a job its children cannot leave";
  }
}
}
'@
    }
    $state = [CleanMachine.Job]::State()
    Write-Host "this process: $state"
    return $state
}

# Starts the desktop $Exe on the data folder $Data; its process. With $ViaExplorer, Explorer
# starts it, as the Start menu does, outside this process's job: the shell starts an update's
# installer outside its own job and refuses in a job it cannot leave (M7 T7.8, finding 6), and
# a process this one starts stays in this one's job, as one the Task Scheduler starts stays in
# the scheduler's (tried on 11 Dec 2026: that job forbids leaving it too).
function Start-Desktop([string]$Exe, [string]$Data, [bool]$ViaExplorer) {
    if (-not $ViaExplorer) {
        return Start-Process -FilePath $Exe -ArgumentList "--data-dir", "`"$Data`"" -PassThru
    }
    # Explorer starts a program with the user's own environment: a script beside the data folder
    # gives the desktop this test's WebView2 folder too.
    $starter = Join-Path (Split-Path -Parent $Data) "start-desktop.cmd"
    $lines = @("@set `"WEBVIEW2_USER_DATA_FOLDER=$env:WEBVIEW2_USER_DATA_FOLDER`"", "@start `"`" `"$Exe`" --data-dir `"$Data`"")
    [IO.File]::WriteAllLines($starter, $lines, (New-Object Text.UTF8Encoding $false))
    # Its exit code says nothing about the program it opens.
    & explorer.exe $starter
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline) {
        $found = Get-Process -Name "delego-desktop" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Select-Object -First 1
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    }
    Fail "the desktop did not start from Explorer"
}

# The desktop running from $Exe, once there is one (the installer starts the new version).
function Wait-Desktop([string]$Exe, [int]$Seconds = 180) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $found = Get-Process -Name "delego-desktop" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Select-Object -First 1
        if ($found) { return $found }
        Start-Sleep -Milliseconds 500
    }
    Fail "no desktop runs from $Exe after $Seconds s"
}

# Stops every process started from $Dir (the desktop, Core and its worker).
function Stop-From([string]$Dir) {
    $prefix = $Dir.TrimEnd("\") + "\"
    Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $deadline) {
        $left = Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) }
        if (-not $left) { return }
        Start-Sleep -Milliseconds 200
    }
    Fail "processes from $Dir did not stop"
}

# Writes $Value as JSON to $Path (UTF-8, no byte order mark: ctl reads it as a task file).
function Write-Json([string]$Path, $Value) {
    [IO.File]::WriteAllText($Path, ($Value | ConvertTo-Json -Depth 12), (New-Object Text.UTF8Encoding $false))
}
