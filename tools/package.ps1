# Makes the two downloads and their checksums.
# Usage: tools/package.ps1 target/release dist
param([string]$Built, [string]$Out)
$ErrorActionPreference = 'Stop'
$gui = 'crates/gui'
$downloads = @{
    'dnspick-windows-x64'     = @("$Built/dnspick.exe", "$Built/dnspick-tui.exe")
    'dnspick-gui-windows-x64' = @("$Built/dnspick-gui.exe", "$gui/LICENSE-GPL-3.0.txt",
        "$gui/ui/fonts/Figtree-OFL.txt", "$gui/ui/fonts/Unbounded-OFL.txt")
}
foreach ($name in $downloads.Keys) {
    $folder = "$Out/$name"
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item ($downloads[$name] + 'LICENSE-MIT', 'LICENSE-APACHE') $folder
    $packages = if ($name -like '*gui*') { 'dnspick-gui' } else { 'dnspick-cli', 'dnspick-tui' }
    & "$PSScriptRoot/notices.ps1" $packages "$folder/THIRD-PARTY-LICENSES.txt"
    Compress-Archive "$folder/*" "$folder.zip"
    (Get-FileHash "$folder.zip").Hash.ToLower() + "  $name.zip`n" | Out-File "$folder.zip.sha256" -Encoding ascii -NoNewline
}
