# Makes everything that is offered for download: the MSI, the portable zip and the install script,
# with checksums. Run from the repo root after `cargo build --release --workspace`.
# Usage: tools/package.ps1 target/release dist
param([string]$Built, [string]$Out)
$ErrorActionPreference = 'Stop'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$gui = 'crates/gui'
$folder = "$Out/dns-derby"
$zip = "$Out/dns-derby-portable-x64.zip"
$msi = "$Out/dns-derby-x64.msi"
if (Test-Path $folder) { Remove-Item $folder -Recurse }
New-Item -ItemType Directory $folder | Out-Null
Copy-Item "$Built/dns-derby-gui.exe", "$Built/dns-derby-tui.exe", "$Built/dns-derby.exe", LICENSE-MIT, LICENSE-APACHE,
    "$gui/LICENSE-GPL-3.0.txt", "$gui/ui/fonts/Figtree-OFL.txt", "$gui/ui/fonts/Unbounded-OFL.txt" $folder
& "$PSScriptRoot/notices.ps1" dns-derby-gui, dns-derby-cli, dns-derby-tui "$folder/THIRD-PARTY-LICENSES.txt"
Compress-Archive "$folder/*" $zip -Force
# An MSI version is only numbers, so 0.1.0-rc.1 becomes 0.1.0.
& "$PSScriptRoot/../installer/build-msi.ps1" $folder $msi ($version -replace '-.*')
Copy-Item installer/install.ps1 $Out
# What the window looks at to find a newer version.
$version | Out-File "$Out/version.txt" -Encoding ascii
foreach ($file in $zip, $msi) {
    (Get-FileHash $file).Hash.ToLower() + "  $(Split-Path $file -Leaf)`n" | Out-File "$file.sha256" -Encoding ascii -NoNewline
}
