<#
Builds the packages of a release into release\<version>:

    Syncject-<version>-windows-x64-portable.zip   folder Syncject with the program and its texts
    Syncject-<version>-windows-x64-user.msi       for a single user, no admin rights needed
    update.json                                   version and checksums, signed, read by the built-in updater
    SHA256SUMS.txt

    pwsh -File make-release.ps1

The MSI needs WiX 5 (NuGet package wix 5.0.2, unpacked): set SYNCJECT_WIX to the folder that contains it.
update.json needs the private key for UPDATE_KEY in crates\core\src\edition.rs: set SYNCJECT_SIGN_KEY to the file. A new pair comes from
"syncject.exe --update-keygen <file>". The key must never end up in the repository.
What is missing is left out with a warning. rclone is not part of the packages, Syncject downloads it on request.
#>
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$utf8 = [Text.UTF8Encoding]::new($false)

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
if (-not (Select-String -Path CHANGELOG.md -Pattern "^## $([regex]::Escape($version)) \(" -Quiet)) { throw "CHANGELOG.md has no section for $version." }

$cargo = (Get-Command cargo -ErrorAction Ignore).Source
if (-not $cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
# Paths of this computer do not belong into the exe
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$PSScriptRoot=syncject", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$rustup=rustup", '-Ctarget-feature=+crt-static') -join [char]0x1f
try {
    & $cargo test --workspace --release --locked
    if ($LASTEXITCODE) { throw 'The tests failed.' }
    & $cargo build --release --locked -p syncject-gui
    if ($LASTEXITCODE) { throw 'The build failed.' }
}
finally { Remove-Item Env:CARGO_ENCODED_RUSTFLAGS }
$exe = Join-Path $target 'release\syncject.exe'

$dist = Join-Path $PSScriptRoot "release\$version"
$stage = Join-Path $PSScriptRoot 'release\stage'
$app = Join-Path $stage 'Syncject'
foreach ($d in $dist, $stage) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
New-Item -ItemType Directory -Force $dist, $app | Out-Null

Copy-Item $exe "$app\syncject.exe"
Copy-Item CHANGELOG.md $app
[IO.File]::WriteAllText("$app\README.txt", (Get-Content README.txt -Raw).Replace('@VERSION@', $version), $utf8)
$licenses = "# Syncject and Frameject", (Get-Content LICENSE -Raw).TrimEnd(),
    '# Renderer', "From egui_software_backend by DGriffin91, https://github.com/DGriffin91/egui_software_backend, MIT or Apache-2.0.",
    (Get-Content vendor\frameject\src\render\LICENSE-MIT -Raw).TrimEnd(),
    '# Font Jost', (Get-Content vendor\frameject\assets\jost\OFL.txt -Raw).TrimEnd(),
    (Get-Content crates\gui\assets\LICENSES.txt -Raw)
[IO.File]::WriteAllText("$app\LICENSES.txt", ($licenses -join "`n`n"), $utf8)

$base = "Syncject-$version-windows-x64"
Compress-Archive -Path $app -DestinationPath "$dist\$base-portable.zip"

$wix = if ($env:SYNCJECT_WIX) { Join-Path $env:SYNCJECT_WIX 'wix\tools\net6.0\any\wix.dll' }
if ($wix -and (Test-Path $wix)) {
    $env:DOTNET_ROLL_FORWARD = 'Major'
    & dotnet $wix build installer\syncject.wxs -arch x64 -d "Version=$version" -d "Src=$app" -d "Icon=$PSScriptRoot\crates\gui\assets\syncject.ico" -o "$dist\$base-user.msi"
    if ($LASTEXITCODE) { throw 'The MSI could not be built.' }
    Remove-Item "$dist\$base-user.wixpdb" -ErrorAction Ignore
}
else { Write-Warning 'WiX not found (SYNCJECT_WIX), no MSI.' }
Remove-Item $stage -Recurse -Force

if ($env:SYNCJECT_SIGN_KEY) {
    # A window program: without -Wait PowerShell would not wait for it
    $sign = Start-Process $exe -ArgumentList '--update-sign', "`"$dist`"", "`"$env:SYNCJECT_SIGN_KEY`"", $version -Wait -PassThru -NoNewWindow
    if ($sign.ExitCode -or -not (Test-Path "$dist\update.json")) { throw 'update.json could not be written.' }
}
else { Write-Warning 'No key (SYNCJECT_SIGN_KEY), no update.json.' }

$sums = Get-ChildItem $dist -File | Sort-Object Name | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_.FullName).Hash.ToLower(), $_.Name }
[IO.File]::WriteAllText("$dist\SHA256SUMS.txt", ($sums -join "`n") + "`n", $utf8)
Get-ChildItem $dist | Select-Object Name, Length
