#Requires -Version 5.1
#Requires -RunAsAdministrator
# Windows PowerShell x64. Only install/remove this reviewed file set.
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'High')]
param([ValidateSet('Install','Upgrade','Uninstall')][string]$Action='Install')
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSEdition -ne 'Desktop' -or ![Environment]::Is64BitProcess) {
    throw 'Use 64-bit Windows PowerShell 5.1.'
}
$Expected = @{
# FILE_HASHES
}
if ($Expected.Count -notin @(4, 5)) { throw 'Use Deploy.ps1 from the verified build package.' }
$base = [Environment]::GetFolderPath('ProgramFiles')
$dest = Join-Path $base 'Seltrans'
$stage = Join-Path $base ("Seltrans-install-" + [Guid]::NewGuid().ToString('N'))
$backup = Join-Path $base ("Seltrans-prior-" + [Guid]::NewGuid().ToString('N'))
function Assert-SeltransPlainPath([string]$Path) {
    if ((Get-Item -LiteralPath $Path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing link: $Path"
    }
}
function Assert-SeltransPayload([string]$Folder) {
    foreach ($name in $Expected.Keys) {
        $file = Join-Path $Folder $name
        Assert-SeltransPlainPath $file
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $Expected[$name]) {
            throw "Unexpected file: $file"
        }
    }
}
function Remove-SeltransFiles([string]$Folder) {
    Assert-SeltransPlainPath $Folder
    foreach ($name in $Expected.Keys) {
        $file = Join-Path $Folder $name
        if (Test-Path -LiteralPath $file -PathType Leaf) {
            Assert-SeltransPlainPath $file
            [IO.File]::Delete($file)
        }
    }
    [IO.Directory]::Delete($Folder, $false)
}
Assert-SeltransPlainPath $base
if ($Action -eq 'Install') {
    if (Test-Path -LiteralPath $dest) { throw 'Directory exists. No overwrite.' }
} else {
    Assert-SeltransPlainPath $dest
    $existing = @(Get-ChildItem -LiteralPath $dest -Force)
    # Native MSVC builds link the loader statically. Accept both layouts on upgrade.
    $allowed = @($Expected.Keys) + @('WebView2Loader.dll')
    foreach ($item in $existing) {
        Assert-SeltransPlainPath $item.FullName
        if ($item.PSIsContainer -or $item.Name -notin $allowed) { throw 'Unrecognized installation; no changes.' }
    }
    if ($Action -eq 'Uninstall' -and $existing.Count -ne $Expected.Count) { throw 'Use the matching installation package.' }
    foreach ($name in @('seltrans.exe', 'seltrans-assist.exe', 'LICENSE')) {
        if (!(Test-Path -LiteralPath (Join-Path $dest $name) -PathType Leaf)) { throw 'Incomplete installation; inspect manually.' }
    }
    if (!(Test-Path -LiteralPath (Join-Path $dest 'seltrans-login.exe')) -and
        !(Test-Path -LiteralPath (Join-Path $dest 'WebView2Loader.dll'))) { throw 'Incomplete installation; inspect manually.' }
    if (Get-Process -Name seltrans,seltrans-assist,seltrans-login -ErrorAction SilentlyContinue) { throw 'Exit Seltrans in all sessions first.' }
}
if ($Action -eq 'Uninstall') {
    Assert-SeltransPayload $dest
    $tasks = @(Get-ScheduledTask -TaskPath '\' | Where-Object { $_.TaskName -match '^Seltrans (Login|Selection Reader) - S-' })
    if ($tasks.Count -gt 0) { throw 'Revoke login in each account first. See WINDOWS.md for cleanup.' }
    if ($PSCmdlet.ShouldProcess($dest, 'Remove this exact build; preserve all user settings')) {
        Remove-SeltransFiles $dest
    }
    return
}
Assert-SeltransPayload $PSScriptRoot
if (!$PSCmdlet.ShouldProcess($dest, "$Action reviewed files only, no login tasks")) { return }
$acl = New-Object System.Security.AccessControl.DirectorySecurity
$acl.SetSecurityDescriptorSddlForm('O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)')
[void][IO.Directory]::CreateDirectory($stage, $acl)
try {
    foreach ($name in $Expected.Keys) {
        $file = Join-Path $stage $name
        [IO.File]::Copy((Join-Path $PSScriptRoot $name), $file, $false)
        $security = New-Object System.Security.AccessControl.FileSecurity
        $security.SetSecurityDescriptorSddlForm('O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;BU)')
        [IO.File]::SetAccessControl($file, $security)
    }
    Assert-SeltransPayload $stage
    if ($Action -eq 'Upgrade') { [IO.Directory]::Move($dest, $backup) }
    try { [IO.Directory]::Move($stage, $dest) }
    catch {
        if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup, $dest) }
        throw
    }
    if ($Action -eq 'Upgrade') { Write-Output "Previous version retained in $backup" }
    Write-Output 'Start seltrans.exe tray from a NORMAL user shell. Login authorization is available in Settings.'
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-SeltransFiles $stage }
}
