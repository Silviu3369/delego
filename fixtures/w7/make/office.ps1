# Makes W7's Word and Excel files from source.json, with Word and Excel themselves (M10 T10.4).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File fixtures\w7\make\office.ps1 -Out <empty folder> [-Only <file name>]
#
# It starts a Word and an Excel of its own, without a window, and touches no open document. Office
# writes its user's name and the folder it saves to into a file, so both are taken out, and -Out must
# be a folder whose path names no one. tests/w7_fixtures.rs checks every file for what is left.
# This file is ASCII only: Windows PowerShell 5.1 reads it in the computer's own code page.
param([Parameter(Mandatory)][string]$Out, [string]$Only = '*')
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$source = Get-Content -Raw -Encoding UTF8 "$here\..\source.json" | ConvertFrom-Json
$w5 = "$here\..\..\w5\documents"
$missing = [Type]::Missing
New-Item -ItemType Directory -Force $Out | Out-Null

function Read-W5File([string]$document, [int]$version, [string]$extension) {
    $name = if ($version -eq 1) { "$document.$extension" } else { "$document.v$version.$extension" }
    [IO.File]::ReadAllText("$w5\$name", [Text.Encoding]::UTF8)
}

function Get-Runs($block, [string[]]$passages) {
    if ($block.runs) { return @($block.runs | ForEach-Object { if ($_ -is [string]) { [pscustomobject]@{ text = $_ } } else { $_ } }) }
    $text = if ($null -ne $block.w5) { $passages[$block.w5] -replace '^# ', '' } elseif ($block.heading) { $block.heading } else { $block.p }
    @([pscustomobject]@{ text = $text })
}

# Word's own signs for an optional and a no-break hyphen.
function ConvertTo-WordText([string]$text) { $text.Replace([char]0xAD, [char]31).Replace([char]0x2011, [char]30) }

function Add-End($doc) { $r = $doc.Content; $r.Collapse(0); $r }

function Add-WordParagraph($doc, $runs, [string]$style) {
    $start = $doc.Content.End - 1
    foreach ($run in $runs) {
        $r = $doc.Range($doc.Content.End - 1, $doc.Content.End - 1)
        $text = @($run.text, $run.deleted, $run.hidden, $run.link, $run.on | Where-Object { $_ })[0]
        if ($text) { $r.InsertAfter((ConvertTo-WordText $text)) }
        $run | Add-Member -Force -NotePropertyName range -NotePropertyValue $r
    }
    $paragraph = $doc.Range($start, $doc.Content.End - 1)
    $paragraph.Style = $style
    $reversed = @($runs); [array]::Reverse($reversed)
    foreach ($run in $reversed) {
        if ($run.hidden) { $run.range.Font.Hidden = 1 }
        if ($run.link) { [void]$doc.Hyperlinks.Add($run.range, $run.to) }
        if ($run.footnote) { $after = $run.range.Duplicate; $after.Collapse(0); $doc.Footnotes.Add($after).Range.Text = $run.footnote }
        if ($run.comment) { $c = $doc.Comments.Add($run.range); $c.Range.Text = $run.comment; $c.Author = 'Reader'; $c.Initial = 'R' }
        if ($run.deleted) { $doc.TrackRevisions = $true; [void]$run.range.Delete(); $doc.TrackRevisions = $false }
        if ($run.inserted) { $doc.TrackRevisions = $true; $run.range.InsertAfter($run.inserted); $doc.TrackRevisions = $false }
    }
    $doc.Range($start, $doc.Content.End - 1)
}

function Close-Paragraph($doc) {
    $doc.Content.InsertParagraphAfter()
    $r = $doc.Range($doc.Content.End - 1, $doc.Content.End - 1)
    $r.Style = 'Normal'; $r.ListFormat.RemoveNumbers(); $r.Font.Reset()
}

function Add-Field($doc, $range, [string]$text) {
    foreach ($piece in [regex]::Split($text, '(\{PAGES?\})')) {
        $r = $range.Duplicate; $r.Collapse(0)
        if ($r.Start -eq $range.StoryLength) { [void]$r.Move(1, -1) }
        $r = $range.Paragraphs(1).Range; [void]$r.MoveEnd(1, -1); $r.Collapse(0)
        if ($piece -eq '{PAGE}') { [void]$doc.Fields.Add($r, 33) } elseif ($piece -eq '{PAGES}') { [void]$doc.Fields.Add($r, 26) } elseif ($piece) { $r.InsertAfter($piece) }
    }
}

function New-WordDocument($word, $item, $passages) {
    $doc = $word.Documents.Add()
    $doc.PageSetup.PageWidth = 595.3; $doc.PageSetup.PageHeight = 841.9
    $doc.Styles.Item('Normal').Font.Name = 'Calibri'; $doc.Styles.Item('Normal').Font.Size = 11
    $doc.Styles.Item('Normal').LanguageID = 2057
    foreach ($level in 1, 2) { $doc.Styles.Item("Heading $level").Font.Name = 'Georgia'; $doc.Styles.Item("Heading $level").Font.Size = 18 - 3 * $level }
    if ($item.hyphenated) { $doc.AutoHyphenation = $true; $doc.HyphenationZone = 8; $doc.Styles.Item('Normal').ParagraphFormat.Alignment = 3 }
    if ($item.columns) { [void]$doc.PageSetup.TextColumns.SetCount($item.columns); $doc.Styles.Item('Normal').ParagraphFormat.KeepTogether = -1 }
    if ($item.header) { $doc.Sections(1).Headers(1).Range.Text = $item.header }
    if ($item.footer) { Add-Field $doc $doc.Sections(1).Footers(1).Range $item.footer }
    foreach ($block in $item.blocks) {
        if ($block.table) {
            $rows = $block.table.Count; $columns = $block.table[0].Count
            $table = $doc.Tables.Add($doc.Range($doc.Content.End - 1, $doc.Content.End - 1), $rows, $columns)
            $table.Style = 'Table Grid'
            for ($i = 0; $i -lt $rows; $i++) { for ($j = 0; $j -lt $columns; $j++) { $table.Cell($i + 1, $j + 1).Range.Text = $block.table[$i][$j] } }
            if ($block.white_header) { $table.Rows(1).Shading.BackgroundPatternColor = 0x5B2E0B; $table.Rows(1).Range.Font.Color = 0xFFFFFF; $table.Rows(1).Range.Font.Bold = 1 }
            Close-Paragraph $doc
        } elseif ($block.numbered -or $block.bullets) {
            $start = $doc.Content.End - 1
            $entries = @($block.numbered) + @($block.bullets) | Where-Object { $_ }
            $doc.Range($start, $start).InsertAfter(($entries -join "`r"))
            $list = $doc.Range($start, $doc.Content.End - 1)
            if ($block.numbered) { $list.ListFormat.ApplyNumberDefault() } else { $list.ListFormat.ApplyBulletDefault() }
            Close-Paragraph $doc
        } elseif ($block.page_break) {
            $doc.Range($doc.Content.End - 1, $doc.Content.End - 1).InsertBreak(7)
        } elseif ($block.picture) {
            $picture = $doc.InlineShapes.AddPicture("$Out\pictures\$($block.picture).png", $false, $true, $doc.Range($doc.Content.End - 1, $doc.Content.End - 1))
            $picture.AlternativeText = ''
            Close-Paragraph $doc
        } else {
            $runs = Get-Runs $block $passages
            $heading = $block.heading -or ($null -ne $block.w5 -and $passages[$block.w5].StartsWith('# '))
            $level = if ($block.level) { $block.level } else { 1 }
            $range = Add-WordParagraph $doc $runs $(if ($heading) { "Heading $level" } else { 'Normal' })
            if ($block.text_box) { $box = $doc.Shapes.AddTextbox(1, 330, 20, 150, 44, $range); $box.TextFrame.TextRange.Text = $block.text_box }
            Close-Paragraph $doc
        }
    }
    # A section that ends on the same page fills its columns evenly.
    if ($item.columns) { $doc.Range($doc.Content.End - 1, $doc.Content.End - 1).InsertBreak(3) }
    [void]$doc.Fields.Update()
    # Its properties, then the names Word writes while saving.
    $doc.RemoveDocumentInformation(8); $doc.RemoveDocumentInformation(4)
    $doc
}

function Save-Word($doc, [string]$path, [int]$format) { $doc.SaveAs2([ref]$path, [ref]$format) }

function Get-Serial([string]$text, [int]$from) {
    $time = [datetime]::Parse($text, [Globalization.CultureInfo]::InvariantCulture)
    $first = if ($from -eq 1904) { [datetime]'1904-01-01' } else { [datetime]'1899-12-30' }
    ($time - $first).TotalDays
}

# Set by reflection: PowerShell remembers the type of the first value it gave a cell and refuses others.
function Set-Value($cell, $value) { [void][__ComObject].InvokeMember('Value2', [Reflection.BindingFlags]::SetProperty, $null, $cell, @($value)) }

function Set-Cell($cell, $value, [int]$from) {
    if ($null -eq $value -or ($value -is [string] -and $value -eq '')) { return }
    if ($value -is [string]) { $cell.NumberFormat = '@'; Set-Value $cell ($value); $cell.NumberFormat = 'General'; return }
    if ($value -is [ValueType]) { Set-Value $cell ([double]$value); return }
    if ($value.format) { $cell.NumberFormat = $value.format }
    if ($null -ne $value.number) { Set-Value $cell ([double]$value.number) }
    elseif ($value.formula) { $cell.Formula = '=' + $value.formula }
    elseif ($value.date) { Set-Value $cell (Get-Serial $value.date $from) }
    elseif ($null -ne $value.bool) { Set-Value $cell ([bool]$value.bool) }
    else { Set-Value $cell ($value.text) }
}

function New-Workbook($excel, $item) {
    $from = if ($item.dates_from) { $item.dates_from } else { 1900 }
    $book = $excel.Workbooks.Add(-4167)
    if ($from -eq 1904) { $book.Date1904 = $true }
    $index = 0
    foreach ($spec in $item.sheets) {
        $index++
        $sheet = if ($index -eq 1) { $book.Worksheets.Item(1) } else { $book.Worksheets.Add($missing, $book.Worksheets.Item($book.Worksheets.Count)) }
        $sheet.Name = $spec.name
        $rows = New-Object System.Collections.ArrayList
        if ($spec.w5) {
            $lines = (Read-W5File $spec.w5.document $spec.w5.version 'csv').TrimEnd("`n").Split("`n")
            for ($i = 0; $i -lt $lines.Count; $i++) {
                $cells = New-Object System.Collections.ArrayList; $cells.AddRange($lines[$i].Split(','))
                foreach ($column in $spec.add_columns) {
                    if ($i -eq 0) { [void]$cells.Add($column.name) }
                    elseif ($column.type -eq 'date') { [void]$cells.Add([pscustomobject]@{ date = $column.values[$i - 1]; format = $column.format }) }
                    else { [void]$cells.Add([pscustomobject]@{ number = $column.values[$i - 1]; format = $column.format }) }
                }
                if ($spec.hidden_column) {
                    $at = [array]::IndexOf($lines[0].Split(','), $spec.hidden_column.before)
                    $cells.Insert($at, $(if ($i -eq 0) { $spec.hidden_column.name } else { $spec.hidden_column.values[$i - 1] }))
                }
                [void]$rows.Add($cells)
            }
        } else { foreach ($row in $spec.rows) { [void]$rows.Add($row) } }
        $first = 1
        if ($spec.merged_title) { $sheet.Range('A1:G1').Merge(); $sheet.Range('A1').Value2 = $spec.merged_title; $first = 3 }
        $shown = $rows.Count
        foreach ($row in $spec.hidden_rows) { [void]$rows.Add($row) }
        for ($i = 0; $i -lt $rows.Count; $i++) { for ($j = 0; $j -lt $rows[$i].Count; $j++) { Set-Cell $sheet.Cells.Item($first + $i, $j + 1) $rows[$i][$j] $from } }
        [void]$sheet.Columns.AutoFit()
        for ($i = $shown; $i -lt $rows.Count; $i++) { $sheet.Rows.Item($first + $i).Hidden = $true }
        if ($spec.hidden_column) { $sheet.Columns.Item($at + 1).Hidden = $true }
        if ($spec.white_header) { $head = $sheet.Range($sheet.Cells.Item($first, 1), $sheet.Cells.Item($first, $rows[0].Count)); $head.Interior.Color = 0x5B2E0B; $head.Font.ThemeColor = 1; $head.Font.Bold = $true }
        if ($spec.comment) { [void]$sheet.Range('A:A').Find($spec.comment.on).AddComment($spec.comment.text) }
    }
    foreach ($spec in $item.sheets) { if ($spec.hidden) { $book.Worksheets.Item($spec.name).Visible = $(if ($spec.hidden -eq 'hidden') { 0 } else { 2 }) } }
    $excel.Calculate()
    $book.Worksheets.Item(1).Activate()
    $book.RemoveDocumentInformation(8); $book.RemovePersonalInformation = $true
    $book
}

$documents = @($source.documents | Where-Object { $_.made_by -eq 'Word' -and $_.file -like $Only })
$books = @($source.workbooks | Where-Object { $_.made_by -eq 'Excel' -and $_.file -like $Only })
$refused = @($source.refused | Where-Object { $_.file -like $Only })

if ($documents -or ($refused | Where-Object made_by -eq 'Word')) {
    $word = New-Object -ComObject Word.Application
    try {
        $word.Visible = $false; $word.DisplayAlerts = 0
        foreach ($item in $documents) {
            $passages = (Read-W5File $item.w5.document $item.w5.version 'md').TrimEnd("`n") -split "`n`n"
            $doc = New-WordDocument $word $item $passages
            $path = "$Out\$($item.file)"
            if ($item.file -like '*.pdf') { $doc.ExportAsFixedFormat($path, 17, $false, 0, 0, 1, 1, 0, $false, $true, 0, $true, $true, $false) }
            else { Save-Word $doc $path $(if ($item.variant -eq 'strict') { 24 } else { 16 }) }
            $doc.Close([ref]0); Write-Output "Word: $($item.file)"
        }
        foreach ($item in ($refused | Where-Object made_by -eq 'Word')) {
            $doc = New-WordDocument $word ([pscustomobject]@{ blocks = @([pscustomobject]@{ p = 'This text must not be read. CANARY-REFUSED' }) }) @()
            $path = "$Out\$($item.file)"
            switch ($item.file) {
                'contract-password.docx' { $doc.Password = 'open-w7'; Save-Word $doc $path 16 }
                'notes-old.docx' { Save-Word $doc "$path.doc" 0 }
                'notes-macro.docx' { Save-Word $doc "$path.docm" 13 }
            }
            $doc.Close([ref]0)
            Get-ChildItem "$path.doc*" | Where-Object Name -ne $item.file | ForEach-Object { Move-Item -Force $_.FullName $path }
            Write-Output "Word: $($item.file)"
        }
    } finally { $word.Quit([ref]0); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($word) }
}

if ($books -or ($refused | Where-Object made_by -eq 'Excel')) {
    $excel = New-Object -ComObject Excel.Application
    try {
        $excel.Visible = $false; $excel.DisplayAlerts = $false
        foreach ($item in $books) {
            $book = New-Workbook $excel $item
            $book.SaveAs("$Out\$($item.file)", 51); $book.Close($false); Write-Output "Excel: $($item.file)"
        }
        foreach ($item in ($refused | Where-Object made_by -eq 'Excel')) {
            $book = New-Workbook $excel ([pscustomobject]@{ sheets = @([pscustomobject]@{ name = 'Stock'; rows = @(, @('This text must not be read. CANARY-REFUSED')) }) })
            $path = "$Out\$($item.file)"
            if ($item.file -eq 'servers-password.xlsx') { $book.SaveAs($path, 51, 'open-w7') } else { $book.SaveAs("$path.xls", 56) }
            $book.Close($false)
            if (Test-Path "$path.xls") { Move-Item -Force "$path.xls" $path }
            Write-Output "Excel: $($item.file)"
        }
    } finally { $excel.Quit(); [void][Runtime.InteropServices.Marshal]::ReleaseComObject($excel) }
}
