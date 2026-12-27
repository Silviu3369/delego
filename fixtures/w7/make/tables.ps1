# Makes W7's tables with several lines in a cell, one PDF each by Edge, Word and Excel (M10 T10.6).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File fixtures\w7\make\tables.ps1 -Out <empty folder>
#
# As make.ps1 does, it opens no window, touches no open document, and leaves the new files in -Out,
# which must be a folder whose path names no one. This file is ASCII only.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$source = Get-Content -Raw -Encoding UTF8 "$here\..\tables\tables.json" | ConvertFrom-Json
New-Item -ItemType Directory -Force $Out | Out-Null
$rows = $source.rows
$widths = 120, 30, 40, 130

$html = '<!doctype html><meta charset="utf-8"><title>Tables</title><style>@page{size:A4;margin:20mm}body{font:11pt Calibri}table{border-collapse:collapse;table-layout:fixed;margin-bottom:14pt}td{vertical-align:top}td:nth-child(2),td:nth-child(3){text-align:right}</style>'
foreach ($table in $source.tables) {
    $border = if ($table.lines) { '1px solid #000' } else { 'none' }
    $align = if ($table.justified) { 'justify' } else { 'left' }
    $html += "<table style=`"width:$(($widths | Measure-Object -Sum).Sum)pt;text-align:$align`"><colgroup>" + (($widths | ForEach-Object { "<col style=`"width:${_}pt`">" }) -join '') + '</colgroup>'
    foreach ($row in $rows) { $html += '<tr>' + (($row | ForEach-Object { "<td style=`"border:$border;padding:$($table.room)pt`">$_</td>" }) -join '') + '</tr>' }
    $html += '</table>'
}
[IO.File]::WriteAllText("$Out\tables-edge.html", $html)
$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
$address = 'file:///' + ("$Out\tables-edge.html" -replace '\\', '/')
Start-Process $edge -Wait -WindowStyle Hidden -ArgumentList '--headless', '--disable-gpu', '--no-first-run', "--user-data-dir=`"$Out\profile`"", '--no-pdf-header-footer', "--print-to-pdf=`"$Out\tables-edge.pdf`"", $address

$word = New-Object -ComObject Word.Application
try {
    $word.Visible = $false; $word.DisplayAlerts = 0
    $doc = $word.Documents.Add()
    $doc.PageSetup.PageWidth = 595.3; $doc.PageSetup.PageHeight = 841.9
    $doc.Styles.Item('Normal').Font.Name = 'Calibri'; $doc.Styles.Item('Normal').Font.Size = 11
    foreach ($spec in $source.tables) {
        $table = $doc.Tables.Add($doc.Range($doc.Content.End - 1, $doc.Content.End - 1), $rows.Count, 4)
        $table.AllowAutoFit = $false
        if ($spec.lines) { $table.Style = 'Table Grid' }
        $table.Range.ParagraphFormat.SpaceAfter = 0; $table.Range.ParagraphFormat.LineSpacingRule = 0
        $table.LeftPadding = [single]$spec.room; $table.RightPadding = [single]$spec.room
        for ($j = 0; $j -lt 4; $j++) { $table.Columns.Item($j + 1).Width = $widths[$j] }
        for ($i = 0; $i -lt $rows.Count; $i++) {
            for ($j = 0; $j -lt 4; $j++) {
                $range = $table.Cell($i + 1, $j + 1).Range
                $range.Text = $rows[$i][$j]
                $range.ParagraphFormat.Alignment = $(if ($j -in 1, 2) { 2 } elseif ($spec.justified) { 3 } else { 0 })
            }
        }
        $doc.Content.InsertParagraphAfter()
    }
    $doc.RemoveDocumentInformation(8); $doc.RemoveDocumentInformation(4)
    $doc.ExportAsFixedFormat("$Out\tables-word.pdf", 17, $false, 0, 0, 1, 1, 0, $false, $true, 0, $true, $true, $false)
    $doc.Close([ref]0)
} finally { $word.Quit([ref]0); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($word) }

$excel = New-Object -ComObject Excel.Application
try {
    $excel.Visible = $false; $excel.DisplayAlerts = $false
    $book = $excel.Workbooks.Add(-4167); $sheet = $book.Worksheets.Item(1)
    # In widths of a digit. Excel's cells have no room of their own to set.
    $letters = 20, 4, 6, 22
    for ($j = 0; $j -lt 4; $j++) { $sheet.Columns.Item($j + 1).ColumnWidth = $letters[$j] }
    $at = 1
    foreach ($spec in $source.tables) {
        for ($i = 0; $i -lt $rows.Count; $i++) {
            for ($j = 0; $j -lt 4; $j++) {
                $cell = $sheet.Cells.Item($at + $i, $j + 1)
                [void][__ComObject].InvokeMember('Formula', [Reflection.BindingFlags]::SetProperty, $null, $cell, @($rows[$i][$j]))
                $cell.WrapText = $true; $cell.VerticalAlignment = -4160
                if ($j -in 1, 2) { $cell.HorizontalAlignment = -4152 } elseif ($spec.justified) { $cell.HorizontalAlignment = -4130 }
                if ($spec.lines) { $cell.Borders.LineStyle = 1 }
            }
        }
        $at += $rows.Count + 1
    }
    [void]$sheet.Rows.AutoFit()
    $book.RemoveDocumentInformation(8); $book.RemovePersonalInformation = $true
    $sheet.ExportAsFixedFormat(0, "$Out\tables-excel.pdf", 0, $false, $true)
    $book.Close($false)
} finally { $excel.Quit(); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($excel) }
Get-ChildItem "$Out\*.pdf" | ForEach-Object { "$($_.Name) $($_.Length)" }
