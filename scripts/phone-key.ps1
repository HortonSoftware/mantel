# Makes the key that the phone app of a release is signed with. Once, on the computer that releases.
#
#   powershell -ExecutionPolicy Bypass -File scripts\phone-key.ps1
#
# The key is in %USERPROFILE%\.mantel-keys, with its password beside it, which only this user on this computer can read. Keep a copy of both
# somewhere else: Android updates an app only with the same key, so without it everybody has to remove the app and pair again.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
$ErrorActionPreference = 'Stop'
$folder = Join-Path $env:USERPROFILE '.mantel-keys'
$key = Join-Path $folder 'phone.p12'
$word = Join-Path $folder 'phone.txt'
if ((Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $word)) { throw "There is a key in $folder already." }
$tool = Join-Path "$env:JAVA_HOME" 'bin\keytool.exe'
if (-not $env:JAVA_HOME -or -not (Test-Path -LiteralPath $tool)) { $tool = (Get-Command keytool.exe).Source }

$null = New-Item -ItemType Directory -Force -Path $folder
$null = & icacls.exe $folder /inheritance:r /grant:r "*$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value):(OI)(CI)F"
if ($LASTEXITCODE -ne 0) { throw 'The folder could not be closed to others.' }
$random = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($random)
$plain = ($random | ForEach-Object { $_.ToString('x2') }) -join ''
ConvertTo-SecureString $plain -AsPlainText -Force | ConvertFrom-SecureString | Set-Content -LiteralPath $word -Encoding ascii
$env:MANTEL_PHONE_WORD = $plain
try {
    # It says what it does on the side that PowerShell takes for errors.
    $ErrorActionPreference = 'Continue'
    & $tool -genkeypair -keystore $key -storetype PKCS12 -alias mantel -keyalg RSA -keysize 4096 -sigalg SHA256withRSA -validity 36500 -dname 'CN=Mantel' -storepass:env MANTEL_PHONE_WORD 2>$null
    if ($LASTEXITCODE -ne 0) { throw 'The key could not be made.' }
    $said = & $tool -list -v -keystore $key -alias mantel -storepass:env MANTEL_PHONE_WORD 2>$null
} finally { Remove-Item Env:\MANTEL_PHONE_WORD }
$print = ($said | Select-String 'SHA256:\s*([0-9A-F:]{95})').Matches[0].Groups[1].Value.Replace(':', '').ToLower()
Write-Host "The key is in $folder. Its fingerprint, for phone\key.txt:"
Write-Host $print
