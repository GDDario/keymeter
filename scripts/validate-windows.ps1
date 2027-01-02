param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\keymeter.exe'),
    [string[]]$Only,
    [ValidateRange(1, 3600)][int]$Seconds = 12,
    [switch]$PrepareSessionEnd,
    [switch]$VerifySessionEnd
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$scenarios = [ordered]@{
    'held-key' = @('Hold Ctrl once for about 5 seconds, then release it.', 0, 1)
    'taps' = @('Press and release Ctrl 20 times.', 0, 20)
    'two-keyboards' = @('Hold Ctrl on one keyboard, then hold Ctrl on the other for about 3 seconds. Release both.', 0, 2)
    'buttons' = @('On an empty area, click left 5 times, right 5 times and middle 5 times.', 1, 15)
    'side-buttons' = @('Click Back 5 times and Forward 5 times.', 1, 10)
    'wheel' = @('On an ordinary notched wheel, scroll 10 notches down and 10 up.', 2, 20)
    'high-resolution-wheel' = @('Use a high-resolution wheel.', 2, $null)
    'touchpad-scroll' = @('Scroll with two fingers on the touchpad.', 2, 'positive')
    'touchpad-move' = @('Move the pointer with the touchpad.', 3, 'positive')
    'touchpad-taps' = @('Tap the touchpad once, 10 times.', 1, 10)
    'elevated-window' = @('A UAC prompt will open an elevated window. Press Ctrl 10 times there; do not touch anything else.', 0, $null)
    'lock-screen' = @('Lock with Win+L. After locking, count slowly to 6, press Ctrl 10 times within about 6 seconds, do nothing for 15 seconds, then sign in.', 0, $null)
    'suspend' = @('Press Ctrl 5 times, put the computer to sleep, wake it and sign in. Only after signing in, press Enter. The monitor will then be checked with 10 more Ctrl presses.', 0, 10)
    'user-switch' = @('Press Ctrl 5 times, switch users, return to this session and sign in. Only after signing in, press Enter. The monitor will then be checked with 10 more Ctrl presses.', 0, 10)
}
if ($Only) { $Only = @($Only | ForEach-Object { $_ -split ',' | ForEach-Object { $_.Trim() } }) }
if ($PrepareSessionEnd -and $VerifySessionEnd) { throw 'Choose only one session-end mode.' }
if (($PrepareSessionEnd -or $VerifySessionEnd) -and $Only) { throw '-Only cannot be used with session-end modes.' }
foreach ($name in $Only) {
    if (-not $scenarios.Contains($name)) { throw "Unknown scenario: $name" }
}
if (Get-Process -Name keymeter -ErrorAction SilentlyContinue) { throw 'A keymeter process is already running. Stop it before running this script.' }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$tempRoot = [IO.Path]::GetTempPath()
$marker = Join-Path $tempRoot 'keymeter-windows-session-end.txt'
$originalLocalAppData = $env:LOCALAPPDATA
$directory = $null
$database = $null
$monitorStarted = $false
$preserve = $false

function Invoke-Keymeter([string[]]$Arguments) {
    $output = & $Executable @Arguments
    if ($LASTEXITCODE -ne 0) { throw "keymeter $($Arguments[0]) failed with exit code $LASTEXITCODE" }
    return $output
}
function Get-Totals {
    $lines = @(Invoke-Keymeter -Arguments @('stats', '--days', '2', '--database', $database))
    $totals = [long[]]@(0, 0, 0, 0)
    foreach ($line in $lines | Select-Object -Skip 1) {
        $fields = $line.Trim() -split '\s+'
        if ($fields.Count -ne 5 -or $fields[0] -notmatch '^\d{4}-\d{2}-\d{2}$') { throw 'Unexpected stats output.' }
        for ($i = 0; $i -lt 4; $i++) { $totals[$i] += [long]::Parse($fields[$i + 1]) }
    }
    return ,$totals
}
function Wait-Window([int]$Duration) {
    for ($remaining = $Duration; $remaining -gt 0; $remaining--) {
        Write-Host "$remaining seconds remaining..."
        Start-Sleep -Seconds 1
    }
}
function Start-Monitor {
    $script:database = Join-Path $directory ("$([guid]::NewGuid()).sqlite3")
    $start = Invoke-Keymeter -Arguments @('start', '--database', $database)
    if ($start -notmatch '^started, pid (\d+)$') { throw 'Unexpected start output.' }
    $script:monitorStarted = $true
    return [int]$Matches[1]
}
function Stop-Monitor {
    if ($monitorStarted) {
        Invoke-Keymeter -Arguments @('stop', '--database', $database) | Out-Null
        $script:monitorStarted = $false
    }
}

try {
    if ($VerifySessionEnd) {
        if (-not (Test-Path -LiteralPath $marker)) { throw 'No session-end marker exists.' }
        $saved = (Get-Content -LiteralPath $marker -Raw).Trim()
        $expectedParent = [IO.Path]::GetFullPath($tempRoot).TrimEnd('\')
        if ([IO.Path]::GetDirectoryName($saved) -ne $expectedParent -or [IO.Path]::GetFileName($saved) -notmatch '^keymeter-validation-[0-9a-f]{32}$') { throw 'Invalid session-end marker.' }
        $directory = $saved
        $log = Join-Path $directory 'monitor.log'
        $last = @(if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log | Where-Object { $_.Trim() } | Select-Object -Last 1 })
        $passed = $last.Count -eq 1 -and $last[0] -match '^\d{4}-\d{2}-\d{2} keypresses=\d+ clicks=\d+ scroll_steps=\d+ motion_units=\d+$'
        Write-Host $(if ($passed) { 'Session end: pass' } else { 'Session end: fail' })
        if (-not $passed) {
            $preserve = $true
            Write-Host "Evidence directory: $directory"
            if ($last.Count -eq 1) { Write-Host "Last log line: $($last[0])" }
            exit 1
        }
        Remove-Item -LiteralPath $marker -Force
        exit 0
    }
    if ($PrepareSessionEnd -and (Test-Path -LiteralPath $marker)) { throw 'A session-end marker already exists; verify it first.' }
    $directory = Join-Path $tempRoot "keymeter-validation-$([guid]::NewGuid().ToString('N'))"
    $security = [Security.AccessControl.DirectorySecurity]::new()
    $security.SetAccessRuleProtection($true, $false)
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $rule = [Security.AccessControl.FileSystemAccessRule]::new($identity, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow')
    $security.AddAccessRule($rule)
    [IO.FileSystemAclExtensions]::CreateDirectory($security, $directory) | Out-Null
    $env:LOCALAPPDATA = $directory
    if ($PrepareSessionEnd) {
        Write-Host 'Press Enter to start. Then press Ctrl 10 times and sign out or restart within a few seconds, without other typing.'
        if ((Read-Host 'Enter to begin, s to skip') -eq 's') { exit 0 }
        $null = Start-Monitor
        [IO.File]::WriteAllText($marker, $directory)
        $preserve = $true
        Write-Host 'Monitor started. Press Ctrl 10 times, then sign out or restart. After signing in, run with -VerifySessionEnd.'
        exit 0
    }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ValidationDesktop {
    [DllImport("user32.dll", SetLastError=true)] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool GetUserObjectInformation(IntPtr handle, int index, System.Text.StringBuilder info, int length, out int needed);
    public static bool IsDefault() {
        IntPtr desktop = OpenInputDesktop(0, false, 1);
        if (desktop == IntPtr.Zero) return false;
        try {
            var name = new System.Text.StringBuilder(256);
            int needed;
            return GetUserObjectInformation(desktop, 2, name, 512, out needed) && name.ToString() == "Default";
        } finally { CloseDesktop(desktop); }
    }
}
'@
    $os = Get-CimInstance Win32_OperatingSystem
    $results = [System.Collections.Generic.List[object]]::new()
    foreach ($name in $scenarios.Keys) {
        if ($Only -and $name -notin $Only) { continue }
        $description, $metric, $expected = $scenarios[$name]
        Write-Host "`n${name}: $description"
        if ((Read-Host 'Enter to begin, s to skip') -eq 's') {
            $results.Add([pscustomobject]@{ Scenario = $name; Expected = '-'; Counted = '-'; Result = 'skipped' })
            continue
        }
        $pidStarted = Start-Monitor
        $result = 'observed'; $counted = '-'; $expectation = if ($null -eq $expected) { 'observed' } else { "$expected" }
        if ($name -eq 'lock-screen') {
            Write-Host 'Lock now. After locking, count slowly to 6, press Ctrl 10 times within about 6 seconds, do nothing for 15 seconds, then sign in.'
            while ([ValidationDesktop]::IsDefault()) { Start-Sleep -Milliseconds 200 }
            $timer = [Diagnostics.Stopwatch]::StartNew()
            while ($timer.Elapsed.TotalSeconds -lt 5 -and -not [ValidationDesktop]::IsDefault()) { Start-Sleep -Milliseconds 200 }
            if ([ValidationDesktop]::IsDefault()) {
                $result = 'skipped'; $counted = 'unlocked too early'
            } else {
                $baseline = (Get-Totals)[0]
                $last = $baseline
                $timer.Restart()
                $unlockedEarly = $false
                while ($timer.Elapsed.TotalSeconds -lt 18) {
                    if ([ValidationDesktop]::IsDefault()) { $unlockedEarly = $true; break }
                    $sample = (Get-Totals)[0]
                    if ([ValidationDesktop]::IsDefault()) {
                        if ($timer.Elapsed.TotalSeconds -lt 18) { $unlockedEarly = $true }
                        break
                    }
                    if ($timer.Elapsed.TotalSeconds -lt 18) { $last = $sample }
                    Start-Sleep -Milliseconds 200
                }
                if ($unlockedEarly) {
                    $result = 'skipped'; $counted = 'unlocked too early'
                } else {
                    $delta = [Math]::Max(0, $last - $baseline)
                    $counted = if ($delta -eq 0) { 'none' } elseif ($delta -ge 10) { 'all ten' } else { 'some' }
                }
            }
            while (-not [ValidationDesktop]::IsDefault()) { Start-Sleep -Milliseconds 200 }
            Stop-Monitor
            Remove-Item -LiteralPath $database -Force -ErrorAction SilentlyContinue
            Remove-Item -LiteralPath (Join-Path $directory 'monitor.log') -Force -ErrorAction SilentlyContinue
        } elseif ($name -in @('suspend', 'user-switch')) {
            $startedAt = Get-Date
            $null = Read-Host 'Complete the transition and sign in, then press Enter'
            $status = Invoke-Keymeter -Arguments @('status', '--database', $database)
            $slept = $true
            if ($name -eq 'suspend') {
                $slept = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Power-Troubleshooter'; Id = 1; StartTime = $startedAt } -ErrorAction SilentlyContinue).Count -gt 0
            }
            if (-not $slept) { $result = 'skipped'; $counted = 'sleep not confirmed' }
            elseif ($status -ne "running, pid $pidStarted") { $result = 'fail'; $counted = 'monitor not running with the same PID' }
            else {
                Start-Sleep -Seconds 6
                $baseline = (Get-Totals)[0]
                Write-Host 'Press and release Ctrl 10 times now. Do not type anything else.'
                Wait-Window $Seconds
                Stop-Monitor
                $counted = (Get-Totals)[0] - $baseline
                $result = if ($counted -eq 10) { 'pass' } else { 'fail' }
            }
            Stop-Monitor
        } elseif ($name -eq 'elevated-window') {
            $command = "Write-Host 'Press and release Ctrl 10 times. Do not touch anything else.'; Start-Sleep -Seconds $Seconds"
            $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
            try {
                $elevated = Start-Process -FilePath (Get-Process -Id $PID).Path -Verb RunAs -ArgumentList @('-NoProfile', '-EncodedCommand', $encoded) -PassThru
                $elevated.WaitForExit()
                Stop-Monitor
                $counted = (Get-Totals)[0]
                $counted = "$counted ($(if ($counted -eq 0) { 'none' } elseif ($counted -ge 10) { 'all' } else { 'some' }))"
            } catch [System.ComponentModel.Win32Exception] {
                if ($_.Exception.NativeErrorCode -ne 1223) { throw }
                $result = 'skipped'
                Stop-Monitor
            }
        } else {
            Write-Host 'Recording now. Do not type anything else.'
            Wait-Window $Seconds
            Stop-Monitor
            $counted = (Get-Totals)[$metric]
            if ($expected -eq 'positive') { $expectation = 'greater than 0'; $result = if ($counted -gt 0) { 'pass' } else { 'fail' } }
            elseif ($null -ne $expected) { $result = if ($counted -eq $expected) { 'pass' } else { 'fail' } }
        }
        Write-Host "Expected: $expectation; counted: $counted; result: $result"
        $results.Add([pscustomobject]@{ Scenario = $name; Expected = $expectation; Counted = $counted; Result = $result })
    }
    Write-Host "`nWindows: $($os.Caption), build $($os.BuildNumber)"
    Write-Host '| Scenario | Expected | Counted | Result |'
    Write-Host '| --- | --- | --- | --- |'
    foreach ($row in $results) { Write-Host "| $($row.Scenario) | $($row.Expected) | $($row.Counted) | $($row.Result) |" }
    if (@($results | Where-Object Result -eq 'fail').Count -gt 0) { exit 1 }
} finally {
    if (-not $preserve) {
        try { Stop-Monitor } finally {
            $env:LOCALAPPDATA = $originalLocalAppData
            if ($directory -and (Test-Path -LiteralPath $directory)) { Remove-Item -LiteralPath $directory -Recurse -Force }
        }
    } else { $env:LOCALAPPDATA = $originalLocalAppData }
}
