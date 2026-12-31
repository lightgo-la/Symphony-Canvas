# Runs a setup without asking, looks at what it put where, and takes it out again. The app is
# not started. On a PC that has the app, give it a setup built with /DTrial=1.
#   pwsh packaging\windows\check_setup.ps1 -Setup .\SymphonyCanvas-v0.3.0-windows-x64-setup.exe -Exe dist\SymphonyCanvas.exe
param(
    [Parameter(Mandatory)] [string] $Setup,
    # The exe that must arrive, byte for byte.
    [Parameter(Mandatory)] [string] $Exe,
    [string] $Name = 'Symphony Canvas',
    [string] $Version = ''
)
$ErrorActionPreference = 'Stop'
$keys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$dir = Join-Path ([IO.Path]::GetTempPath()) "symphony-setup-$PID"
$link = Join-Path ([Environment]::GetFolderPath('Programs')) "$Name.lnk"
$data = Join-Path $env:APPDATA 'PromptCanvas'
$trial = 'HKCU:\Software\SymphonyCanvasSetupTrial'

# What Windows lists under Settings > Apps.
function Get-Listed {
    Get-ChildItem $keys | Get-ItemProperty | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq $Name }
}
function Get-DataStamp {
    if (Test-Path $data) { (Get-ChildItem $data -Recurse -File | Measure-Object Length -Sum).Sum } else { 'none' }
}
function Assert-That([bool] $ok, [string] $what) {
    if (-not $ok) { throw "FAILED: $what" }
    "ok: $what"
}

if (Get-Listed) { throw "'$Name' is installed on this PC: this check would take it out" }
# Where the app never ran there is nothing to lose, and the last check below passed whatever
# the uninstaller did: something to keep is put there.
$mark = if (-not (Test-Path $data)) { Join-Path $data 'check-setup.txt' }
if ($mark) {
    New-Item -ItemType Directory $data | Out-Null
    Set-Content $mark 'kept'
}
$before = Get-DataStamp
$run = Start-Process $Setup -Wait -PassThru -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER', "/DIR=`"$dir`""
Assert-That ($run.ExitCode -eq 0) "the setup ended with $($run.ExitCode)"
try {
    Assert-That ((Get-FileHash "$dir\SymphonyCanvas.exe").Hash -eq (Get-FileHash $Exe).Hash) 'the exe arrived whole'
    foreach ($file in 'LICENSE.txt', 'NOTICE.txt', 'THIRD_PARTY_NOTICES.txt') {
        Assert-That (Test-Path "$dir\$file") $file
    }
    $to = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
    Assert-That ($to -eq "$dir\SymphonyCanvas.exe") 'the Start menu opens it'
    $listed = @(Get-Listed)
    Assert-That ($listed.Count -eq 1) 'listed once among the apps'
    if ($Version) { Assert-That ($listed[0].DisplayVersion -eq $Version) "as version $Version" }
    # What the app writes when it is to open its files and start with Windows. Only a trial
    # setup keeps it apart from where Windows looks. One entry is of another copy of the app.
    if ($Name -like '*(setup trial)') {
        $own = "`"$dir\SymphonyCanvas.exe`""
        foreach ($entry in @(
                @('Microsoft\Windows\CurrentVersion\Run', 'Symphony Canvas', "$own --minimized"),
                @('Microsoft\Windows\CurrentVersion\Run', 'Another', '"C:\another.exe"'),
                @('Classes\.symphony', '(default)', 'SymphonyCanvas.Document'),
                @('Classes\.json\OpenWithProgids', 'SymphonyCanvas.Document', ''),
                @('Classes\.json\OpenWithProgids', 'Another.Document', ''),
                @('Classes\SymphonyCanvas.Document\shell\open\command', '(default)', "$own `"%1`""))) {
            $key = "$trial\$($entry[0])"
            if (-not (Test-Path $key)) { New-Item $key -Force | Out-Null }
            Set-ItemProperty $key $entry[1] $entry[2]
        }
    }
} finally {
    # The uninstaller runs from a copy of itself, which the first process does not wait for.
    Start-Process "$dir\unins000.exe" -Wait -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
    for ($i = 0; $i -lt 60 -and (Test-Path $dir); $i++) { Start-Sleep -Milliseconds 500 }
}
Assert-That (-not (Test-Path $dir)) 'the folder is gone'
Assert-That (-not (Test-Path $link)) 'the Start menu entry is gone'
Assert-That (-not (Get-Listed)) 'no longer listed'
if (Test-Path $trial) {
    $run = Get-ItemProperty "$trial\Microsoft\Windows\CurrentVersion\Run"
    $json = Get-ItemProperty "$trial\Classes\.json\OpenWithProgids"
    $kinds = (Test-Path "$trial\Classes\.symphony") -or (Test-Path "$trial\Classes\SymphonyCanvas.Document")
    $left = $run.PSObject.Properties['Symphony Canvas'] -or $json.PSObject.Properties['SymphonyCanvas.Document'] -or $kinds
    $others = $run.PSObject.Properties['Another'] -and $json.PSObject.Properties['Another.Document']
    Remove-Item $trial -Recurse
    Assert-That (-not $left) 'it no longer starts with Windows or opens .symphony files'
    Assert-That $others 'what other programs wrote stays'
}
$after = Get-DataStamp
if ($mark) {
    Assert-That ((Test-Path $mark) -and (Get-Content $mark) -eq 'kept') 'a file of the app stays'
    # Both made above, and the folder only when nothing else came into it.
    Remove-Item $mark
    if (-not (Get-ChildItem $data -Force)) { Remove-Item $data }
}
Assert-That ($after -eq $before) "the person's canvases and settings are as they were"
