# Runs the fixture recorder with a key taken from Windows Credential Manager (M0 T0.10).
# The key is read into this process's environment only for the recorder child process, never
# printed, and removed when the recorder finishes.
#
# Usage:
#   ...\record-with-stored-key.ps1 -Target delego/provider/gemini -BaseUrl <url> -ListModels
#   ...\record-with-stored-key.ps1 -Target delego/provider/gemini -BaseUrl <url> -Provider gemini -Model <id> [-DelayMs 6000]
param(
    [Parameter(Mandatory = $true)][string]$Target,
    [Parameter(Mandatory = $true)][string]$BaseUrl,
    [string]$Provider,
    [string]$Model,
    [int]$DelayMs = 0,
    [int]$Attempts = 1,
    [int]$BackoffMs = 15000,
    [int]$TimeoutMs = 120000,
    [string]$Only,
    [switch]$ListModels
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class DelegoCredential {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct CREDENTIAL {
        public int Flags; public int Type; public string TargetName; public string Comment;
        public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
        public int Persist; public int AttributeCount; public IntPtr Attributes;
        public string TargetAlias; public string UserName;
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CredRead(string target, int type, int flags, out IntPtr credential);
    [DllImport("advapi32.dll")]
    private static extern void CredFree(IntPtr credential);
    // Generic credential (type 1). Returns null when it does not exist.
    public static string Read(string target) {
        IntPtr pointer;
        if (!CredRead(target, 1, 0, out pointer)) return null;
        try {
            CREDENTIAL c = (CREDENTIAL)Marshal.PtrToStructure(pointer, typeof(CREDENTIAL));
            if (c.CredentialBlobSize == 0) return "";
            return Marshal.PtrToStringUni(c.CredentialBlob, c.CredentialBlobSize / 2);
        } finally { CredFree(pointer); }
    }
}
"@

$key = [DelegoCredential]::Read($Target)
if ([string]::IsNullOrEmpty($key)) { throw "No credential '$Target' in Windows Credential Manager; run save-key.ps1 first." }

$recorder = Join-Path $PSScriptRoot "record.mjs"
$env:DELEGO_RECORD_KEY = $key
$key = $null
try {
    if ($ListModels) {
        & node $recorder --list-models --base-url $BaseUrl --key-env DELEGO_RECORD_KEY
    } else {
        $arguments = @($recorder, "--protocol", "openai-chat", "--provider", $Provider, "--base-url", $BaseUrl,
            "--model", $Model, "--key-env", "DELEGO_RECORD_KEY", "--delay-ms", "$DelayMs",
            "--attempts", "$Attempts", "--backoff-ms", "$BackoffMs", "--timeout-ms", "$TimeoutMs")
        if ($Only) { $arguments += @("--only", $Only) }
        & node @arguments
    }
    exit $LASTEXITCODE
} finally {
    Remove-Item Env:DELEGO_RECORD_KEY -ErrorAction SilentlyContinue
}
