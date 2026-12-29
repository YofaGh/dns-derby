# DNS Derby installer for Windows: no admin rights needed.
#
#   Install or update:  irm https://github.com/YofaGh/dns-derby/releases/latest/download/install.ps1 | iex
#   Uninstall:          & ([scriptblock]::Create((irm https://github.com/YofaGh/dns-derby/releases/latest/download/install.ps1))) -Uninstall
#
# Puts the three programs in %LOCALAPPDATA%\Programs\DNS Derby (checked against the SHA-256 from the
# release), adds a Start menu shortcut and puts the folder on your PATH. Settings are never touched.
param(
    [switch]$Uninstall,
    # A release tag like v0.2.0; the newest release when left out.
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # the progress bar makes downloads much slower
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repo = 'YofaGh/dns-derby'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\DNS Derby'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'DNS Derby.lnk'

# Adds the folder to the user's PATH or takes it out, and leaves everything else in it as it was.
function Set-UserPath([bool]$Add) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $old = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $parts = @($old -split ';' | Where-Object { $_ -and $_.TrimEnd('\') -ne $dir })
        if ($Add) { $parts += $dir }
        $new = $parts -join ';'
        if ($new -ne $old.TrimEnd(';')) {
            $key.SetValue('Path', $new, 'ExpandString')
            # Setting any variable this way tells Windows that the environment has changed.
            [Environment]::SetEnvironmentVariable('DNS_DERBY_REFRESH', $null, 'User')
        }
    } finally {
        $key.Close()
    }
}

# Replacing or removing a program fails while it runs, so ask first instead of killing it.
$running = Get-Process dns-derby* -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" }
if ($running) {
    throw 'DNS Derby is running. Close it, then run this again.'
}

if ($Uninstall) {
    Set-UserPath $false
    foreach ($path in $shortcut, $dir) {
        if (Test-Path $path) { Remove-Item $path -Recurse }
    }
    Write-Host 'DNS Derby is removed. Your list and settings are still in' (Join-Path $env:APPDATA 'dns-derby')
    Write-Host 'Your DNS stays as it is. To go back to automatic: Windows Settings, Network & internet,'
    Write-Host 'your connection, DNS server assignment.'
    return
}

$base = if ($env:DNS_DERBY_BASE_URL) { $env:DNS_DERBY_BASE_URL } # for testing against a local copy
        elseif ($Version) { "https://github.com/$repo/releases/download/$Version" }
        else { "https://github.com/$repo/releases/latest/download" }
$zip = 'dns-derby-portable-x64.zip'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('dns-derby-' + [guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
    Write-Host 'Downloading DNS Derby...'
    Invoke-WebRequest "$base/$zip" -OutFile "$tmp\$zip" -UseBasicParsing
    Invoke-WebRequest "$base/$zip.sha256" -OutFile "$tmp\sum" -UseBasicParsing
    $want = ((Get-Content "$tmp\sum" -Raw).Trim() -split '\s+')[0].ToLower()
    $got = (Get-FileHash "$tmp\$zip" -Algorithm SHA256).Hash.ToLower()
    if ($want -ne $got) {
        throw "Checksum mismatch: expected $want, got $got. Nothing was installed."
    }
    Expand-Archive "$tmp\$zip" "$tmp\new"

    if (Test-Path $dir) { Remove-Item $dir -Recurse }
    New-Item -ItemType Directory -Force (Split-Path $dir) | Out-Null
    Move-Item "$tmp\new" $dir
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = Join-Path $dir 'dns-derby-gui.exe'
    $link.WorkingDirectory = $dir
    $link.Save()
    Set-UserPath $true
} finally {
    Remove-Item $tmp -Recurse -ErrorAction SilentlyContinue
}

Write-Host "Installed to $dir"
Write-Host 'Start it from the Start menu: DNS Derby. In a new terminal: dns-derby or dns-derby-tui.'
