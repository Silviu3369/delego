# Prints W7's page of colours that go over into one another, as a PDF by Edge (M10 T10.6).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File fixtures\w7\make\colours.ps1 -Out <empty folder>
#
# As make.ps1 does, it opens no window and leaves the new file in -Out, which must be a folder whose
# path names no one. This file is ASCII only.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item "$here\colours.html" "$Out\colours.html"
$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
$address = 'file:///' + ("$Out\colours.html" -replace '\\', '/')
Start-Process $edge -Wait -WindowStyle Hidden -ArgumentList '--headless', '--disable-gpu', '--no-first-run', "--user-data-dir=`"$Out\profile`"", '--no-pdf-header-footer', "--print-to-pdf=`"$Out\colours-edge.pdf`"", $address
Get-ChildItem "$Out\*.pdf" | ForEach-Object { "$($_.Name) $($_.Length)" }
