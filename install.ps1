$ErrorActionPreference = 'Stop'
$arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
if ($arch -ne 'X64') { throw 'The Windows release currently supports x64.' }
$asset = 'repodrop-x86_64-pc-windows-msvc.exe'
$base = 'https://github.com/itsvarp/repodrop/releases/latest/download'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('repodrop-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    $binary = Join-Path $temp $asset
    Invoke-WebRequest "$base/$asset" -OutFile $binary
    $checksum = (Invoke-WebRequest "$base/$asset.sha256").Content
    if ($checksum -is [byte[]]) { $checksum = [Text.Encoding]::UTF8.GetString($checksum) }
    $expected = ($checksum.Trim() -split '\s+')[0]
    if ($expected -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash $binary -Algorithm SHA256).Hash -ne $expected) {
        throw 'Download checksum does not match.'
    }
    $env:REPODROP_INSTALL_SHELL = 'powershell'
    $env:REPODROP_POWERSHELL_PROFILE = $PROFILE.CurrentUserAllHosts
    & $binary install
    if ($LASTEXITCODE -ne 0) { throw 'RepoDrop installation failed.' }
    # This installer runs in the user's PowerShell session, so activate it now too.
    . $PROFILE.CurrentUserAllHosts
} finally {
    Remove-Item $temp -Recurse -Force
    Remove-Item Env:REPODROP_INSTALL_SHELL -ErrorAction SilentlyContinue
    Remove-Item Env:REPODROP_POWERSHELL_PROFILE -ErrorAction SilentlyContinue
}
