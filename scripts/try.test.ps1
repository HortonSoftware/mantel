# Tests package.ps1, release.ps1 and try.ps1 with stand-ins: programs without a window, made here, under names that nothing else has. The real Smooth and
# Mantel are neither asked nor looked for.
#
#   powershell -ExecutionPolicy Bypass -File scripts\try.test.ps1 [-Only <part of a name>]
param([string] $Only = '')
$ErrorActionPreference = 'Stop'
$tag = "mt$PID"
$root = Join-Path ([IO.Path]::GetTempPath()) "mantel try $tag"
$shell = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
$smooth = "$tag-smooth.exe"; $bar = "$tag-bar.exe"; $core = "$tag-core.exe"
New-Item -ItemType Directory -Force -Path $root | Out-Null

# One program for all three, which looks at its own name. What it should do wrong stands in how.txt beside it.
Add-Type -OutputType WindowsApplication -OutputAssembly "$root\stand-in.exe" -TypeDefinition @'
using System; using System.Diagnostics; using System.IO; using System.Threading;
static class StandIn {
    static string me = Process.GetCurrentProcess().MainModule.FileName, dir = Path.GetDirectoryName(me), name = Path.GetFileNameWithoutExtension(me);
    static string home = Environment.GetEnvironmentVariable("MANTEL_HOME");
    static string Note { get { return Path.Combine(home == null ? dir : home, "taskbar.txt"); } }
    static string How { get { string f = Path.Combine(dir, "how.txt"); return File.Exists(f) ? File.ReadAllText(f).Trim() : ""; } }
    static EventWaitHandle Quit() { return new EventWaitHandle(false, EventResetMode.ManualReset, "Local\\" + name + "-quit"); }
    static void Log(string s) {
        for (int i = 0; ; i++) try { File.AppendAllText(Path.Combine(dir, "log.txt"), s + "\r\n"); return; } catch (IOException) { if (i > 50) throw; Thread.Sleep(20); }
    }
    static Process Start(string file, string args) { var i = new ProcessStartInfo(file, args); i.UseShellExecute = false; i.CreateNoWindow = true; return Process.Start(i); }
    static bool Running(string n) { return Process.GetProcessesByName(n).Length > 0; }
    static int Main(string[] a) {
        string first = a.Length > 0 ? a[0] : "";
        if (first == "--guard") {
            try { Process.GetProcessById(int.Parse(a[1])).WaitForExit(); } catch (ArgumentException) { }
            File.Delete(Note);
            Thread.Sleep(700);
            return 0;
        }
        if (first == "--restore") { File.Delete(Note); return 0; }
        if (first == "--quit" || first == "quit") {
            Quit().Set();
            for (int i = 0; i < 20 && Process.GetProcessesByName(name).Length > 2; i++) Thread.Sleep(100);
            return 0;
        }
        var quit = Quit(); quit.Reset();
        if (name.EndsWith("core")) { quit.WaitOne(); return 0; }
        bool bar = name.EndsWith("bar");
        string how = How;
        Log("start " + string.Join(" ", a) + "|" + Environment.GetEnvironmentVariable("MANTEL_PIPE") + "|" + Process.GetCurrentProcess().SessionId + "|" + (Environment.GetEnvironmentVariable("LOCALAPPDATA") != null && Environment.GetEnvironmentVariable("PSExecutionPolicyPreference") == null) + "|" + (Environment.GetEnvironmentVariable("MANTEL_TRIAL") != null));
        if (bar && Running(name.Replace("-bar", "-smooth"))) Log("both");
        if (how == "fails") return 1;
        File.WriteAllText(Note, "1");
        Start(me, "--guard " + Process.GetCurrentProcess().Id);
        if (bar) {
            Start(Path.Combine(dir, name.Replace("-bar", "-core") + ".exe"), "");
            if (how == "mute") { quit.WaitOne(); return 0; }
            EventWaitHandle.OpenExisting(Environment.GetEnvironmentVariable("MANTEL_TRIAL")).Set();
        }
        if (how == "crash") { Thread.Sleep(500); return 101; }
        if (how == "stuck") Thread.Sleep(600000);
        if (how == "slow") { quit.WaitOne(); Thread.Sleep(6000); return 0; }
        quit.WaitOne();
        if (bar) Start(Path.Combine(dir, name.Replace("-bar", "-core") + ".exe"), "quit").WaitForExit();
        File.Delete(Note);
        return 0;
    }
}
'@

$script:failed = 0
function Check([bool] $good, [string] $what) { if (-not $good) { throw $what } }
function Get-All { @(Get-CimInstance Win32_Process -Filter "Name LIKE '$tag-%'") }
function Get-Mains([string] $name) { @(Get-All | Where-Object { $_.Name -eq $name -and $_.CommandLine -notmatch '--(guard|quit)| quit$' }) }
function Wait-For([string] $what, [scriptblock] $good, [int] $seconds = 40) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $good)) { if ($clock.Elapsed.TotalSeconds -gt $seconds) { throw "never $what" }; Start-Sleep -Milliseconds 150 }
}
function Start-Hidden([string] $file, [string] $words) {
    $i = New-Object Diagnostics.ProcessStartInfo $file, $words
    $i.UseShellExecute = $false; $i.CreateNoWindow = $true; $i.RedirectStandardInput = $true; $i.RedirectStandardOutput = $true; $i.RedirectStandardError = $true
    [Diagnostics.Process]::Start($i)
}
# A folder of its own for each test: Smooth in one, a package in another, and a place for the data.
function Test([string] $name, [scriptblock] $body, [string] $barHow = '', [string] $smoothHow = '', [switch] $noSmooth) {
    if ($Only -and $name -notlike "*$Only*") { return }
    $script:dir = Join-Path $root ($name -replace '\W+', '-')
    $script:s = "$dir\S m\$smooth"; $script:data = "$dir\data"
    foreach ($f in "$dir\S m", "$dir\package\modules\demo") { New-Item -ItemType Directory -Force -Path $f | Out-Null }
    Copy-Item "$root\stand-in.exe" $s
    foreach ($f in $bar, $core) { Copy-Item "$root\stand-in.exe" "$dir\package\$f" }
    Set-Content "$dir\package\modules\demo\module.json" '{}' -Encoding Ascii
    Set-Content "$dir\package\how.txt" $barHow -Encoding Ascii
    Set-Content "$dir\S m\how.txt" $smoothHow -Encoding Ascii
    try {
        if (-not $noSmooth) { [void] (Start-Hidden $s '--like "it was"'); Wait-For 'a Smooth' { Test-Path "$dir\S m\taskbar.txt" } }
        & $body
        Write-Host "ok      $name"
    } catch {
        $script:failed++
        Write-Host "FAILED  ${name}: $($_.Exception.Message)"
        if (Test-Path "$data\trial.log") { Get-Content "$data\trial.log" | ForEach-Object { Write-Host "          $_" } }
        if ($script:try -and $script:try.HasExited) { $e = $script:try.StandardError.ReadToEndAsync(); if ($e.Wait(3000)) { Write-Host $e.Result } }
    } finally {
        if ($script:try -and -not $script:try.HasExited) { $script:try.Kill() }
        Get-Keeper | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
        Get-All | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        $script:try = $null
    }
}
function Start-Try([string] $more = '') {
    $script:try = Start-Hidden $shell "-NoLogo -NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\try.ps1`" -Package `"$dir\package`" -Data `"$data`" -Smooth $smooth -Bar $bar -Core $core -ComeUp 6 -QuitTime 4 -Yes $more"
}
function Get-Keeper { Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" | Where-Object { $_.CommandLine -like "* -Keep *$dir*" } | ForEach-Object { $_.ProcessId } }
function Wait-Up { Wait-For 'a trial' { (Test-Path "$data\trial.log") -and (Select-String -LiteralPath "$data\trial.log" -Pattern 'Mantel is there' -Quiet) } }
function Quit-Bar { [void] (Start-Hidden "$dir\package\$bar" '--quit') }
# How it has to be in the end, whatever happened: Smooth as it was, once, and nothing left of Mantel.
function Check-Back([int] $starts = 2) {
    Wait-For 'the end of the trial' { -not (Test-Path "$data\trial.json") -and -not (Get-Keeper) }
    Wait-For 'the guards gone' { -not (Get-All | Where-Object { $_.Name -ne $smooth }) } 5
    $now = @(Get-Mains $smooth)
    Check ($now.Count -eq 1) "Smooth runs $($now.Count) times"
    Check ($now[0].ExecutablePath -eq $s -and $now[0].CommandLine -like '*--like "it was"') "Smooth is another one: $($now[0].CommandLine)"
    $log = @(Get-Content "$dir\S m\log.txt")
    Check ($log.Count -eq $starts) "Smooth was started $($log.Count) times"
    # Without the pipe and the folder of the trial, on the desktop of the person.
    Check ($starts -eq 1 -or $log[-1] -eq "start --like it was||$([Diagnostics.Process]::GetCurrentProcess().SessionId)|True|False") "Smooth came back differently: $($log[-1])"
    Check (-not (Test-Path "$data\taskbar.txt")) 'the taskbar is still hidden'
    if (Test-Path "$dir\package\log.txt") { Check (-not (Select-String -LiteralPath "$dir\package\log.txt" -Pattern '^both' -Quiet)) 'both had the taskbar' }
}
function Wait-Try {
    Check ($script:try.WaitForExit(40000)) 'the window does not end'
    # Whoever was started by it must not have what belongs to it, or this would never end.
    $all = $script:try.StandardOutput.ReadToEndAsync()
    Check ($all.Wait(5000)) 'something still holds on to the window'
    $all.Result
}

try {
    # --- try.ps1 ---

    Test 'the person quits Mantel' {
        Start-Try; Wait-Up
        Check (-not (Get-Mains $smooth)) 'Smooth still runs'
        Check (Test-Path "$data\modules\demo\module.json") 'the modules are missing'
        Check (@(Get-Content "$dir\package\log.txt")[0] -match '^start \|\\\\\.\\pipe\\mantel-trial-[^|]+\|\d+\|True\|True$') 'Mantel has the wrong surroundings'
        Quit-Bar
        $said = Wait-Try
        Check ($said -match 'Mantel has quit' -and $said -match 'Smooth is back') $said
        Check-Back
    }
    Test 'the window is closed' { Start-Try; Wait-Up; $script:try.Kill(); Check-Back }
    Test 'the script is stopped and its window stays' {
        Start-Try; Wait-Up
        # What its "finally" does after Ctrl+C.
        [void] [Threading.EventWaitHandle]::OpenExisting((Get-Content "$data\trial.json" -Raw | ConvertFrom-Json).end).Set()
        [void] (Wait-Try); Check-Back
    }
    Test 'the window is closed while Smooth quits' -smoothHow 'slow' {
        Start-Try; Wait-For 'a keeper' { (Test-Path "$data\trial.log") -and (Get-Content "$data\trial.log") }
        $script:try.Kill(); Check-Back
        Check (-not (Test-Path "$dir\package\log.txt")) 'Mantel was started for nobody'
    }
    Test 'Mantel crashes' -barHow 'crash' { Start-Try; Check ((Wait-Try) -match 'crashed \(101\)') 'it does not say so'; Check-Back }
    Test 'Mantel fails to start' -barHow 'fails' { Start-Try; Check ((Wait-Try) -match 'did not come up') 'it does not say so'; Check-Back }
    Test 'Mantel never comes up' -barHow 'mute' { Start-Try; Check ((Wait-Try) -match 'in time') 'it does not say so'; Check-Back }
    Test 'Mantel hangs' -barHow 'stuck' { Start-Try; Wait-Up; $script:try.Kill(); Check-Back }
    Test 'the keeper is ended' {
        Start-Try; Wait-Up
        Stop-Process -Id (Get-Keeper) -Force
        $said = Wait-Try
        Check ($said -match 'before its time') "the window has not noticed: $said"
        Check-Back
    }
    Test 'both are ended, and the next run puts it right' {
        Start-Try; Wait-Up
        $keeper = Get-Keeper
        $script:try.Kill(); Stop-Process -Id $keeper -Force
        # The guard of Mantel does its part even if all of Mantel is ended.
        Get-Mains $bar | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
        Wait-For 'the taskbar' { -not (Test-Path "$data\taskbar.txt") }
        Start-Try '-Restore'; [void] (Wait-Try)
        Check-Back
    }
    Test 'Smooth does not quit' -smoothHow 'stuck' {
        Start-Try; Check ((Wait-Try) -match 'does not quit') 'it does not say so'
        Check-Back 1
        Check (-not (Test-Path "$dir\package\log.txt")) 'Mantel was started'
    }
    Test 'Smooth quits too late' -smoothHow 'slow' { Start-Try; Check ((Wait-Try) -match 'does not quit') 'it does not say so'; Check-Back }
    Test 'a second trial and a missing package' {
        Remove-Item "$dir\package\$core"
        Start-Try; Check ((Wait-Try) -match 'package\.ps1') 'it does not say so'
        Check-Back 1
        Copy-Item "$root\stand-in.exe" "$dir\package\$core"
        Start-Try; Wait-Up
        $first = $script:try
        Start-Try; Check ((Wait-Try) -match 'runs already') 'there were two'
        $script:try = $first
        Quit-Bar; [void] (Wait-Try); Check-Back
    }
    Test 'there was no Smooth' -noSmooth {
        Start-Try; Wait-Up; Quit-Bar
        Check ((Wait-Try) -match 'did not run before') 'it does not say so'
        Check (-not (Get-Mains $smooth) -and -not (Test-Path "$data\trial.json") -and -not (Test-Path "$data\taskbar.txt")) 'something is left'
    }

    # --- package.ps1 ---

    Test 'a package has what is there, and no sample' -noSmooth {
        $r = "$dir\repo"; $t = "$r\target\release"
        foreach ($f in $t, "$r\crates\demo", "$r\crates\check\samples\counter", "$r\crates\empty") { New-Item -ItemType Directory -Force -Path $f | Out-Null }
        foreach ($f in 'mantel.exe', 'mantel-core.exe', 'mantel-setup.exe', 'mantel-setup-stand-in.exe', 'mantel-demo.exe', 'mantel-sample-counter.exe') { Set-Content "$t\$f" $f }
        Set-Content "$r\Cargo.toml" "[workspace]`n`n[workspace.package]`nversion = `"0.6.0`"`n`n[workspace.dependencies.windows]`nversion = `"=0.62.2`""
        Set-Content "$r\LICENSE" 'free'
        Set-Content "$r\crates\demo\module.json" '{ "id": "demo", "program": "mantel-demo.exe" }'
        Set-Content "$r\crates\check\samples\counter\module.json" '{ "id": "counter", "program": "mantel-sample-counter.exe" }'
        Set-Content "$r\crates\demo\Cargo.toml" "[package]`nname = `"mantel-demo`""
        $pack = { param($modules) $p = Start-Hidden $shell "-NoLogo -NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\package.ps1`" -Root `"$r`" -NoBuild -Modules $modules"; $o = $p.StandardOutput.ReadToEnd() + $p.StandardError.ReadToEnd(); $p.WaitForExit(); $o }
        $said = & $pack 'demo,empty,counter,later'
        $all = @(Get-ChildItem "$r\dist" -Recurse -File | ForEach-Object { $_.FullName.Substring("$r\dist\".Length) } | Sort-Object)
        $want = 'LICENSE.txt', 'mantel-core.exe', 'mantel-setup.exe', 'mantel.exe', 'modules\demo\mantel-demo.exe', 'modules\demo\module.json', 'package.json', 'tools\import-toru.ps1' | ForEach-Object { "Mantel\$_" }
        Check (-not (Compare-Object $all $want)) "$all"
        $list = Get-Content "$r\dist\Mantel\package.json" -Raw | ConvertFrom-Json
        Check ($list.version -eq '0.6.0' -and @($list.files).Count -eq 7) 'the list is wrong'
        foreach ($f in $list.files) {
            $on = Join-Path "$r\dist\Mantel" $f.path
            Check ($f.path -notmatch '\\' -and (Get-Item -LiteralPath $on).Length -eq $f.size -and (Get-FileHash -LiteralPath $on).Hash -eq $f.sha256) "$($f.path) is listed wrongly"
        }
        Check ($said -match 'not there yet: empty, counter, later') $said
        Check ((& $pack 'check/samples/counter') -match 'not the id') 'a path is an id'
        # One that fails leaves the old one whole.
        [IO.File]::WriteAllText("$t\mantel-demo.exe", "x$($env:USERPROFILE)\.cargo\a.rs", [Text.Encoding]::Unicode)
        Check ((& $pack 'demo') -match 'names the folder') 'a program may say who built it'
        Remove-Item "$t\mantel-demo.exe"
        Check ((& $pack 'demo') -match 'is missing') 'it does not say so'
        Check (@(Get-ChildItem "$r\dist" -Recurse -File).Count -eq 8 -and @(Get-ChildItem "$r\dist").Count -eq 1) 'the old one is broken'
    }

    # --- release.ps1 ---

    Test 'a release has a version, a checksum and a zip that opens' -noSmooth {
        $r = "$dir\repo"; $p = "$r\dist\Mantel"
        New-Item -ItemType Directory -Force -Path "$p\modules\demo" | Out-Null
        # Says the version, as the real one does.
        Add-Type -OutputType ConsoleApplication -OutputAssembly "$p\mantel.exe" -TypeDefinition 'static class V { static void Main() { System.Console.WriteLine("Mantel 0.6.0"); } }'
        Set-Content "$p\modules\demo\module.json" '{}'
        Set-Content "$p\package.json" '{ "version": "0.6.0", "files": [] }'
        $go = { param($more) $x = Start-Hidden $shell "-NoLogo -NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\release.ps1`" -Package `"$p`" -Out `"$r\release`" $more"; $o = $x.StandardOutput.ReadToEnd() + $x.StandardError.ReadToEnd(); $x.WaitForExit(); $o }
        $said = & $go '-Unsigned'
        Check ((Test-Path "$r\release\mantel.zip") -and $said -match 'Mantel 0\.6\.0' -and -not (Test-Path "$r\release\mantel.json.sig")) $said
        $list = Get-Content "$r\release\mantel.json" -Raw | ConvertFrom-Json
        Check ($list.version -eq '0.6.0' -and $list.size -eq (Get-Item "$r\release\mantel.zip").Length -and $list.sha256 -eq (Get-FileHash "$r\release\mantel.zip").Hash) 'the list is wrong'
        New-Item -ItemType Directory "$r\open" | Out-Null
        & "$env:SystemRoot\System32\tar.exe" -xf "$r\release\mantel.zip" -C "$r\open"
        Check ((Test-Path "$r\open\mantel.exe") -and (Test-Path "$r\open\modules\demo\module.json")) 'the zip is laid out wrongly'
        # A key that nobody has. Nothing is left that could be published by mistake.
        Check ((& $go "-Key `"$tag nobody`"") -match 'release-key\.ps1') 'a missing key is not named'
        Check (-not (Test-Path "$r\release\mantel.zip")) 'there is a release without a signature'
        Set-Content "$p\package.json" '{ "version": "0.7.0", "files": [] }'
        Check ((& $go '-Unsigned') -match 'says it is') 'two versions go through'
    }
} finally {
    Get-All | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
if ($script:failed) { Write-Host "$($script:failed) failed"; exit 1 }
