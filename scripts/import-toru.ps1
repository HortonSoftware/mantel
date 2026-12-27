# Brings the pictures, clips and shortcuts of Toru to Mantel. Only reads from Toru, and can be run again: what is there already is left out.
#
#   powershell -ExecutionPolicy Bypass -File scripts\import-toru.ps1 [-To <folder>]
#
# mantel-setup runs it as well, from the folder tools of a package, and passes on every line it says.
#
# Pictures are copied. Clips are large, so on the same drive they are not copied but get a second name (a hard link): deleting one in
# Mantel leaves it in Toru, and the other way round. Mantel finds the files when it starts.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    [string] $To = (Join-Path $env:LOCALAPPDATA 'Mantel'),
    # The folder of Toru, with its pictures and its settings.
    [string] $From = (Join-Path $env:APPDATA 'toru'),
    # Where it keeps the others, unless its settings name another folder.
    [string] $Clips = (Join-Path ([Environment]::GetFolderPath('MyVideos')) 'Toru Replays'),
    [string] $Recordings = (Join-Path $env:LOCALAPPDATA 'toru\recordings')
)
$ErrorActionPreference = 'Stop'
# Folders may have names in any language.
if ([Console]::IsOutputRedirected) { [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false }
$us = [Globalization.CultureInfo]::InvariantCulture
$pictureCount = 0; $clipCount = 0

# Where a file goes: its own name, or a numbered one if another file has that. Nothing if it is there already.
function Get-Place([string] $folder, [string] $name, $file) {
    for ($n = 1; ; $n++) {
        $path = Join-Path $folder $(if ($n -eq 1) { "$name$($file.Extension.ToLower())" } else { "$name ($n)$($file.Extension.ToLower())" })
        $there = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
        if (-not $there) { return $path }
        if ($there.Length -eq $file.Length -and [math]::Abs(($there.LastWriteTimeUtc - $file.LastWriteTimeUtc).TotalSeconds) -lt 0.001) { return }
    }
}
function Get-PictureName($file) { 'Capture ' + $file.LastWriteTime.ToString("yyyy-MM-dd 'at' h.mm.ss tt", $us) }
# Has another name until all of it is there, so that a copy that was cut off is never taken for a file.
function Copy-Whole($file, [string] $path) {
    [IO.File]::Copy($file.FullName, "$path.copying", $true)
    [IO.File]::Move("$path.copying", $path)
}
function Get-Counts { "$pictureCount $(if ($pictureCount -eq 1) { 'picture' } else { 'pictures' }), $clipCount $(if ($clipCount -eq 1) { 'clip' } else { 'clips' })" }

try {
    # Core holds this file for as long as it runs. One with another folder, such as that of a trial, is not in the way.
    $lock = Join-Path $To 'core.lock'
    if (Test-Path -LiteralPath $lock) {
        try { [IO.File]::Open($lock, 'Open', 'ReadWrite', 'None').Close() } catch { throw 'Mantel is running. Quit it first.' }
    }

    # Toru takes its own defaults as well if it cannot read this.
    $settings = Join-Path $From 'replay.json'
    try { $settings = [IO.File]::ReadAllText($settings) | ConvertFrom-Json } catch { $settings = $null }
    if ($settings -and "$($settings.saveDir)".Trim()) { $Clips = "$($settings.saveDir)".Trim() }
    if ($settings -and "$($settings.recordingsDir)".Trim()) { $Recordings = "$($settings.recordingsDir)".Trim() }

    $captures = Join-Path $From 'captures'
    $pictureFolder = Join-Path $To 'data\capture\pictures'
    $clipFolder = Join-Path $To 'data\recording\videos'
    foreach ($d in $pictureFolder, $clipFolder) {
        $null = New-Item -ItemType Directory -Force $d
        Get-ChildItem -LiteralPath $d -Filter *.copying -File | ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force }
    }
    $allPictures = @(Get-ChildItem -LiteralPath $captures -Filter *.png -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc)
    $allClips = @(Get-ChildItem -LiteralPath $Clips -Filter *.mp4 -File -Recurse -ErrorAction SilentlyContinue | Sort-Object LastWriteTimeUtc)

    # Before the first one, so that a drive is not filled up for nothing.
    $newPictures = @($allPictures | Where-Object { Get-Place $pictureFolder (Get-PictureName $_) $_ })
    $newClips = @($allClips | Where-Object { Get-Place $clipFolder $_.BaseName $_ })
    $drive = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($To))
    $bytes = [long] ($newPictures | Measure-Object Length -Sum).Sum
    $bytes += [long] ($newClips | Where-Object { [IO.Path]::GetPathRoot($_.FullName) -ne $drive } | Measure-Object Length -Sum).Sum
    try { $room = (New-Object IO.DriveInfo $drive).AvailableFreeSpace } catch { $room = [long]::MaxValue }
    if ($bytes -gt 0 -and $bytes + 500MB -gt $room) {
        throw "They need $(($bytes / 1GB).ToString('0.0', $us)) GB, and $drive has $(($room / 1GB).ToString('0.0', $us)) GB left."
    }

    foreach ($f in $newPictures) {
        $path = Get-Place $pictureFolder (Get-PictureName $f) $f
        if ($path) { Copy-Whole $f $path; $pictureCount++ }
    }
    foreach ($f in $newClips) {
        $path = Get-Place $clipFolder $f.BaseName $f
        if (-not $path) { continue }
        # New-Item takes brackets in the target for a pattern.
        try { $null = New-Item -ItemType HardLink -Path $path -Target ([Management.Automation.WildcardPattern]::Escape($f.FullName)) }
        catch { Copy-Whole $f $path }
        $clipCount++
    }

    # The keys that Toru has from the start. What was chosen in Mantel stays.
    $path = Join-Path $To 'shortcuts.json'
    $all = if (Test-Path -LiteralPath $path) { Get-Content -Raw -LiteralPath $path | ConvertFrom-Json } else { New-Object PSObject }
    if (-not $all.recording) { $all | Add-Member -Force recording (New-Object PSObject) }
    foreach ($s in @(('record', 'Ctrl+F11'), ('replay', 'Alt+F10'))) {
        if ($all.recording.PSObject.Properties.Name -notcontains $s[0]) { $all.recording | Add-Member $s[0] $s[1] }
    }
    [IO.File]::WriteAllText($path, ($all | ConvertTo-Json -Depth 9))

    "Copied from Toru: $(Get-Counts)."
    $had = $allPictures.Count + $allClips.Count - $pictureCount - $clipCount
    if ($had -gt 0) { "$had more $(if ($had -eq 1) { 'was' } else { 'were' }) here already." }
    if (-not $allPictures) { "There are no pictures in $captures." }
    if (-not $allClips) { "There are no clips in $Clips." }
    if (Get-ChildItem -LiteralPath $Recordings -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^r\d{4,}-\d{8}\.(ts|mkv)$' } | Select-Object -First 1) {
        "Its recordings stay in ${Recordings}: they are in pieces that only Toru plays."
    }
} catch {
    $why = $_.Exception.GetBaseException().Message
    if ($pictureCount + $clipCount) { $why += " Already copied, and still there: $(Get-Counts)." }
    [Console]::Error.WriteLine($why)
    exit 1
}
