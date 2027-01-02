param(
    [Parameter(Mandatory)] [string] $OldSetup,
    [Parameter(Mandatory)] [string] $CurrentSetup,
    [Parameter(Mandatory)] [string] $OldVersion,
    [Parameter(Mandatory)] [string] $CurrentVersion,
    [Parameter(Mandatory)] [string] $ArtifactExe
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true') { throw 'This test may run only on a disposable GitHub Actions runner.' }
$install = Join-Path $env:LOCALAPPDATA 'Programs\KeyMeter'
$exe = Join-Path $install 'keymeter.exe'
$db = Join-Path $env:LOCALAPPDATA 'keymeter\data\statistics.sqlite3'
$registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$envKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$originalPath = $envKey.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
$originalKind = if ($null -ne $envKey.GetValue('Path', $null)) { $envKey.GetValueKind('Path') } else { $null }
$sentinel = '%USERPROFILE%\sentinel'
$initialPath = if ($originalPath) { "$originalPath;$sentinel" } else { $sentinel }
$envKey.SetValue('Path', $initialPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
$logs = Join-Path $env:RUNNER_TEMP 'keymeter-installer-logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$script:logNumber = 0
$script:blocker = $null
function Assert($condition, [string] $message) { if (-not $condition) { throw $message } }
function UserPath { return $envKey.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
function AppEntries { return @(((UserPath) -split ';') | Where-Object { $_.TrimEnd('\') -ieq $install.TrimEnd('\') }).Count }
function Entry {
    $entries = @(Get-ChildItem $registry -ErrorAction SilentlyContinue | ForEach-Object { Get-ItemProperty $_.PSPath } | Where-Object { $_.DisplayName -eq 'KeyMeter' })
    Assert ($entries.Count -le 1) 'Multiple KeyMeter uninstall entries found.'
    if ($entries.Count) { return $entries[0] }
    return $null
}
function WaitUntil([scriptblock] $condition, [string] $message) {
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    while (-not (& $condition)) {
        if ([DateTime]::UtcNow -ge $deadline) { throw $message }
        Start-Sleep -Milliseconds 100
    }
}
function Installer([string] $program, [string[]] $extra, [bool] $success) {
    $script:logNumber++
    $log = Join-Path $logs "$script:logNumber.log"
    $arguments = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"") + $extra
    $process = Start-Process -FilePath $program -ArgumentList $arguments -PassThru -Wait
    if (($process.ExitCode -eq 0) -ne $success) { throw "Unexpected installer exit code $($process.ExitCode) for $program; expected success=$success." }
}
function Command([string] $command) {
    $output = & $exe $command 2>&1 | Out-String
    Assert ($LASTEXITCODE -eq 0) "keymeter $command failed: $output"
    return $output.Trim()
}
function Press {
    [InputKey]::keybd_event(0x87, 0x76, 0, [UIntPtr]::Zero)
    [InputKey]::keybd_event(0x87, 0x76, 2, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 500
}
function Totals([int] $expected) {
    $rows = & $ArtifactExe stats --days 2 --database $db
    Assert ($LASTEXITCODE -eq 0) 'Could not read statistics.'
    $total = 0
    foreach ($row in @($rows | Select-Object -Skip 1)) {
        $fields = $row.Trim() -split '\s+'
        Assert ($fields.Count -eq 5) "Unexpected stats row: $row"
        $total += [int]$fields[1]
    }
    Assert ($total -eq $expected) "Expected $expected keypresses, got $total."
}
function CheckPath([int] $count) {
    Assert ((AppEntries) -eq $count) "Expected $count installation PATH entries."
    $withoutApp = @(((UserPath) -split ';') | Where-Object { $_.TrimEnd('\') -ine $install.TrimEnd('\') }) -join ';'
    Assert ($withoutApp -ceq $initialPath) 'Unrelated PATH entries changed or were expanded.'
    Assert ($envKey.GetValueKind('Path') -eq [Microsoft.Win32.RegistryValueKind]::ExpandString) 'PATH is not expandable.'
}
function Uninstall([bool] $success) {
    Installer (Join-Path $install 'unins000.exe') @() $success
    if ($success) { WaitUntil { -not (Test-Path $install) -and $null -eq (Entry) } 'Uninstall did not finish.' }
    else { WaitUntil { -not (Get-Process -Name 'unins000*' -ErrorAction SilentlyContinue) } 'Uninstaller did not finish.' }
}
function LockDatabase {
    $ready = Join-Path $logs 'ready'
    $release = Join-Path $logs 'release'
    Remove-Item $ready, $release -ErrorAction SilentlyContinue
    $code = Join-Path $logs 'lock.py'
    @'
import sqlite3, sys, time, os
connection = sqlite3.connect(sys.argv[1])
connection.execute('BEGIN IMMEDIATE')
open(sys.argv[2], 'w').close()
while not os.path.exists(sys.argv[3]): time.sleep(0.1)
connection.rollback()
'@ | Set-Content $code
    $script:blocker = Start-Process python -ArgumentList @("`"$code`"", "`"$db`"", "`"$ready`"", "`"$release`"") -PassThru
    WaitUntil { (Test-Path $ready) -or $script:blocker.HasExited } 'Database lock did not become ready.'
    Assert (Test-Path $ready) 'Database lock process failed.'
}
function UnlockDatabase {
    New-Item -ItemType File -Force (Join-Path $logs 'release') | Out-Null
    $script:blocker.WaitForExit()
    Assert ($script:blocker.ExitCode -eq 0) 'Database lock process failed.'
    $script:blocker = $null
}
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class InputKey {
    [DllImport("user32.dll")]
    public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
}
'@
try {
    Assert (-not (Test-Path $install) -and -not (Test-Path $db) -and $null -eq (Entry)) 'Runner already has KeyMeter data or an installation.'
    Installer $OldSetup @() $true
    foreach ($file in 'keymeter.exe', 'LICENSE-MIT', 'LICENSE-APACHE', 'THIRD-PARTY-NOTICES.txt') { Assert (Test-Path (Join-Path $install $file)) "Missing installed file: $file" }
    Assert ((Command 'status') -eq 'stopped') 'Installer started a monitor.'
    Assert ((Entry).DisplayVersion -ceq $OldVersion) 'Old version missing from uninstall entry.'
    CheckPath 1
    $previousProcessPath = $env:Path
    $env:Path = [Environment]::ExpandEnvironmentVariables((UserPath)) + ';' + [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $found = (Get-Command keymeter -ErrorAction SilentlyContinue).Source
    $env:Path = $previousProcessPath
    Assert ($found -ieq $exe) "PATH resolves keymeter to '$found'."
    [void](Command 'start')
    Press
    [void](Command 'pause'); Press; [void](Command 'resume'); Press; [void](Command 'stop')
    Totals 2
    [void](Command 'start'); Press
    Installer $CurrentSetup @() $true
    Assert ((Command 'status') -eq 'stopped') 'Upgrade did not stop the monitor.'
    Totals 3
    Assert ((Entry).DisplayVersion -ceq $CurrentVersion) 'Current version missing from uninstall entry.'
    CheckPath 1
    $hash = (Get-FileHash $exe -Algorithm SHA256).Hash
    [void](Command 'start'); LockDatabase; Press
    Installer $CurrentSetup @() $false
    Assert ((Get-FileHash $exe -Algorithm SHA256).Hash -eq $hash) 'Failed upgrade changed the executable.'
    Assert ((Entry).DisplayVersion -ceq $CurrentVersion) 'Failed upgrade changed the uninstall entry.'
    Assert ((Command 'status') -eq 'stopped') 'Failed upgrade did not stop the monitor.'
    UnlockDatabase
    [void](Command 'start'); LockDatabase; Press
    Uninstall $false
    Assert (Test-Path $exe) 'Failed uninstall removed the executable.'
    Assert ((Get-FileHash $exe -Algorithm SHA256).Hash -eq $hash) 'Failed uninstall changed the executable.'
    Assert ($null -ne (Entry)) 'Failed uninstall removed the uninstall entry.'
    UnlockDatabase
    Installer $CurrentSetup @() $true
    $envKey.SetValue('Path', (UserPath) + ';%USERPROFILE%\later', [Microsoft.Win32.RegistryValueKind]::ExpandString)
    $initialPath += ';%USERPROFILE%\later'
    [void](Command 'start'); Press
    Uninstall $true
    CheckPath 0
    Assert (Test-Path $db) 'Uninstall removed the database.'
    Totals 4
    Installer $CurrentSetup @('/TASKS=""') $true
    CheckPath 0
    Uninstall $true
    CheckPath 0
    Totals 4
    Write-Host 'Windows installer scenarios passed.'
} catch {
    Get-ChildItem $logs -Filter '*.log' | ForEach-Object { Write-Host "--- $($_.Name) ---"; Get-Content $_.FullName }
    throw
} finally {
    if ($script:blocker -and -not $script:blocker.HasExited) { $script:blocker.Kill(); $script:blocker.WaitForExit() }
    if ($null -eq $originalKind) { $envKey.DeleteValue('Path', $false) } else { $envKey.SetValue('Path', $originalPath, $originalKind) }
    $envKey.Close()
}
