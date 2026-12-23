# Makes all of W7's files again, with Word, Excel, LibreOffice and Edge (M10 T10.4).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File fixtures\w7\make\make.ps1 -LibreOffice <its program folder> [-Out <folder>] [-Skip Office]
#
# It opens no window, and changes nothing in fixtures\: the new files are left in -Out, for a person to compare
# and copy. Another version of a program writes other bytes, and a PDF's lines may break elsewhere,
# so a file taken from here needs its truth checked again (README.md).
param([Parameter(Mandatory)][string]$LibreOffice, [string]$Out = "$env:PUBLIC\w7-make", [string]$Skip = '')
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$source = Get-Content -Raw -Encoding UTF8 "$here\..\source.json" | ConvertFrom-Json
New-Item -ItemType Directory -Force "$Out\pictures", "$Out\profiles" | Out-Null

Add-Type -AssemblyName System.Drawing
function New-Picture([string]$name, [int]$width, [int]$height, [string[]]$lines, [int]$size) {
    $bitmap = New-Object Drawing.Bitmap $width, $height, ([Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.Clear([Drawing.Color]::White); $graphics.TextRenderingHint = 'SingleBitPerPixelGridFit'
    $graphics.DrawRectangle([Drawing.Pens]::Black, 4, 4, $width - 9, $height - 9)
    $font = New-Object Drawing.Font 'Georgia', $size, ([Drawing.GraphicsUnit]::Pixel)
    for ($i = 0; $i -lt $lines.Count; $i++) { $graphics.DrawString($lines[$i], $font, [Drawing.Brushes]::Black, 30, 30 + $i * $size * 2) }
    $small = $bitmap.Clone((New-Object Drawing.Rectangle 0, 0, $width, $height), [Drawing.Imaging.PixelFormat]::Format1bppIndexed)
    $small.Save("$Out\pictures\$name.png", [Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose(); $small.Dispose(); $bitmap.Dispose()
}
New-Picture 'calendar' 480 240 @('January', 'February', 'March') 26
New-Picture 'signatures' 620 800 @('Signed for both sides', 'on 1 November 2024') 30
New-Picture 'scan-1' 827 1169 @('Agreement', 'This text is only in a picture.') 28
New-Picture 'scan-2' 827 1169 @('Second page', 'Also only a picture.') 28

node "$here\inputs.mjs" $Out
if ($LASTEXITCODE -ne 0) { throw 'inputs.mjs failed' }

$jobs = @()
if ($Skip -ne 'Office') {
    $jobs += Start-Process powershell -PassThru -WindowStyle Hidden -RedirectStandardOutput "$Out\office.log" -RedirectStandardError "$Out\office.err" -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$here\office.ps1`"", '-Out', "`"$Out`""
}

$profile = 'file:///' + ("$Out\profiles\libreoffice" -replace '\\', '/')
function Convert-File([string]$inputs, [string]$to) {
    $files = @(Get-ChildItem "$Out\inputs\$inputs" | ForEach-Object { "`"$($_.FullName)`"" })
    $p = Start-Process "$LibreOffice\soffice.com" -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput "$Out\libreoffice.log" -ArgumentList (@("-env:UserInstallation=$profile", '--headless', '--convert-to', "`"$to`"", '--outdir', "`"$Out`"") + $files)
    if ($p.ExitCode -ne 0) { throw "LibreOffice: $inputs" }
}
$by = $source.documents | Where-Object made_by -eq 'LibreOffice'
foreach ($kind in 'docx', 'pdf') {
    New-Item -ItemType Directory -Force "$Out\inputs\$kind" | Out-Null
    $by | Where-Object { $_.file -like "*.$kind" -and -not $_.variant } | ForEach-Object { Move-Item -Force "$Out\inputs\$($_.file -replace "\.$kind$", '.fodt')" "$Out\inputs\$kind" }
    Convert-File "$kind\*.fodt" $kind
}
Convert-File '*.fods' 'xlsx'
$pdf = 'pdf:writer_pdf_Export:'
Convert-File 'contract-merrow-systems.fodt' ($pdf + '{\"RestrictPermissions\":{\"type\":\"boolean\",\"value\":\"true\"},\"PermissionPassword\":{\"type\":\"string\",\"value\":\"owner-w7\"},\"Printing\":{\"type\":\"long\",\"value\":\"0\"}}')
Convert-File 'contract-password.fodt' ($pdf + '{\"EncryptFile\":{\"type\":\"boolean\",\"value\":\"true\"},\"DocumentOpenPassword\":{\"type\":\"string\",\"value\":\"open-w7\"}}')

$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
foreach ($html in Get-ChildItem "$Out\inputs\*.html") {
    $address = 'file:///' + ($html.FullName -replace '\\', '/')
    $p = Start-Process $edge -Wait -PassThru -WindowStyle Hidden -ArgumentList '--headless', '--disable-gpu', '--no-first-run', "--user-data-dir=`"$Out\profiles\edge`"", '--no-pdf-header-footer', "--print-to-pdf=`"$Out\$($html.BaseName).pdf`"", $address
}
$jobs | ForEach-Object { $_.WaitForExit() }
if (Test-Path "$Out\office.log") { Get-Content "$Out\office.log", "$Out\office.err" }
$wanted = @($source.documents.file) + @($source.workbooks.file) + @($source.refused.file)
$absent = $wanted | Where-Object { -not (Test-Path "$Out\$_") }
Write-Output "$($wanted.Count - @($absent).Count) of $($wanted.Count) files made in $Out"
if ($absent) { Write-Output "missing: $absent"; exit 1 }
