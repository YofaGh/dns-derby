# Really installs, upgrades and uninstalls what tools/package.ps1 made. Needs admin rights and changes
# PATH and the Start menu, so it only runs on a CI machine. Usage: tools/test-installers.ps1 dist
param([string]$Dist)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This is only for CI: it installs and removes DNS Derby on this computer.' }
$programs = 'dns-derby-gui.exe', 'dns-derby-tui.exe', 'dns-derby.exe'

function Assert([bool]$Ok, [string]$What) {
    if (-not $Ok) { throw "FAILED: $What" }
    Write-Host "ok: $What"
}
function Invoke-Msi([string]$Arguments) {
    $p = Start-Process msiexec -ArgumentList "$Arguments /qn /norestart /l*v msi.log" -Wait -PassThru
    if ($p.ExitCode) { Get-Content msi.log -Tail 60 | Out-Host }
    Assert ($p.ExitCode -eq 0) "msiexec $Arguments"
}
function Get-Installed {
    Get-ItemProperty HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* | Where-Object DisplayName -EQ 'DNS Derby'
}
function Get-RawPath([string]$Scope) {
    $key = if ($Scope -eq 'User') { Get-Item HKCU:\Environment }
           else { Get-Item 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment' }
    [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
}
function Assert-Works([string]$Folder, [string]$Scope, [string]$Menu) {
    foreach ($p in $programs) { Assert (Test-Path "$Folder\$p") "$p is installed" }
    & "$Folder\dns-derby.exe" --version | Out-Host
    Assert ($LASTEXITCODE -eq 0) 'the installed command line starts'
    $entries = @((Get-RawPath $Scope) -split ';' | Where-Object { $_.TrimEnd('\') -eq $Folder })
    Assert ($entries.Count -eq 1) 'the folder is on PATH once'
    Assert (Test-Path "$Menu\DNS Derby.lnk") 'the Start menu has it'
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut("$Menu\DNS Derby.lnk").TargetPath
    Assert ($target -eq "$Folder\dns-derby-gui.exe") 'the shortcut opens the window'
}
function Assert-Gone([string]$Folder, [string]$Scope, [string]$Menu, [string]$PathBefore) {
    Assert (-not (Test-Path $Folder)) 'the folder is gone'
    Assert (-not (Test-Path "$Menu\DNS Derby.lnk")) 'the shortcut is gone'
    Assert ((Get-RawPath $Scope).TrimEnd(';') -eq $PathBefore.TrimEnd(';')) 'PATH is as it was'
}

$settings = "$env:APPDATA\dns-derby\servers.json"
New-Item -ItemType Directory -Force (Split-Path $settings) | Out-Null
'{"servers":[],"disabled":["Google"]}' | Set-Content $settings

Write-Host '--- MSI'
$folder = "$env:ProgramFiles\DNS Derby"
$menu = [Environment]::GetFolderPath('CommonPrograms')
$before = Get-RawPath 'Machine'
& "$PSScriptRoot/../installer/build-msi.ps1" "$Dist/dns-derby" 'target/wix/old.msi' '0.0.1'
Invoke-Msi '/i target\wix\old.msi'
Assert (@(Get-Installed).DisplayVersion -eq '0.0.1') 'the old version is installed'
# The way the window does it: it closes, the MSI replaces it and the new one opens.
$env:TEST_MSI = "$(Resolve-Path $Dist)\dns-derby-x64.msi"
$env:TEST_EXE = "$folder\dns-derby-gui.exe"
# Not piped: the window keeps the pipe open, and PowerShell would wait for it forever.
cargo test --locked --release -p dns-derby-gui -- --ignored installs_an_msi
Assert ($LASTEXITCODE -eq 0) 'the update starts'
$window = $null
for ($i = 0; $i -lt 90 -and -not $window; $i++) {
    Start-Sleep 1
    $window = Get-Process dns-derby-gui -ErrorAction SilentlyContinue | Where-Object Path -EQ $env:TEST_EXE
}
Assert ([bool]$window) 'the window opens after the update'
$window | Stop-Process
$window | Wait-Process
$installed = @(Get-Installed)
Assert ($installed.Count -eq 1 -and $installed[0].DisplayVersion -ne '0.0.1') 'the upgrade replaced the old version'
Assert-Works $folder 'Machine' $menu
Invoke-Msi "/x $Dist\dns-derby-x64.msi"
Assert (@(Get-Installed).Count -eq 0) 'it is no longer listed'
Assert-Gone $folder 'Machine' $menu $before

Write-Host '--- install.ps1'
$folder = "$env:LOCALAPPDATA\Programs\DNS Derby"
$menu = [Environment]::GetFolderPath('Programs')
# An entry with a variable in it must stay unexpanded.
$before = (@(Get-RawPath 'User').TrimEnd(';') + '%USERPROFILE%\test-bin' | Where-Object { $_ }) -join ';'
Set-ItemProperty HKCU:\Environment Path $before -Type ExpandString
$served = Join-Path ([IO.Path]::GetTempPath()) 'dns-derby-served'
New-Item -ItemType Directory -Force $served | Out-Null
Copy-Item "$Dist/dns-derby-portable-x64.zip*" $served
$server = Start-Process python -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '-d', $served -PassThru
$env:DNS_DERBY_BASE_URL = 'http://127.0.0.1:8765'
# In Windows PowerShell, the way most people run it. Returns whether it worked.
# Called directly: through Start-Process it would get PowerShell 7's module folders and miss commands.
function Invoke-Script([string[]]$More) {
    powershell -NoProfile -ExecutionPolicy Bypass -File "$Dist\install.ps1" @More | Out-Host
    $LASTEXITCODE -eq 0
}
try {
    Start-Sleep 3
    Assert (Invoke-Script) 'install'
    Assert-Works $folder 'User' $menu
    Assert (Invoke-Script) 'install again over it'
    Assert-Works $folder 'User' $menu

    $open = Start-Process "$folder\dns-derby.exe" 'test', 'example.com' -PassThru
    Assert (-not (Invoke-Script)) 'refuses while a program is running'
    if (-not $open.HasExited) { Stop-Process -Id $open.Id }
    $open.WaitForExit()

    ('0' * 64) + '  dns-derby-portable-x64.zip' | Set-Content "$served\dns-derby-portable-x64.zip.sha256"
    Assert (-not (Invoke-Script)) 'refuses a damaged download'
    Assert-Works $folder 'User' $menu

    Assert (Invoke-Script '-Uninstall') 'uninstall'
    Assert-Gone $folder 'User' $menu $before
} finally {
    Stop-Process -Id $server.Id
}
Assert ((Get-Content $settings -Raw) -match 'Google') 'the settings are still there'
