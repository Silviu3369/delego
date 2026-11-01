# Asks for an API key without showing it and stores it in Windows Credential Manager (M0 T0.10).
# The key never appears on screen, in a file, in the repository or in chat.
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File tools\fixture-recorder\save-key.ps1 -Target delego/provider/gemini
# Remove it later with: cmdkey /delete:delego/provider/gemini
param([Parameter(Mandatory = $true)][string]$Target)
$ErrorActionPreference = 'Stop'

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
    & cmdkey.exe "/generic:$Target" "/user:delego" "/pass:$plain" | Out-Null
    $plain = $null
    if ($LASTEXITCODE -ne 0) { throw "cmdkey a esuat (cod $LASTEXITCODE)" }
} finally {
    [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)
}
Write-Host ""
Write-Host "  Salvat. Fereastra se inchide singura." -ForegroundColor Green
Start-Sleep -Seconds 3
