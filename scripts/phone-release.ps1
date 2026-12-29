# Builds the phone app and signs it with the key of phone-key.ps1: dist\release\mantel-phone.apk. Publishes nothing.
#
#   powershell -ExecutionPolicy Bypass -File scripts\phone-release.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\phone-release.ps1 -Check some.apk
#
# With -Check it only looks whether a file is signed with the key that phone\key.txt names, and prints its version.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param([string] $Check = '', [string] $Gradle = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$sdk = @($env:ANDROID_HOME, "$env:LOCALAPPDATA\Android\Sdk") | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (-not $sdk) { throw 'There is no Android SDK. Set ANDROID_HOME.' }
$tools = Join-Path $sdk 'build-tools\37.0.0'
$signer = Join-Path $tools 'apksigner.bat'

# Programs say what they do on the side that PowerShell takes for errors, so only the exit code counts.
function Invoke-Tool([string] $what, [scriptblock] $run) {
    $ErrorActionPreference = 'Continue'
    $said = & $run 2>$null
    if ($LASTEXITCODE -ne 0) { throw "$what did not work." }
    $said
}
function Test-App([string] $file) {
    $said = Invoke-Tool 'Checking the signature' { & $signer verify --min-sdk-version 33 --print-certs $file }
    $prints = @($said | Select-String 'certificate SHA-256 digest: ([0-9a-f]{64})' | ForEach-Object { $_.Matches[0].Groups[1].Value } | Select-Object -Unique)
    $ours = (Get-Content -LiteralPath (Join-Path $root 'phone\key.txt') -Raw).Trim()
    if ($prints.Count -ne 1 -or $prints[0] -cne $ours) { throw 'The phone app is not signed with the key in phone\key.txt.' }
    $first = @(Invoke-Tool 'Reading the app' { & (Join-Path $tools 'aapt2.exe') dump badging $file })[0]
    if ($first -notmatch "name='app\.mantel\.phone' versionCode='(\d+)' versionName='([^']+)'") { throw 'This is not the phone app of Mantel.' }
    if (@(Invoke-Tool 'Reading the app' { & (Join-Path $tools 'aapt2.exe') dump badging $file }) -match 'application-debuggable') { throw 'This app is one for tests.' }
    [regex]::Match($first, "versionName='([^']+)'").Groups[1].Value
}
if ($Check) { "Mantel for Android $(Test-App (Resolve-Path -LiteralPath $Check).ProviderPath)"; return }

$out = Join-Path $root 'dist\release\mantel-phone.apk'
$null = New-Item -ItemType Directory -Force -Path (Split-Path $out -Parent)
if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out }
$folder = Join-Path $env:USERPROFILE '.mantel-keys'
foreach ($n in 'phone.p12', 'phone.txt') { if (-not (Test-Path -LiteralPath (Join-Path $folder $n))) { throw "There is no $n in $folder. scripts\phone-key.ps1 makes the key, docs\PHONE.md says how to bring one back." } }
if (-not $Gradle) {
    $Gradle = @(Get-Command gradle.bat -ErrorAction SilentlyContinue | ForEach-Object { $_.Source }) + @(Get-Item "$env:USERPROFILE\tools\gradle-9.9*\bin\gradle.bat" -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }) | Select-Object -First 1
    if (-not $Gradle) { throw 'There is no Gradle. Name it with -Gradle.' }
}
$env:ANDROID_HOME = $sdk
$null = Invoke-Tool 'Building the phone app' { & $Gradle -p (Join-Path $root 'phone') -q --console=plain :app:assembleRelease }
$built = Join-Path $root 'phone\app\build\outputs\apk\release\app-release.apk'
$word = Get-Content -LiteralPath (Join-Path $folder 'phone.txt') | ConvertTo-SecureString
$env:MANTEL_PHONE_WORD = (New-Object Management.Automation.PSCredential 'mantel', $word).GetNetworkCredential().Password
try {
    $null = Invoke-Tool 'Signing the phone app' { & $signer sign --ks (Join-Path $folder 'phone.p12') --ks-type PKCS12 --ks-key-alias mantel --ks-pass env:MANTEL_PHONE_WORD --min-sdk-version 33 --v4-signing-enabled false --out $out $built }
} finally { Remove-Item Env:\MANTEL_PHONE_WORD }
$version = Test-App $out
Write-Host $out
Write-Host "  Mantel for Android $version"
