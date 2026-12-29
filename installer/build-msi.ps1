# Builds the MSI from a folder that tools/package.ps1 has filled. Run from the repo root.
# Needs WiX Toolset v3 (the WIX environment variable points at it).
param([string]$Files, [string]$Out, [string]$Version)
$ErrorActionPreference = 'Stop'
if (-not $env:WIX) { throw 'WiX Toolset v3 is needed to build the MSI: https://github.com/wixtoolset/wix3/releases' }
$bin = Join-Path $env:WIX 'bin'
$obj = 'target\wix'
New-Item -ItemType Directory -Force $obj | Out-Null

# The license page shows the GPL, because the window is under it.
$text = (Get-Content "$Files\LICENSE-GPL-3.0.txt" -Raw).Replace('\', '\\').Replace('{', '\{').Replace('}', '\}')
$rtf = '{\rtf1\ansi\deff0{\fonttbl{\f0 Consolas;}}\f0\fs16 ' + ($text -replace "`r?`n", "\par`n") + '}'
Set-Content -Path "$obj\License.rtf" -Value $rtf -Encoding ascii

& "$bin\candle.exe" -nologo -arch x64 "-dVersion=$Version" "-dFiles=$Files" "-dLicense=$obj\License.rtf" `
    -out "$obj\dns-derby.wixobj" installer\dns-derby.wxs
if ($LASTEXITCODE) { throw 'candle failed' }
& "$bin\light.exe" -nologo -ext WixUIExtension -ext WixUtilExtension -spdb -out $Out "$obj\dns-derby.wixobj"
if ($LASTEXITCODE) { throw 'light failed' }
