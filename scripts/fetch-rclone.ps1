# Holt die getestete Fassung von rclone nach bin\rclone.exe. Version und Prüfsumme stehen in crates\core\src\rclone_get.rs.
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$source = Get-Content (Join-Path $repo 'crates\core\src\rclone_get.rs') -Raw
$version = [regex]::Match($source, 'VERSION: &str = "([^"]+)"').Groups[1].Value
$expected = [regex]::Match($source, 'SHA256: &str = "([0-9a-f]{64})"').Groups[1].Value
if (-not $version -or -not $expected) { throw 'Version oder Prüfsumme in rclone_get.rs nicht gefunden' }

$bin = Join-Path $repo 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
$zip = Join-Path $bin 'rclone.zip'
$extract = Join-Path $bin 'rclone-neu'
try {
    Invoke-WebRequest "https://downloads.rclone.org/v$version/rclone-v$version-windows-amd64.zip" -OutFile $zip -UseBasicParsing
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($actual -ne $expected) { throw "Prüfsumme falsch: erwartet $expected, erhalten $actual" }
    if (Test-Path $extract) { Remove-Item -Recurse -Force $extract }
    Expand-Archive $zip -DestinationPath $extract
    Copy-Item (Join-Path $extract "rclone-v$version-windows-amd64\rclone.exe") (Join-Path $bin 'rclone.exe') -Force
}
finally { Remove-Item $zip, $extract -Recurse -Force -ErrorAction Ignore }
"rclone $version nach $bin\rclone.exe kopiert"
