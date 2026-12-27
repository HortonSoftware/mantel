# Makes the three files of a release out of a package: mantel.zip, mantel.json with its version and checksum, and mantel.json.sig.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1
#
# Publishes nothing. docs/INSTALL.md says what to do with them.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    [string] $Package = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\Mantel'),
    [string] $Out = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\release'),
    # Made by release-key.ps1.
    [string] $Key = 'Mantel release',
    # To look at only: no Mantel installs it from GitHub.
    [switch] $Unsigned
)
$ErrorActionPreference = 'Stop'
$names = 'mantel.zip', 'mantel.json', 'mantel.json.sig'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
# Whatever goes wrong, nothing old is left that could be taken for this one.
foreach ($n in $names) { if (Test-Path -LiteralPath (Join-Path $Out $n)) { Remove-Item -LiteralPath (Join-Path $Out $n) } }

$version = (Get-Content -LiteralPath (Join-Path $Package 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'The package names no version.' }
$said = "$(& (Join-Path $Package 'mantel.exe') --version | Out-String)".Trim()
if ($said -cne "Mantel $version") { throw "The package is $version, but its program says it is '$said'." }

if (-not $Unsigned -and -not [Security.Cryptography.CngKey]::Exists($Key)) { throw "There is no key '$Key' on this computer. Run scripts\release-key.ps1 first." }

$zip = Join-Path $Out 'mantel.zip'
# The tar of Windows, which also unpacks it.
& (Join-Path $env:SystemRoot 'System32\tar.exe') -a -cf $zip -C $Package '*'
if ($LASTEXITCODE -ne 0) { throw 'The package could not be packed.' }
$list = [ordered] @{ version = $version; size = (Get-Item -LiteralPath $zip).Length; sha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower() }
$bytes = [Text.Encoding]::ASCII.GetBytes((ConvertTo-Json $list))
[IO.File]::WriteAllBytes((Join-Path $Out 'mantel.json'), $bytes)
if (-not $Unsigned) {
    $sign = New-Object Security.Cryptography.ECDsaCng ([Security.Cryptography.CngKey]::Open($Key))
    $sign.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
    [IO.File]::WriteAllText((Join-Path $Out 'mantel.json.sig'), (($sign.SignData($bytes) | ForEach-Object { $_.ToString('x2') }) -join ''))
}
Write-Host "$Out"
Write-Host "  Mantel $version$(if ($Unsigned) { ', not signed' })"
Write-Host "  sha256 of mantel.zip: $($list.sha256)"
