# Asks for an API key without showing it and stores it in Windows Credential Manager
# (M0 T0.10; ADR-021 since M2 T2.1). The key never appears on screen, in a file, in the repository,
# in chat, or on a command line.
#
# The credential is a generic credential kept on this computer only (CRED_PERSIST_LOCAL_MACHINE,
# never roamed), stored as UTF-16 text, the format Delego reads (ADR-021).
#
# Usage:     powershell -NoProfile -ExecutionPolicy Bypass -File tools\fixture-recorder\save-key.ps1 -Target delego/provider/gemini
# Self-test: powershell -NoProfile -ExecutionPolicy Bypass -File tools\fixture-recorder\save-key.ps1 -SelfTest
# Remove a key later in Control Panel > Credential Manager > Windows Credentials, or: cmdkey /delete:delego/provider/gemini
param(
    [string]$Target,
    [switch]$SelfTest
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class DelegoCredential {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CREDENTIAL {
        public int Flags; public int Type; public string TargetName; public string Comment;
        public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
        public int Persist; public int AttributeCount; public IntPtr Attributes;
        public string TargetAlias; public string UserName;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CREDENTIAL_OUT {
        public int Flags; public int Type; public IntPtr TargetName; public IntPtr Comment;
        public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
        public int Persist; public int AttributeCount; public IntPtr Attributes;
        public IntPtr TargetAlias; public IntPtr UserName;
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredWrite(ref CREDENTIAL credential, int flags);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredRead(string target, int type, int flags, out IntPtr credential);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredDelete(string target, int type, int flags);
    [DllImport("advapi32.dll")]
    static extern void CredFree(IntPtr buffer);

    const int GENERIC = 1;
    const int PERSIST_LOCAL_MACHINE = 2;

    // Writes the secret as UTF-16 bytes; the byte copy is zeroed afterwards.
    public static void Write(string target, string secret) {
        byte[] bytes = System.Text.Encoding.Unicode.GetBytes(secret);
        if (bytes.Length > 2560) throw new ArgumentException("a credential holds at most 2560 bytes");
        IntPtr blob = Marshal.AllocHGlobal(Math.Max(bytes.Length, 1));
        try {
            Marshal.Copy(bytes, 0, blob, bytes.Length);
            var credential = new CREDENTIAL {
                Type = GENERIC, TargetName = target, CredentialBlobSize = bytes.Length,
                CredentialBlob = blob, Persist = PERSIST_LOCAL_MACHINE, UserName = "delego"
            };
            if (!CredWrite(ref credential, 0)) {
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            }
        } finally {
            for (int i = 0; i < bytes.Length; i++) { Marshal.WriteByte(blob, i, 0); bytes[i] = 0; }
            Marshal.FreeHGlobal(blob);
        }
    }

    // Persistence and size only, for the self-test; "missing" if there is no such credential.
    public static string Describe(string target) {
        IntPtr p;
        if (!CredRead(target, GENERIC, 0, out p)) return "missing";
        try {
            var c = (CREDENTIAL_OUT)Marshal.PtrToStructure(p, typeof(CREDENTIAL_OUT));
            return "persist=" + c.Persist + " bytes=" + c.CredentialBlobSize;
        } finally { CredFree(p); }
    }

    public static string ReadForSelfTest(string target) {
        IntPtr p;
        if (!CredRead(target, GENERIC, 0, out p)) return null;
        try {
            var c = (CREDENTIAL_OUT)Marshal.PtrToStructure(p, typeof(CREDENTIAL_OUT));
            return Marshal.PtrToStringUni(c.CredentialBlob, c.CredentialBlobSize / 2);
        } finally { CredFree(p); }
    }

    public static bool Delete(string target) { return CredDelete(target, GENERIC, 0); }

    // Whether the credential reads back as `secret`, compared byte by byte where Windows keeps
    // it; the expected bytes are zeroed afterwards. Never returns the secret.
    public static bool Matches(string target, string secret) {
        byte[] expected = System.Text.Encoding.Unicode.GetBytes(secret);
        IntPtr p;
        try {
            if (!CredRead(target, GENERIC, 0, out p)) return false;
            try {
                var c = (CREDENTIAL_OUT)Marshal.PtrToStructure(p, typeof(CREDENTIAL_OUT));
                bool same = c.CredentialBlobSize == expected.Length;
                for (int i = 0; same && i < expected.Length; i++) {
                    same = Marshal.ReadByte(c.CredentialBlob, i) == expected[i];
                }
                return same;
            } finally { CredFree(p); }
        } finally {
            for (int i = 0; i < expected.Length; i++) { expected[i] = 0; }
        }
    }

    // Writes and confirms it (M5 T5.2, ideas.md I-11): Windows can lose a write made while other
    // programs change credentials, so it must read back as written three times in a row within
    // 250 ms; otherwise it is written once more; still not, an error. As Delego does
    // (delego_win::credentials::write_confirmed).
    public static void WriteConfirmed(string target, string secret) {
        for (int attempt = 0; attempt < 2; attempt++) {
            Write(target, secret);
            DateTime deadline = DateTime.UtcNow.AddMilliseconds(250);
            int inARow = 0;
            while (true) {
                if (Matches(target, secret)) {
                    inARow++;
                    if (inARow >= 3) return;
                } else {
                    inARow = 0;
                }
                if (DateTime.UtcNow >= deadline) break;
                System.Threading.Thread.Sleep(10);
            }
        }
        throw new InvalidOperationException("Windows did not keep it: it did not read back as written, even when written again");
    }
}
'@

if ($SelfTest) {
    # Uses a fake value; never a real key.
    $name = "delego/test/save-key-selftest-$PID"
    $value = "fake-key-for-the-self-test-123"
    [DelegoCredential]::WriteConfirmed($name, $value)
    $meta = [DelegoCredential]::Describe($name)
    $back = [DelegoCredential]::ReadForSelfTest($name)
    [void][DelegoCredential]::Delete($name)
    $gone = [DelegoCredential]::Describe($name)
    $expected = "persist=2 bytes=$($value.Length * 2)"
    if ($meta -ne $expected -or $back -ne $value -or $gone -ne "missing") {
        Write-Host "save-key self-test FAILED: $meta / round trip $($back -eq $value) / after delete $gone"
        exit 1
    }
    Write-Host "save-key self-test passed: $meta, round trip ok, deleted"
    exit 0
}

if ([string]::IsNullOrEmpty($Target)) { throw "pass -Target delego/provider/<name> (a provider's key) or delego/account/<name> (an account's token)" }

$Host.UI.RawUI.WindowTitle = "Delego - cheie API"
Write-Host ""
Write-Host "  Delego: cheia API se salveaza in Windows Credential Manager ca '$Target'." -ForegroundColor Cyan
Write-Host "  Lipeste cheia (Ctrl+V sau click dreapta) si apasa Enter."
Write-Host "  Pe ecran nu apare nimic cand lipesti; e normal."
Write-Host ""
$secure = Read-Host -AsSecureString "  Cheia"
$bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
try {
    $plain = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr).Trim()
    if ([string]::IsNullOrEmpty($plain)) {
        Write-Host "  Nu ai introdus nimic; nu am salvat nimic." -ForegroundColor Yellow
        Start-Sleep -Seconds 4
        exit 1
    }
    try {
        [DelegoCredential]::WriteConfirmed($Target, $plain)
    } catch {
        $plain = $null
        Write-Host ""
        Write-Host "  Windows nu a pastrat cheia (nu se citeste inapoi la fel). Nu se foloseste nimic; incearca din nou." -ForegroundColor Yellow
        Start-Sleep -Seconds 6
        exit 1
    }
    $plain = $null
} finally {
    [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)
}
Write-Host ""
Write-Host "  Salvat (doar pe acest calculator). Fereastra se inchide singura." -ForegroundColor Green
Start-Sleep -Seconds 3
