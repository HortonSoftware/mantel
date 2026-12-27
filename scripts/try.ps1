# Tries the whole of Mantel in place of Smooth, and brings Smooth back afterwards. For the person to run by hand:
#
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\try.ps1
#
# If something went wrong that badly that Smooth is not there: the same with -Restore, or just start Smooth.
#
# Two processes, so that one is always left to bring Smooth back:
#   - the window, which explains, waits for Enter and then only watches;
#   - the keeper, without any window and in no job or tree of the first one, which does everything. It ends the trial when Mantel ends or
#     when the window is closed. If the keeper dies, the window does the rest. If both die, the guard of Mantel still gives the
#     Windows taskbar back, and trial.json in the data folder tells the next run what to put right.
#
# Changes no registry and nothing that starts with Windows, and MANTEL_TRIAL keeps the bar from offering that. Everything it writes is
# in the data folder of the trial.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    [string] $Package = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\Mantel'),
    [string] $Data = (Join-Path $env:LOCALAPPDATA 'MantelTrial'),
    # Only put right what an earlier trial left behind.
    [switch] $Restore,
    # The rest is for scripts\try.test.ps1, which has stand-ins.
    [string] $Smooth = 'smooth.exe',
    [string] $Bar = 'mantel.exe',
    [string] $Core = 'mantel-core.exe',
    [int] $ComeUp = 30,
    [int] $QuitTime = 20,
    [switch] $Yes,
    # Set only by this script: be the keeper of the trial in this file.
    [string] $Keep = ''
)
$ErrorActionPreference = 'Stop'

# --- small things ---

function Say([string] $text) {
    if ($Keep) { [IO.File]::AppendAllText($script:LogFile, "$text`r`n") } else { Write-Host $text }
}
# A step on the way back. Whatever goes wrong in it, the next one is still taken.
function Step([string] $what, [scriptblock] $do) {
    try { & $do } catch { Say "  ($($what): $($_.Exception.Message))" }
}
# Which programs run under this name, from this path if one is given. Helpers for a status line come and go, and count for nothing.
function Get-Running([string] $name, [string] $path = '') {
    $all = Get-CimInstance Win32_Process -Filter "Name='$($name.Replace("'", "\'"))'"
    @($all | Where-Object { "$($_.CommandLine)" -notmatch '--[a-z]+-statusline' -and (-not $path -or $_.ExecutablePath -eq $path) })
}
# The one with the bar, and not its guard or something that was asked in passing.
function Get-Main([string] $name, [string] $path = '') {
    @(Get-Running $name $path | Where-Object { (Get-Words $_.CommandLine) -notmatch '^\s*--(guard|watch|quit|restore|render|version|help|install|uninstall)\b' })
}
# What stands behind the program in a command line.
function Get-Words([string] $line) {
    if ($line -match '^\s*"[^"]*"\s*(.*)$') { return $Matches[1] }
    if ($line -match '^\s*\S+\s*(.*)$') { return $Matches[1] }
    ''
}
# Never through the shell and never with a console, so nothing flashes up. $with is only for the program that is started.
function Start-Program([string] $path, [string] $words = '', [hashtable] $with = @{}) {
    $i = New-Object Diagnostics.ProcessStartInfo $path, $words
    $i.UseShellExecute = $false; $i.CreateNoWindow = $true
    $i.WorkingDirectory = Split-Path $path -Parent
    # What PowerShell has added for itself is not handed on, or every terminal that is opened from the bar later would have it too.
    $i.EnvironmentVariables.Remove('PSExecutionPolicyPreference')
    $i.EnvironmentVariables['PSModulePath'] = [Environment]::GetEnvironmentVariable('PSModulePath', 'Machine')
    foreach ($k in $with.Keys) { $i.EnvironmentVariables[$k] = $with[$k] }
    [Diagnostics.Process]::Start($i)
}
# Started by Windows itself: with the surroundings of a program that the person starts, and with nothing of ours. Returns its number.
function Start-Apart([string] $line, [string] $folder, [hashtable] $how = @{}) {
    $given = @{ CommandLine = $line; CurrentDirectory = $folder }
    if ($how.Count) { $given.ProcessStartupInformation = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property $how }
    $made = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments $given
    if ($made.ReturnValue -ne 0) { throw "Windows does not start it ($($made.ReturnValue))." }
    [int] $made.ProcessId
}
function Wait-Until([int] $seconds, [scriptblock] $good) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $good)) {
        if ($clock.Elapsed.TotalSeconds -ge $seconds) { return $false }
        Start-Sleep -Milliseconds 200
    }
    $true
}
function Get-Handle($process) {
    $h = New-Object Threading.ManualResetEvent $false
    $h.SafeWaitHandle = New-Object Microsoft.Win32.SafeHandles.SafeWaitHandle $process.Handle, $false
    $h
}
function Write-State($state) {
    $new = "$script:StateFile.new"
    [IO.File]::WriteAllText($new, ($state | ConvertTo-Json -Depth 5))
    Move-Item -LiteralPath $new -Destination $script:StateFile -Force
}
function Get-Surroundings($state) { @{ MANTEL_HOME = $state.data; MANTEL_PIPE = $state.pipe } }

# --- the way back. Can be done again and again, from wherever things stand ---

function Restore-Smooth($state) {
    $bar = Join-Path $state.package $state.bar; $core = Join-Path $state.package $state.core
    $with = Get-Surroundings $state
    $note = Join-Path $state.data 'taskbar.txt'
    Step 'quitting Mantel' {
        if (Get-Main $state.bar $bar) {
            $asked = Start-Program $bar '--quit' $with
            if (-not $asked.WaitForExit(1000 * $state.quitTime)) { $asked.Kill() }
            # It hangs. Its guard is another process, stays, and gives the taskbar back.
            foreach ($p in Get-Main $state.bar $bar) { Say 'Mantel does not answer and is ended.'; Stop-Process -Id $p.ProcessId -Force }
        }
    }
    Step 'quitting Core' {
        # Still there if the bar has crashed.
        if (Get-Running $state.core $core) {
            $asked = Start-Program $core 'quit' $with
            if (-not $asked.WaitForExit(1000 * $state.quitTime)) { $asked.Kill() }
            [void] (Wait-Until 3 { -not (Get-Running $state.core $core) })
            foreach ($p in Get-Running $state.core $core) { Stop-Process -Id $p.ProcessId -Force }
        }
    }
    Step 'the taskbar' {
        # The note is there for as long as Mantel has the taskbar hidden. The guard is quick, but Explorer may not be.
        [void] (Wait-Until 10 { -not (Test-Path -LiteralPath $note) })
        if ((Test-Path -LiteralPath $note) -and -not (Get-Main $state.smooth)) {
            $asked = Start-Program $bar '--restore' $with
            if (-not $asked.WaitForExit(10000)) { $asked.Kill() }
        }
        # Two that put the same taskbar right are one too many. If the guard still waits for something, it will wait for Smooth as well.
        [void] (Wait-Until 10 { -not (Get-Running $state.bar $bar) })
    }
    if (-not $state.exe) {
        Say 'Mantel is gone. Smooth did not run before, so it is not started.'
        Remove-Item -LiteralPath $script:StateFile -Force
        return $true
    }
    foreach ($try in 1..3) {
        # If nobody can say whether it runs, it is started: a second copy only shows the first one.
        $script:there = $false
        Step 'looking for Smooth' { $script:there = [bool] (Get-Main $state.smooth) }
        if ($script:there) {
            Say 'Smooth is back.'
            Remove-Item -LiteralPath $script:StateFile -Force
            return $true
        }
        # The third look is only a look.
        if ($try -lt 3) {
            Step 'starting Smooth' {
                if ($try -eq 1) { [void] (Start-Apart "`"$($state.exe)`" $($state.words)".TrimEnd() (Split-Path $state.exe -Parent)) }
                else { [void] (Start-Program $state.exe $state.words) }
            }
            Start-Sleep -Milliseconds 1500
        }
    }
    Say "Smooth did not come back. Start it with: $($state.exe) $($state.words)"
    $false
}

# --- the keeper ---

if ($Keep) {
    $script:StateFile = $Keep
    $state = [IO.File]::ReadAllText($Keep) | ConvertFrom-Json
    $script:LogFile = Join-Path $state.data 'trial.log'
    # Whoever holds this is at work.
    $mine = New-Object Threading.Mutex $false, $state.lock
    try { if (-not $mine.WaitOne(0)) { return } } catch [Threading.AbandonedMutexException] { }
    # From here on the window can go at any time. If it has gone already, nothing was touched.
    $window = [Diagnostics.Process]::GetProcessById($state.window)
    $closed = Get-Handle $window
    $end = New-Object Threading.EventWaitHandle $false, 'ManualReset', $state.end
    $up = New-Object Threading.EventWaitHandle $false, 'ManualReset', $state.up
    $state.keeper = $PID
    Write-State $state
    $touched = $false
    try {
        if ($state.exe) {
            Say 'Smooth quits...'
            $touched = $true
            $asked = Start-Program $state.exe '--quit'
            [void] $asked.WaitForExit(1000 * $state.quitTime)
            # Its guard as well, or it would put the taskbar right while Mantel hides it.
            if (-not (Wait-Until $state.quitTime { -not (Get-Running $state.smooth $state.exe) })) {
                Say 'Smooth does not quit. Mantel is not started.'
                # It may only be slow, and gone in a moment. Then it has to come back.
                [void] (Wait-Until $state.quitTime { -not (Get-Main $state.smooth $state.exe) })
                return
            }
        }
        if ($closed.WaitOne(0) -or $end.WaitOne(0)) { return }
        Say 'Mantel starts...'
        $touched = $true
        $with = Get-Surroundings $state
        $with.MANTEL_TRIAL = $state.up
        $mantel = Start-Program (Join-Path $state.package $state.bar) '' $with
        $gone = Get-Handle $mantel
        $first = [Threading.WaitHandle]::WaitAny(@($up, $gone, $closed, $end), 1000 * $state.comeUp)
        if ($first -eq 0) {
            Say 'Mantel is there. Quit it (right-click the bar) or close this window, and Smooth comes back.'
            $first = [Threading.WaitHandle]::WaitAny(@($gone, $closed, $end))
            if ($first -eq 0) {
                if ($mantel.ExitCode -eq 0) { Say 'Mantel has quit.' } else { Say "Mantel has crashed ($($mantel.ExitCode)). What happened may be in crash.txt in $($state.data)" }
            }
        } elseif ($first -eq 1) { Say "Mantel did not come up ($($mantel.ExitCode))." }
        elseif ($first -eq [Threading.WaitHandle]::WaitTimeout) { Say 'Mantel did not come up in time.' }
    } catch {
        Say "The trial failed: $($_.Exception.Message)"
    } finally {
        if ($touched) { [void] (Restore-Smooth $state) } else { Remove-Item -LiteralPath $script:StateFile -Force }
    }
    return
}

# --- the window ---

$Package = [IO.Path]::GetFullPath($Package); $Data = [IO.Path]::GetFullPath($Data)
$script:StateFile = Join-Path $Data 'trial.json'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent()
$hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($Data.ToLowerInvariant())), 0, 8).Replace('-', '').ToLowerInvariant()
$lock = "Local\mantel-trial-$hash"
function Test-Kept {
    $m = $null
    if (-not [Threading.Mutex]::TryOpenExisting($lock, [ref] $m)) { return $false }
    $m.Dispose(); $true
}
function Stop-Here([string] $why) { Write-Host $why; exit 1 }

if (([Security.Principal.WindowsPrincipal] $sid).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Stop-Here 'Run this in an ordinary window, not as administrator: Smooth would come back as administrator too.'
}
if (Test-Kept) { Stop-Here 'A trial runs already.' }
if (Test-Path -LiteralPath $script:StateFile) {
    Write-Host 'The last trial did not end properly. Putting that right first...'
    $old = [IO.File]::ReadAllText($script:StateFile) | ConvertFrom-Json
    if (-not (Restore-Smooth $old)) { exit 1 }
}
if ($Restore) { return }

# Everything that can be wrong is looked at before anything is touched.
foreach ($f in $Bar, $Core) {
    if (-not (Test-Path -LiteralPath (Join-Path $Package $f) -PathType Leaf)) { Stop-Here "There is no $f in $Package. Run scripts\package.ps1 first." }
}
if (Get-Running $Bar) { Stop-Here 'Mantel runs already. Quit it first.' }
$main = @(Get-Main $Smooth)
if ($main.Count -gt 1) { Stop-Here 'Smooth runs more than once. Quit one of them first.' }
$exe = ''; $words = ''
if ($main) {
    # Nothing to read means that it runs as administrator, and then it could not be started again the same way.
    if (-not $main[0].ExecutablePath -or -not $main[0].CommandLine) { Stop-Here 'Smooth runs as administrator. This cannot quit it and bring it back.' }
    $exe = $main[0].ExecutablePath; $words = Get-Words $main[0].CommandLine
}

Write-Host ''
Write-Host "  This tries Mantel in place of $(if ($exe) { 'Smooth' } else { 'the Windows taskbar' })."
if ($exe) { Write-Host '  - Smooth quits, and Mantel starts.' }
Write-Host "  - When you quit Mantel or close this window, $(if ($exe) { 'Smooth comes back as it was' } else { 'the taskbar comes back' })."
Write-Host "  - Nothing is installed. What Mantel keeps for the trial is in $Data"
Write-Host ''
if (-not $Yes) { [void] (Read-Host '  Enter to begin, Ctrl+C to leave it') }

# Copied while Smooth still runs, because a full disk should not cost anybody the bar.
$modules = Join-Path $Data 'modules'
if (Test-Path -LiteralPath $modules) { Remove-Item -LiteralPath $modules -Recurse -Force }
New-Item -ItemType Directory -Force -Path $Data | Out-Null
if (Test-Path -LiteralPath (Join-Path $Package 'modules')) { Copy-Item -LiteralPath (Join-Path $Package 'modules') -Destination $modules -Recurse }

$run = [Guid]::NewGuid().ToString('N')
$log = Join-Path $Data 'trial.log'
[IO.File]::WriteAllText($log, '')
$state = [pscustomobject] @{
    exe = $exe; words = $words; smooth = $Smooth
    package = $Package; bar = $Bar; core = $Core; data = $Data; pipe = "\\.\pipe\mantel-trial-$hash-$($sid.User.Value)"
    window = $PID; keeper = 0; lock = $lock; end = "Local\mantel-trial-end-$run"; up = "Local\mantel-trial-up-$run"
    comeUp = $ComeUp; quitTime = $QuitTime
}
$end = New-Object Threading.EventWaitHandle $false, 'ManualReset', $state.end
Write-State $state

$keeper = $null
try {
    # Not by us, so whatever ends this window with everything below it does not reach the keeper.
    # 16 is a console of its own, which is hidden; without any, Windows PowerShell ends at once.
    $line = "`"$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe`" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Keep `"$script:StateFile`""
    $id = Start-Apart $line $Data @{ CreateFlags = [uint32] 16; ShowWindow = [uint16] 0 }
    try { $keeper = [Diagnostics.Process]::GetProcessById($id); [void] $keeper.Handle } catch { $keeper = $null }

    $shown = 0
    do {
        $over = -not $keeper -or $keeper.WaitForExit(400)
        $lines = @(Get-Content -LiteralPath $log -ErrorAction SilentlyContinue)
        while ($shown -lt $lines.Count) { Write-Host $lines[$shown]; $shown++ }
    } until ($over)
    # The keeper takes its file away when all is done.
    if (Test-Path -LiteralPath $script:StateFile) {
        Write-Host 'The helper has ended before its time. Putting things right from here...'
        if (-not (Restore-Smooth $state)) { [void] $end.Set(); if (-not $Yes) { [void] (Read-Host 'Enter to close') }; exit 1 }
    }
} finally {
    # Also after Ctrl+C: this window may stay open, and the keeper would wait for it to close.
    [void] $end.Set()
}
