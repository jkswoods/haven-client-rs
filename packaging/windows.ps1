# Bundle both Windows downloads. Exercise setup only on a clean hosted runner.
param([Parameter(Mandatory)][string]$Version, [switch]$SmokeTest)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+(-[a-zA-Z0-9.-]+)?$') { throw 'Invalid version' }
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
New-Item -Type Directory -Path $dist -Force | Out-Null
$binary = Join-Path $root 'target\release\haven-native.exe'
$portable = Join-Path $dist 'Haven-Native-Windows-x64.exe'
$setup = Join-Path $dist 'Haven-Native-Windows-x64-Setup.exe'
Copy-Item $binary $portable -Force
$compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1
if (!$compiler) {
    $compiler = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'
}
if (!(Test-Path $compiler)) { throw 'Install Inno Setup 6.3 or newer.' }
& $compiler "/DHavenVersion=$Version" (Join-Path $PSScriptRoot 'windows.iss')
if ($LASTEXITCODE -ne 0 -or !(Test-Path $setup)) { throw 'Windows setup build failed.' }

if (!$SmokeTest) { return }
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:HAVEN_CI_ENVIRONMENT -ne 'github-hosted') {
    throw 'Installer smoke tests require a disposable GitHub-hosted runner.'
}
function Invoke-CheckedProcess([string]$FilePath, [string[]]$Arguments) {
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw "Process failed with exit code $($process.ExitCode)" }
}
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Haven Native'
$installed = Join-Path $folder 'haven-native.exe'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Haven Native.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Haven Native.lnk'
$uninstall = Join-Path $folder 'unins000.exe'
foreach ($item in @($folder, $menu, $desktop)) {
    if (Test-Path $item) { throw "Unexpected existing installation at $item" }
}
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$loginName = 'Haven Native'
$loginCommand = '"' + $installed + '" --start-at-login'
function Assert-LoginItem([string]$Expected) {
    $actual = (Get-ItemProperty -LiteralPath $runKey -Name $loginName -ErrorAction SilentlyContinue).$loginName
    if ([string]$actual -cne $Expected) { throw 'Unexpected start at login registration.' }
}
Assert-LoginItem ''
$silent = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
$expected = (Get-FileHash $portable).Hash
foreach ($pass in @('Install','Reinstall')) {
    Write-Host "$pass and test Haven Native"
    Invoke-CheckedProcess $setup ($silent + '/TASKS=desktopicon')
    Assert-LoginItem ''
    if ((Get-FileHash $installed).Hash -ne $expected) { throw 'Installed EXE differs from the portable build.' }
    if ((Get-FileHash (Join-Path $folder 'THIRD-PARTY-NOTICES.txt')).Hash -ne (Get-FileHash (Join-Path $root 'THIRD-PARTY-NOTICES.txt')).Hash) {
        throw 'Missing third-party notices.'
    }
    foreach ($link in @($menu, $desktop)) {
        if (!(Test-Path $link)) { throw "Missing shortcut at $link" }
        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
        if ($shortcut.TargetPath -ne $installed) { throw 'Incorrect shortcut target.' }
    }
    Invoke-CheckedProcess $installed @('--update-health-check', $Version)
}
Invoke-CheckedProcess $uninstall $silent
foreach ($item in @($installed, $menu, $desktop)) {
    if (Test-Path $item) { throw "Uninstall left $item behind" }
}
Assert-LoginItem ''
Write-Host 'Installation, shortcuts, second install, executable checks and uninstall passed.'

# In the disposable VM, exercise an explicit opt-in and later in-app opt-out.
Invoke-CheckedProcess $setup ($silent + '/TASKS=startatlogin')
Assert-LoginItem $loginCommand
Invoke-CheckedProcess $setup $silent
Assert-LoginItem $loginCommand
Remove-ItemProperty -LiteralPath $runKey -Name $loginName
Invoke-CheckedProcess $setup $silent
Assert-LoginItem ''
Set-ItemProperty -LiteralPath $runKey -Name $loginName -Value $loginCommand
Invoke-CheckedProcess $uninstall $silent
Assert-LoginItem ''

# Uninstalling the installed copy must not remove a portable copy's entry.
$otherCommand = '"' + $portable + '" --start-at-login'
Set-ItemProperty -LiteralPath $runKey -Name $loginName -Value $otherCommand
try {
    Invoke-CheckedProcess $setup ($silent + '/TASKS=startatlogin')
    Assert-LoginItem $otherCommand
    Invoke-CheckedProcess $uninstall $silent
    Assert-LoginItem $otherCommand
} finally {
    Assert-LoginItem $otherCommand
    Remove-ItemProperty -LiteralPath $runKey -Name $loginName
}
Write-Host 'Start at login defaults, opt-in, upgrade, opt-out, uninstall and portable copy checks passed.'
