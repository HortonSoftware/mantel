# Brings the pictures, clips and shortcuts of Toru to Mantel. Only reads from Toru, and can be run again: what is there already is left out.
#
#   powershell -ExecutionPolicy Bypass -File scripts\import-toru.ps1 [-To <folder>]
#
# mantel-setup runs it as well, from the folder tools of a package.
#
# Pictures are copied. Clips are large, so on the same drive they are not copied but get a second name (a hard link): deleting one in
# Mantel leaves it in Toru, and the other way round. Mantel finds the files when it starts.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    [string] $To = (Join-Path $env:LOCALAPPDATA 'Mantel'),
    [string] $Pictures = (Join-Path $env:APPDATA 'toru\captures'),
    [string] $Clips = (Join-Path ([Environment]::GetFolderPath('MyVideos')) 'Toru Replays')
)
$ErrorActionPreference = 'Stop'
# Core holds this file for as long as it runs. One with another folder, such as that of a trial, is not in the way.
$lock = Join-Path $To 'core.lock'
if (Test-Path -LiteralPath $lock) {
    try { [IO.File]::Open($lock, 'Open', 'ReadWrite', 'None').Close() } catch { throw 'Mantel is running. Quit it first.' }
}

# Where a file goes: its own name, or a numbered one if another file has that. Nothing if it is there already.
function Get-Place([string] $folder, [string] $name, $file) {
    for ($n = 1; ; $n++) {
        $path = Join-Path $folder $(if ($n -eq 1) { "$name$($file.Extension.ToLower())" } else { "$name ($n)$($file.Extension.ToLower())" })
        $there = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
        if (-not $there) { return $path }
        if ($there.Length -eq $file.Length -and [math]::Abs(($there.LastWriteTimeUtc - $file.LastWriteTimeUtc).TotalSeconds) -lt 0.001) { return }
    }
}

$us = [Globalization.CultureInfo]::InvariantCulture
$folder = Join-Path $To 'data\capture\pictures'
$null = New-Item -ItemType Directory -Force $folder
$copied = 0
foreach ($f in Get-ChildItem -LiteralPath $Pictures -Filter *.png -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc) {
    $path = Get-Place $folder ('Capture ' + $f.LastWriteTime.ToString("yyyy-MM-dd 'at' h.mm.ss tt", $us)) $f
    if ($path) { Copy-Item -LiteralPath $f.FullName $path; $copied++ }
}

$folder = Join-Path $To 'data\recording\videos'
$null = New-Item -ItemType Directory -Force $folder
$linked = 0
foreach ($f in Get-ChildItem -LiteralPath $Clips -Filter *.mp4 -File -Recurse -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc) {
    $path = Get-Place $folder $f.BaseName $f
    if (-not $path) { continue }
    # New-Item takes brackets in the target for a pattern.
    try { $null = New-Item -ItemType HardLink -Path $path -Target ([Management.Automation.WildcardPattern]::Escape($f.FullName)) }
    catch { Copy-Item -LiteralPath $f.FullName $path }
    $linked++
}

# The keys that Toru has from the start. What was chosen in Mantel stays.
$path = Join-Path $To 'shortcuts.json'
$all = if (Test-Path -LiteralPath $path) { Get-Content -Raw -LiteralPath $path | ConvertFrom-Json } else { New-Object PSObject }
if (-not $all.recording) { $all | Add-Member -Force recording (New-Object PSObject) }
foreach ($s in @(('record', 'Ctrl+F11'), ('replay', 'Alt+F10'))) {
    if ($all.recording.PSObject.Properties.Name -notcontains $s[0]) { $all.recording | Add-Member $s[0] $s[1] }
}
[IO.File]::WriteAllText($path, ($all | ConvertTo-Json -Depth 9))
"$copied pictures, $linked clips"
