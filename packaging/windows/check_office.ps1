# Opens the files Symphony Canvas makes with the real Excel, Word and PowerPoint on this PC.
#
#   powershell -File packaging\windows\check_office.ps1 [-Pdf] [-Keep] [-Dir <folder>]
#
# Forms are made by Excel and Word themselves, filled by the app's own code (an ignored
# test), and opened again: Excel's results are compared with the ones the app wrote into the
# file, and no place may be left unfilled. The programs run hidden, in instances of their
# own; files a person has open are not touched. Hanword (.hwpx) has no such check: open
# app.hwpx by hand.
#Requires -PSEdition Desktop
param([switch]$Pdf, [switch]$Keep, [string]$Dir)
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
if (-not $Dir) { $Dir = Join-Path $env:TEMP "symphony-office-$PID" }
New-Item -ItemType Directory -Force $Dir | Out-Null
$Dir = (Resolve-Path $Dir).Path
$script:bad = 0
function Write-Check([bool]$ok, [string]$what) {
    if (-not $ok) { $script:bad++ }
    Write-Output ("{0}  {1}" -f $(if ($ok) { 'ok  ' } else { 'FAIL' }), $what)
}
function Get-Hidden([string]$name) {
    $app = New-Object -ComObject "$name.Application"
    if ($name -ne 'PowerPoint') {
        $app.Visible = $false
        $app.AutomationSecurity = 3
    }
    if ($name -eq 'Excel') { $app.DisplayAlerts = $false }
    $app
}
function Close-App($app) {
    if ($null -eq $app) { return }
    try { $app.Quit() } catch { }
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($app)
    # A program stays while anything of it is held.
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()
}

# ── The forms ──
function New-ExcelForms {
    $excel = Get-Hidden Excel
    try {
        # A quote as forms are mostly made: one row for the items, the totals right under it.
        $book = $excel.Workbooks.Add()
        $s = $book.Worksheets.Item(1)
        $s.Name = '견적 1'
        $s.Range('A1:E1').Merge()
        $s.Range('A1').Value2 = '견적서 {{번호}}'
        $s.Range('A2').Value2 = '{{고객}} 귀하'
        $s.Range('E2').NumberFormat = 'yyyy-mm-dd'
        $s.Range('E2').Value2 = '{{일자}}'
        $s.Range('A4').Value2 = '품목'; $s.Range('B4').Value2 = '규격'
        $s.Range('C4').Value2 = '수량'; $s.Range('D4').Value2 = '단가'; $s.Range('E4').Value2 = '금액'
        $s.Range('A5:B5').Merge()
        $s.Range('A5').Value2 = '{{#항목}}{{품목}}'
        $s.Range('C5').Value2 = '{{수량}}'
        $s.Range('D5').Value2 = '{{단가}}{{/항목}}'
        $s.Range('D5:E9').NumberFormat = '#,##0'
        $s.Range('E5').Formula = '=IFERROR(ROUND(C5*D5,0),0)'
        $s.Range('F5').Formula = '=E5/SUM($E$5:$E$5)'
        $s.Range('A6').Value2 = '공급가액'; $s.Range('E6').Formula = '=SUM(E5:E5)'
        $s.Range('A7').Value2 = '부가세'; $s.Range('E7').Formula = '=ROUND(E6*부가세율,0)'
        $s.Range('A8').Value2 = '합계'; $s.Range('E8').Formula = '=E6+E7'
        $s.Range('A9').Formula = '="합계 "&E8&"원, 가장 큰 금액 "&MAX(E5:E5)&IF(COUNTA(A5:A5)>3," (여러 품목)","")'
        $s.Range('A10').Formula = '=SUMPRODUCT(C5:C5,D5:D5)-SUMIF(C5:C5,">10",E5:E5)+SUBTOTAL(9,E5:E8)'
        $s.Range('A11').Value2 = '비고: {{비고}}'
        $s.Range('H1').Value2 = 0.1
        [void]$book.Names.Add('부가세율', "='견적 1'!`$H`$1")
        $s.Range('A5:F5').Borders.LineStyle = 1
        $s.PageSetup.PrintArea = '$A$1:$F$11'
        $s.PageSetup.CenterHeader = '&14{{번호}} {{고객}}'
        [void]$s.Range('E5').FormatConditions.Add(2, 0, '=$E5>50000')
        $s.Range('E5').FormatConditions.Item(1).Font.Bold = $true
        [void]$s.Range('C5').Validation.Add(1, 1, 1, '1', '=$H$1*10000')
        [void]$s.Range('E8').AddComment('합계: {{담당}} 확인')
        $box = $s.Shapes.AddTextbox(1, 300, 200, 150, 40)
        $box.TextFrame2.TextRange.Text = "담당 {{담당}}`n번호 {{번호}}"
        $chart = $s.Shapes.AddChart2(201, 51, 20, 250, 250, 150).Chart
        $chart.SetSourceData($s.Range('E5:E6'))
        $chart.HasTitle = $true
        $chart.ChartTitle.Text = '{{고객}} 매출'
        $t = $book.Worksheets.Add([Type]::Missing, $s)
        $t.Name = '표지'
        $t.Range('B2').Formula = "='견적 1'!E8*2"
        $t.Range('B3').Formula = "=INDEX('견적 1'!A5:A8,1)"
        $book.SaveAs((Join-Path $Dir 'form_quote.xlsx'), 51)
        $book.Close($false)

        # A table's place joined over the form, words under it, and an Excel table to fill.
        $book = $excel.Workbooks.Add()
        $s = $book.Worksheets.Item(1)
        $s.Range('A1').Value2 = '{{본문}}'
        $s.Range('A3:D3').Merge()
        $s.Range('A3').Value2 = '{{표}}'
        $s.Range('A4:D4').Borders.LineStyle = 1
        $s.Range('A5').Value2 = '합계'; $s.Range('B5').Formula = '=SUM(B4:B4)'; $s.Range('C5').Formula = '=SUM(C4:C4)'
        $u = $book.Worksheets.Add([Type]::Missing, $s)
        $u.Name = '목록'
        $u.Range('A1').Value2 = '품목'; $u.Range('B1').Value2 = '{{번호}}'; $u.Range('C1').Value2 = '두 배'
        $u.Range('A2').Value2 = '{{#항목}}{{품목}}'; $u.Range('B2').Value2 = '{{수량}}{{/항목}}'
        [void]$u.ListObjects.Add(1, $u.Range('A1:C2'), $null, 1)
        $u.Range('C2').Formula = '=B2*2'
        $u.Range('E1').Formula = '=SUM(C2:C2)'
        $book.SaveAs((Join-Path $Dir 'form_table.xlsx'), 51)
        $book.Close($false)

        # A unit joins a number format that has words of its own (12-24, B1), and a gain with
        # its sign adds up with a loss (12-24, B2).
        $book = $excel.Workbooks.Add()
        $s = $book.Worksheets.Item(1)
        $s.Range('A1').NumberFormat = '#,##0;"△"#,##0'
        $s.Range('A1').Value2 = '₩{{손익}}'
        $s.Range('A2').NumberFormat = '"약 "#,##0'
        $s.Range('A2').Value2 = '{{어림}}'
        $s.Range('A3').Value2 = '{{증가}}'; $s.Range('A4').Value2 = '{{감소}}'
        $s.Range('A5').Formula = '=SUM(A3:A4)'; $s.Range('A6').Formula = '=COUNT(A3:A4)'
        $s.Range('A:A').ColumnWidth = 20
        $book.SaveAs((Join-Path $Dir 'form_units.xlsx'), 51)
        $book.Close($false)

        # Days counted from 1904.
        $book = $excel.Workbooks.Add()
        $book.Date1904 = $true
        $s = $book.Worksheets.Item(1)
        $s.Range('A1').NumberFormat = 'yyyy-mm-dd'
        $s.Range('A1').Value2 = '{{일자}}'
        $s.Range('B1').Formula = '=A1+1'
        $s.Range('B1').NumberFormat = 'yyyy-mm-dd'; $s.Range('A:B').ColumnWidth = 14
        $book.SaveAs((Join-Path $Dir 'form_1904.xlsx'), 51)
        $book.Close($false)
    } finally { Close-App $excel }
}
Write-Output 'making the forms: Excel'
New-ExcelForms

# Word is driven from Visual Basic: PowerShell reads the whole type library of what it is
# handed, one call to Word at a time, and every second run never came back from it.
Add-Type -Language VisualBasic @'
Option Strict Off
Imports System.Collections.Generic
Public Class WordCheck
    Private Shared Function Start() As Object
        Dim word As Object = Microsoft.VisualBasic.Interaction.CreateObject("Word.Application")
        word.Visible = False
        word.AutomationSecurity = 3
        word.DisplayAlerts = 0
        Return word
    End Function

    Public Shared Sub MakeForm(path As String)
        Dim word As Object = Start()
        Try
            Dim doc As Object = word.Documents.Add()
            Dim sel As Object = word.Selection
            sel.TypeText("{{고객}} 귀하")
            sel.TypeParagraph()
            sel.Font.Size = 9
            sel.TypeText("{{본문}}")
            sel.TypeParagraph()
            sel.Font.Size = 11
            Dim table As Object = doc.Tables.Add((sel.Range), 2, 3)
            table.Borders.Enable = 1
            Dim words As String() = {"품목", "수량", "메모", "{{#항목}}{{품목}}", "{{수량}}", "{{단가}}{{/항목}}"}
            For i As Integer = 0 To 5
                table.Cell(i \ 3 + 1, i Mod 3 + 1).Range.Text = words(i)
            Next
            sel.EndKey(6)
            sel.TypeParagraph()
            sel.TypeText("{{표}}")
            doc.Sections.Item(1).Headers.Item(1).Range.Text = "번호 {{번호}}"
            Dim box As Object = doc.Shapes.AddTextbox(1, 350, 20, 150, 40)
            box.TextFrame.TextRange.Text = "담당 {{담당}}"
            doc.SaveAs2((path), 16)
            doc.Close(0)
        Finally
            word.Quit(0)
        End Try
    End Sub

    ' Each file's words, tables and pages; its error if Word does not open it.
    Public Shared Function Open(paths As String(), pdf As Boolean) As List(Of String())
        Dim out As New List(Of String())
        Dim word As Object = Start()
        Try
            For Each path As String In paths
                Try
                    Dim doc As Object = word.Documents.Open((path), False, True, False)
                    out.Add(New String() {"", CStr(doc.Content.Text), CStr(doc.Tables.Count), CStr(doc.ComputeStatistics(2))})
                    If pdf Then doc.ExportAsFixedFormat(path & ".pdf", 17)
                    doc.Close(0)
                Catch e As System.Exception
                    out.Add(New String() {e.Message, "", "0", "0"})
                End Try
            Next
        Finally
            word.Quit(0)
        End Try
        Return out
    End Function
End Class
'@
Write-Output 'making the forms: Word'
[WordCheck]::MakeForm((Join-Path $Dir 'form_report.docx'))

# ── Filled by the app ──
Write-Output 'filling them'
$env:OFFICE_DIR = $Dir
Push-Location $root
try {
    & cargo test --bin prompt_canvas_gui -- --ignored office_files_for_the_real_programs
    if ($LASTEXITCODE -ne 0) { throw 'the app could not fill the forms' }
} finally {
    Pop-Location
    Remove-Item Env:OFFICE_DIR
}

# ── Opened by the real programs ──
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Read-Entry($zip, [string]$name) {
    $reader = New-Object IO.StreamReader($zip.GetEntry($name).Open(), [Text.Encoding]::UTF8)
    try { $reader.ReadToEnd() } finally { $reader.Close() }
}
function Test-ExcelFiles {
    $repairs = @(Get-ChildItem $env:TEMP -Filter 'error*.xml' -ErrorAction SilentlyContinue).Count
    $excel = Get-Hidden Excel
    try {
        foreach ($file in Get-ChildItem $Dir -Filter '*.xlsx' | Where-Object Name -notlike 'form_*') {
            $zip = [IO.Compression.ZipFile]::OpenRead($file.FullName)
            try {
                $names = $zip.Entries | ForEach-Object FullName
                $raw = $names | Where-Object { $_ -like '*.xml' -and $_ -notlike 'docProps*' -and $_ -ne 'xl/sharedStrings.xml' } |
                    Where-Object { (Read-Entry $zip $_) -match '\{\{' }
                Write-Check (-not $raw) "$($file.Name): no place left ($raw)"
                $kept = @{}
                foreach ($n in $names | Where-Object { $_ -match '^xl/worksheets/sheet(\d+)\.xml$' }) {
                    $i = [int]($n -replace '\D', '')
                    $xml = [xml](Read-Entry $zip $n)
                    foreach ($c in $xml.GetElementsByTagName('c')) {
                        if ($c.f) { $kept["$i!$($c.r)"] = $c.v }
                    }
                }
            } finally { $zip.Dispose() }
            try {
                $book = $excel.Workbooks.Open($file.FullName, 0, $true)
            } catch {
                Write-Check $false "$($file.Name): Excel does not open it: $_"
                continue
            }
            $excel.CalculateFull()
            $same = 0; $none = 0
            foreach ($key in $kept.Keys) {
                $i, $at = $key -split '!'
                $value = $book.Worksheets.Item([int]$i).Range($at).Value2
                $was = $kept[$key]
                if ([string]::IsNullOrEmpty($was)) { $none++; continue }
                $equal = if ($value -is [double]) { [Math]::Abs($value - [double]$was) -lt 1e-6 } else { "$value" -eq "$was" }
                if ($equal) { $same++ } else { Write-Check $false "$($file.Name) ${key}: Excel $value, in the file $was" }
            }
            Write-Check $true "$($file.Name): opened; $same results as Excel works them out, $none left to Excel"
            if ($Pdf) { $book.ExportAsFixedFormat(0, "$($file.FullName).pdf") }
            if ($file.Name -eq 'made_quote.xlsx') {
                $s = $book.Worksheets.Item(1)
                Write-Check ($s.Range('E12').Value2 -eq 166997) "made_quote.xlsx: the total is $($s.Range('E12').Value2)"
                Write-Check ($s.PageSetup.PrintArea -eq '$A$1:$F$15') "made_quote.xlsx: prints $($s.PageSetup.PrintArea)"
            }
            if ($file.Name -eq 'made_table.xlsx') {
            $high = $book.Worksheets.Item(1).Range('A1').RowHeight
            Write-Check ($high -gt 40) "made_table.xlsx: the text's row is $high points high"
        }
        if ($file.Name -eq 'made_units.xlsx') {
                $s = $book.Worksheets.Item(1)
                Write-Check ($s.Range('A1').Text -eq '△₩1,234') "made_units.xlsx: a loss reads $($s.Range('A1').Text)"
                Write-Check ($s.Range('A2').Text -eq '약 $1,234') "made_units.xlsx: about, with its unit, reads $($s.Range('A2').Text)"
                Write-Check ($s.Range('A5').Value2 -eq 0 -and $s.Range('A6').Value2 -eq 2) "made_units.xlsx: a gain and a loss make $($s.Range('A5').Value2), $($s.Range('A6').Value2) numbers"
            }
            if ($file.Name -eq 'app.xlsx') {
                $found = 0
                foreach ($sheet in $book.Worksheets) {
                    foreach ($cell in $sheet.UsedRange.Cells) { if ($cell.Value2 -is [double] -and $cell.Value2 -eq 15000000) { $found++ } }
                }
                Write-Check ($found -eq 1) "app.xlsx: +15000000 is a number ($found)"
            }
            if ($file.Name -eq 'made_1904.xlsx') {
                $day = $book.Worksheets.Item(1).Range('A1').Text
                Write-Check ($day -eq '2026-12-22') "made_1904.xlsx: the day is $day"
            }
            $book.Close($false)
        }
    } finally { Close-App $excel }
    $now = @(Get-ChildItem $env:TEMP -Filter 'error*.xml' -ErrorAction SilentlyContinue).Count
    Write-Check ($now -le $repairs) 'Excel repaired none of them'
}
Write-Output 'opening the files: Excel'
Test-ExcelFiles

Write-Output 'opening the files: Word'
$files = @(Get-ChildItem $Dir -Filter '*.docx' | Where-Object Name -notlike 'form_*')
$seen = [WordCheck]::Open([string[]]$files.FullName, [bool]$Pdf)
for ($i = 0; $i -lt $files.Count; $i++) {
    $trouble, $words, $tables, $pages = $seen[$i]
    $name = $files[$i].Name
    if ($trouble) { Write-Check $false "${name}: Word does not open it: $trouble"; continue }
    Write-Check ($words -notmatch '\{\{|\|---|(?m)^#') "${name}: opened, no place or mark left, $tables tables, $pages pages"
}

function Test-Slides {
    # PowerPoint has one instance for all: a person's own is not closed.
    $had = @(Get-Process POWERPNT -ErrorAction SilentlyContinue).Count -gt 0
    $ppt = Get-Hidden PowerPoint
    try {
        $show = $ppt.Presentations.Open((Join-Path $Dir 'app.pptx'), -1, 0, 0)
        $tables = 0
        foreach ($slide in $show.Slides) { foreach ($shape in $slide.Shapes) { if ($shape.HasTable) { $tables++ } } }
        Write-Check ($tables -ge 2) "app.pptx: opened, $($show.Slides.Count) slides, $tables tables"
        if ($Pdf) { $show.SaveAs((Join-Path $Dir 'app.pptx.pdf'), 32) }
        $show.Close()
    } catch {
        Write-Check $false "app.pptx: $_"
    } finally {
        if ($had) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($ppt) } else { Close-App $ppt }
    }
}
Write-Output 'opening the files: PowerPoint'
Test-Slides

if ($Keep -or $Pdf -or $script:bad) { Write-Output "files: $Dir" } else { Remove-Item -Recurse -Force $Dir }
if ($script:bad) { Write-Output "$($script:bad) failed"; exit 1 }
Write-Output 'all opened as they should'
