# Builds, signs and checks a release on this computer. With -Publish it then goes to GitHub, which only keeps the files and builds nothing.
#
#   powershell -ExecutionPolicy Bypass -File scripts\publish.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\publish.ps1 -Publish -NoBuild
#
# docs/INSTALL.md says what comes before. ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param(
    [switch] $Publish,
    # Takes the files of the last run, if they were made from this commit.
    [switch] $NoBuild,
    # A file with what is new.
    [string] $Notes = ''
)
$ErrorActionPreference = 'Stop'
$repository = 'HortonSoftware/mantel'
$root = Split-Path $PSScriptRoot -Parent
$out = Join-Path $root 'dist\release'
$made = Join-Path $root 'dist\release-commit.txt'
$names = 'mantel.zip', 'mantel.json', 'mantel.json.sig', 'mantel-phone.apk'

# Programs say what they do on the side that PowerShell takes for errors, so only the exit code counts.
function Invoke-Tool([string] $what, [scriptblock] $run) {
    $ErrorActionPreference = 'Continue'
    $said = & $run
    if ($LASTEXITCODE -ne 0) { throw "$what did not work." }
    $said
}
function Read-Commit {
    $dirty = Invoke-Tool 'git status' { git -C $root status --porcelain }
    if ($dirty) { throw 'There are changes that are not committed.' }
    Invoke-Tool 'git fetch' { git -C $root fetch --quiet --tags origin }
    $here = Invoke-Tool 'git rev-parse' { git -C $root rev-parse HEAD }
    $there = Invoke-Tool 'git rev-parse' { git -C $root rev-parse origin/main }
    if ($here -cne $there) { throw 'This is not what origin/main is. Push it, or pull first.' }
    $here
}
# The same question that an installed Mantel asks, with the keys it will have.
function Test-Signature([string] $folder) {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $folder 'mantel.json'))
    $text = [IO.File]::ReadAllText((Join-Path $folder 'mantel.json.sig')).Trim()
    $signature = [byte[]] @(for ($i = 0; $i -lt $text.Length; $i += 2) { [Convert]::ToByte($text.Substring($i, 2), 16) })
    foreach ($line in Get-Content -LiteralPath (Join-Path $root 'crates\setup\keys.txt')) {
        if ($line.Trim() -notmatch '^[0-9a-fA-F]{128}$') { continue }
        $line = $line.Trim()
        # What it is (ECS1), how long each half is, and the two halves.
        $blob = [byte[]] (@(0x45, 0x43, 0x53, 0x31, 32, 0, 0, 0) + @(for ($i = 0; $i -lt 128; $i += 2) { [Convert]::ToByte($line.Substring($i, 2), 16) }))
        $check = New-Object Security.Cryptography.ECDsaCng ([Security.Cryptography.CngKey]::Import($blob, [Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob))
        $check.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
        if ($check.VerifyData($bytes, $signature)) { return $true }
    }
    $false
}
function Test-Files([string] $folder, [string] $version) {
    foreach ($n in $names) { if (-not (Test-Path -LiteralPath (Join-Path $folder $n) -PathType Leaf)) { throw "$n is missing in $folder." } }
    $list = Get-Content -LiteralPath (Join-Path $folder 'mantel.json') -Raw | ConvertFrom-Json
    $zip = Get-Item -LiteralPath (Join-Path $folder 'mantel.zip')
    if ($list.version -cne $version) { throw "The files are of version $($list.version), not $version." }
    if ($zip.Length -ne $list.size -or (Get-FileHash -LiteralPath $zip.FullName -Algorithm SHA256).Hash -ne $list.sha256) { throw 'mantel.zip is not the one that mantel.json names.' }
    $null = & (Join-Path $PSScriptRoot 'phone-release.ps1') -Check (Join-Path $folder 'mantel-phone.apk')
    if (-not (Test-Signature $folder)) { throw 'No Mantel would believe this signature: its key is not in crates\setup\keys.txt.' }
}

$commit = Read-Commit
$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tag = "v$version"
# Drafts have no tag yet, so both are asked.
$there = @(Invoke-Tool 'gh release list' { gh release list --repo $repository --limit 200 --json tagName --jq '.[].tagName' })
if ($there -ccontains $tag -or (Invoke-Tool 'git tag' { git -C $root tag --list $tag })) { throw "$tag is on GitHub already. Raise the version, or delete the draft that was left there." }

if ($NoBuild) {
    if (-not (Test-Path -LiteralPath $made) -or [IO.File]::ReadAllText($made).Trim() -cne $commit) { throw 'The files were made from another commit. Run this without -NoBuild.' }
} else {
    if (Test-Path -LiteralPath $made) { Remove-Item -LiteralPath $made }
    & (Join-Path $PSScriptRoot 'package.ps1')
    & (Join-Path $PSScriptRoot 'release.ps1')
    & (Join-Path $PSScriptRoot 'phone-release.ps1')
    if ((Read-Commit) -cne $commit) { throw 'The commit changed while it was built.' }
    [IO.File]::WriteAllText($made, $commit)
}
Test-Files $out $version
Write-Host "Mantel $version is built from $($commit.Substring(0, 9)), signed and checked."
if (-not $Publish) { Write-Host 'Nothing was published. Add -Publish -NoBuild for that.'; return }

$files = @($names | ForEach-Object { Join-Path $out $_ })
$words = @(if ($Notes) { '--notes-file', (Resolve-Path -LiteralPath $Notes).ProviderPath } else { '--generate-notes' })
$null = Invoke-Tool 'The upload' { gh release create $tag $files --repo $repository --draft --target $commit --title "Mantel $version" $words }
$back = Join-Path ([IO.Path]::GetTempPath()) "mantel-publish-$PID"
$null = New-Item -ItemType Directory -Path $back
try {
    $null = Invoke-Tool 'Fetching the draft' { gh release download $tag --repo $repository --dir $back }
    Test-Files $back $version
    foreach ($n in $names) {
        if ((Get-FileHash -LiteralPath (Join-Path $back $n)).Hash -ne (Get-FileHash -LiteralPath (Join-Path $out $n)).Hash) { throw "$n arrived differently. The draft was not published." }
    }
} finally { Remove-Item -LiteralPath $back -Recurse -Force }
$null = Invoke-Tool 'Publishing' { gh release edit $tag --repo $repository --draft=false --latest }
Write-Host "Published: https://github.com/$repository/releases/tag/$tag"
