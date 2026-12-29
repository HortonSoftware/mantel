# Puts Mantel into one folder: the bar, Core and mantel-setup beside it, the modules that are there already, and package.json, which names
# the version and every file with its checksum. mantel-setup installs what that list names, and nothing else.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#
# Installs and starts nothing. ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    # Folders in crates\ that have a module.json. One that is not there yet is left out, and named.
    [string[]] $Modules = @('capture', 'library', 'recording', 'google', 'send', 'clicker', 'phone', 'miniplayer', 'downloads', 'tiling', 'workspaces', 'discord', 'pointers', 'menu', 'files'),
    [string] $Root = (Split-Path $PSScriptRoot -Parent),
    [string] $Out = '',
    # Where the programs are, once they are built.
    [string] $From = '',
    [switch] $NoBuild
)
$ErrorActionPreference = 'Stop'
if (-not $Out) { $Out = Join-Path $Root 'dist\Mantel' }
if (-not $From) { $From = Join-Path $Root 'target\release' }
# "-File" hands a list over as one text.
$Modules = @($Modules | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ } | Select-Object -Unique)

# Where Cargo and Rust keep what they fetched. Programs name the files they were built from, and those lie in the folder of a person.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }

# The licences of what others have made and is in the programs, each text once.
function Get-Licences {
    $ErrorActionPreference = 'Continue'
    $lines = & cargo tree --workspace --locked --manifest-path (Join-Path $Root 'Cargo.toml') --target x86_64-pc-windows-msvc -e normal --prefix none --format '{p}|{l}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree did not work.' }
    $ErrorActionPreference = 'Stop'
    $texts = [ordered] @{}
    foreach ($line in @($lines | ForEach-Object { $_ -replace ' \(\*\)$', '' } | Where-Object { $_ } | Sort-Object -Unique)) {
        $what, $licence = $line -split '\|', 2
        # Ours.
        if ($what -match '\([A-Za-z]:\\') { continue }
        $name, $v = ($what -split ' ')[0, 1]
        if ($what -match '\(https?://.*#([0-9a-f]{7})[0-9a-f]*\)') { $place = Join-Path $cargo "git\checkouts\$name-*\$($Matches[1])*" }
        else { $place = Join-Path $cargo "registry\src\*\$name-$($v.Substring(1))" }
        $found = @(Get-ChildItem -Path (Join-Path $place '*') -File | Where-Object { $_.Name -match '^(licen[cs]e|copying|notice|unlicense)' } | Sort-Object Name)
        # Some crates name their licence and leave its text out. It is kept here then, for this one version: another one has to be looked at.
        if (-not $found) { $found = @(Get-ChildItem -Path (Join-Path $PSScriptRoot "licences\$name-$($v.Substring(1)).txt") -File -ErrorAction SilentlyContinue) }
        if (-not $found) { throw "There is no licence in $place, and none in scripts\licences." }
        foreach ($f in $found) {
            $t = [IO.File]::ReadAllText($f.FullName).Replace("`r`n", "`n").Trim()
            if (-not $texts.Contains($t)) { $texts[$t] = @() }
            $texts[$t] += "$name $v ($licence)"
        }
    }
    # Not a crate: the list of windows in crates\tiling\apps.txt.
    $list = 'komorebi-application-specific-configuration'
    $t = [IO.File]::ReadAllText((Join-Path $PSScriptRoot "licences\$list.txt")).Replace("`r`n", "`n").Trim()
    if (-not $texts.Contains($t)) { $texts[$t] = @() }
    $texts[$t] += "$list (MIT)"
    $bar = '=' * 78
    "What others have made and is in the programs of Mantel, with its licences.`n`n" + (@($texts.Keys | ForEach-Object { "$bar`n$(@($texts[$_] | Select-Object -Unique) -join "`n")`n$bar`n`n$_`n" }) -join "`n")
}
# Whether a program names the folder of whoever built it.
function Test-Private([string] $file) {
    $bytes = [IO.File]::ReadAllBytes($file)
    $name = '\Users\' + (Split-Path $env:USERPROFILE -Leaf) + '\'
    foreach ($e in [Text.Encoding]::GetEncoding(28591), [Text.Encoding]::Unicode) {
        # The second time from the next byte on, because text of two bytes may begin at an odd place.
        foreach ($from in 0, 1) {
            if ($e.GetString($bytes, $from, $bytes.Length - $from).Replace('/', '\').IndexOf($name, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
        }
    }
    $false
}

$packages = @('smooth-shell', 'mantel-hub', 'mantel-setup')
$programs = @('mantel.exe', 'mantel-core.exe', 'mantel-setup.exe')
$version = Select-String -LiteralPath (Join-Path $Root 'Cargo.toml') -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"' | Select-Object -First 1
if (-not $version) { throw 'Cargo.toml names no version.' }
$version = $version.Matches[0].Groups[1].Value
$found = @(); $missing = @()
foreach ($id in $Modules) {
    # The samples lie deeper, in crates\check\samples, so they are never found. An id is a plain name, so nobody can point there.
    if ($id -notmatch '^[a-z][a-z0-9-]*$') { throw "This is not the id of a module: $id" }
    $crate = Join-Path $Root "crates\$id"
    $manifest = Join-Path $crate 'module.json'
    if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { $missing += $id; continue }
    $m = Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($m.id -cne $id) { throw "$manifest belongs to '$($m.id)', not to '$id'." }
    if ($m.program -notmatch '^[A-Za-z0-9._-]+\.exe$') { throw "$manifest names no program." }
    $name = Select-String -LiteralPath (Join-Path $crate 'Cargo.toml') -Pattern '^name\s*=\s*"([^"]+)"' | Select-Object -First 1
    $packages += $name.Matches[0].Groups[1].Value
    $found += [pscustomobject] @{ Id = $id; Manifest = $manifest; Program = $m.program }
}

if (-not $NoBuild) {
    $words = @('build', '--release', '--locked', '--manifest-path', (Join-Path $Root 'Cargo.toml'))
    foreach ($p in $packages) { $words += @('-p', $p) }
    # By name, because some packages have programs that are only for tests.
    foreach ($p in $programs + @($found | ForEach-Object { $_.Program })) { $words += @('--bin', ($p -replace '\.exe$', '')) }
    # With names that say nothing about this computer. These take the place of the flags in .cargo\config.toml, so the C runtime is named here too.
    $was = $env:CARGO_ENCODED_RUSTFLAGS
    if ($was -or $env:RUSTFLAGS) { throw 'RUSTFLAGS are set, and a release is built without any.' }
    $env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$rustup=rustup", "--remap-path-prefix=$Root=mantel") -join [char] 0x1f
    try { & cargo $words } finally { $env:CARGO_ENCODED_RUSTFLAGS = $was }
    if ($LASTEXITCODE -ne 0) { throw 'It could not be built.' }
    $licences = Get-Licences
}

# Put together beside the old one, so that a package is whole or not there.
$Out = [IO.Path]::GetFullPath([IO.Path]::Combine((Get-Location).ProviderPath, $Out)).TrimEnd('\')
$new = "$Out.new"; $old = "$Out.old"
foreach ($f in @($new, $old)) { if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Recurse -Force } }
if ((Test-Path -LiteralPath $Out) -and (Get-ChildItem -LiteralPath $Out -Force | Select-Object -First 1) -and -not (Test-Path -LiteralPath (Join-Path $Out 'mantel.exe'))) {
    throw "$Out is something else, and stays."
}
function Copy-Program([string] $name, [string] $to) {
    $from = Join-Path $From $name
    if (-not (Test-Path -LiteralPath $from -PathType Leaf)) { throw "$from is missing." }
    Copy-Item -LiteralPath $from -Destination (Join-Path $to $name)
}
try {
    New-Item -ItemType Directory -Force -Path (Join-Path $new 'modules') | Out-Null
    foreach ($p in $programs) { Copy-Program $p $new }
    foreach ($m in $found) {
        $folder = Join-Path $new "modules\$($m.Id)"
        New-Item -ItemType Directory -Path $folder | Out-Null
        Copy-Program $m.Program $folder
        Copy-Item -LiteralPath $m.Manifest -Destination (Join-Path $folder 'module.json')
        # The one extension for the browser lies beside each module that talks to it. The person loads any one of them.
        if (Select-String -LiteralPath (Join-Path (Split-Path $m.Manifest) 'Cargo.toml') -Pattern '^mantel-browser' -Quiet) {
            Copy-Item -LiteralPath (Join-Path $Root 'crates\browser\extension') -Destination $folder -Recurse
        }
    }
    New-Item -ItemType Directory -Path (Join-Path $new 'tools') | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'import-toru.ps1') -Destination (Join-Path $new 'tools\import-toru.ps1')
    Copy-Item -LiteralPath (Join-Path $Root 'LICENSE') -Destination (Join-Path $new 'LICENSE.txt')
    if ($licences) { [IO.File]::WriteAllText((Join-Path $new 'LICENCES-OF-OTHERS.txt'), $licences) }
    foreach ($f in Get-ChildItem -LiteralPath $new -Recurse -File) { if (Test-Private $f.FullName) { throw "$($f.Name) names the folder of the person who built it." } }
    $files = @(Get-ChildItem -LiteralPath $new -Recurse -File | Sort-Object FullName | ForEach-Object {
        [ordered] @{ path = $_.FullName.Substring($new.Length + 1).Replace('\', '/'); size = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower() }
    })
    [IO.File]::WriteAllText((Join-Path $new 'package.json'), (ConvertTo-Json ([ordered] @{ version = $version; files = $files }) -Depth 4))
    # Refused by Windows while something in it runs. Then the old one is still whole.
    if (Test-Path -LiteralPath $Out) { [IO.Directory]::Move($Out, $old) }
    try { [IO.Directory]::Move($new, $Out) } catch { if (Test-Path -LiteralPath $old) { [IO.Directory]::Move($old, $Out) }; throw }
} finally {
    if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Recurse -Force }
}
if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }

Write-Host "$Out"
Write-Host "  version: $version"
Write-Host "  modules: $(if ($found) { ($found | ForEach-Object { $_.Id }) -join ', ' } else { 'none' })"
if ($missing) { Write-Host "  not there yet: $($missing -join ', ')" }
