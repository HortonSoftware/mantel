# Makes the key that releases are signed with, once, on the computer that publishes them.
#
#   powershell -ExecutionPolicy Bypass -File scripts\release-key.ps1
#
# The private half stays in the key store of Windows for this user and cannot be taken out of it. What is printed is the public half: it goes
# into crates\setup\keys.txt as a line of its own. If this computer is lost, make a new key and add its line; whoever has only the old one
# then installs once from a folder.
# ASCII only, because Windows PowerShell 5.1 reads a script without a mark as something else.
param([string] $Key = 'Mantel release')
$ErrorActionPreference = 'Stop'
if ([Security.Cryptography.CngKey]::Exists($Key)) {
    $made = [Security.Cryptography.CngKey]::Open($Key)
} else {
    $how = New-Object Security.Cryptography.CngKeyCreationParameters
    $how.ExportPolicy = [Security.Cryptography.CngExportPolicies]::None
    $how.KeyUsage = [Security.Cryptography.CngKeyUsages]::Signing
    $made = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, $Key, $how)
}
# Eight bytes say what it is; the rest is the key.
$public = $made.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
($public[8..71] | ForEach-Object { $_.ToString('x2') }) -join ''
