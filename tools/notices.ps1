# Writes the licenses of every library that is built into one of the programs.
# Usage: tools/notices.ps1 dns-derby-cli,dns-derby-tui out.txt
param([string[]]$Packages, [string]$Out)
$ErrorActionPreference = 'Stop'
$select = $Packages | ForEach-Object { '-p'; $_ }
$used = cargo tree @select --locked -e normal --target x86_64-pc-windows-msvc --prefix none -f '{p}' |
    ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
if ($LASTEXITCODE -or -not $used) { throw 'cargo tree failed' }
$all = (cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | Out-String | ConvertFrom-Json).packages
$text = foreach ($p in $all | Where-Object { $_.source -and $used -contains "$($_.name) v$($_.version)" }) {
    '=' * 80
    "$($p.name) $($p.version), license: $($p.license)"
    if ($p.repository) { $p.repository }
    if ($p.authors) { "Authors: $($p.authors -join ', ')" }
    Get-ChildItem (Split-Path $p.manifest_path) -File |
        Where-Object Name -Match '^(licen[sc]e|copying|copyright|notice|unlicense)' |
        ForEach-Object { ''; "--- $($_.Name)"; [IO.File]::ReadAllText($_.FullName).Trim() }
    ''
}
[IO.File]::WriteAllLines([IO.Path]::Combine($PWD, $Out), [string[]]$text)
"$Out covers $(($text -like '*, license: *').Count) libraries"
