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
    & cargo $words
    if ($LASTEXITCODE -ne 0) { throw 'It could not be built.' }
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
