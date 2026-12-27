# Prépare target\paquet\Declic-<version>.zip, le fichier à publier.
$ErrorActionPreference = 'Stop'
$projet = Split-Path $PSScriptRoot
$sortie = Join-Path $projet 'target\paquet'
$version = [regex]::Match((Get-Content "$projet\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value

# Sans cela, le programme contient le chemin du dossier personnel de la personne qui compile.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$avant = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$projet=declic") -join [char]0x1f
try { cargo build --release --manifest-path "$projet\Cargo.toml" --target-dir "$sortie\compilation" } finally { $env:CARGO_ENCODED_RUSTFLAGS = $avant }
if ($LASTEXITCODE -ne 0) { throw 'La compilation a échoué.' }
$exe = "$sortie\compilation\release\declic.exe"
$texte = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
if ($texte.IndexOf($env:USERNAME, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "Le programme contient encore le nom d'utilisateur." }

$dossier = "$sortie\Declic-$version"
if (Test-Path $dossier) { Remove-Item $dossier -Recurse }
New-Item -ItemType Directory $dossier | Out-Null
Copy-Item $exe, "$projet\installer.ps1", "$PSScriptRoot\Installer.cmd", "$PSScriptRoot\Desinstaller.cmd", "$PSScriptRoot\LISEZMOI.txt" $dossier
$licences = New-Item -ItemType Directory "$dossier\licences"
Copy-Item "$projet\LICENSE" "$licences\Declic.txt"
Copy-Item "$projet\assets\RethinkSans-OFL.txt" $licences
Copy-Item "$PSScriptRoot\windows-rs-MIT.txt" $licences
Compress-Archive $dossier "$dossier.zip" -Force
$h = (Get-FileHash "$dossier.zip").Hash.ToLower()
"$dossier.zip"
"$([math]::Round((Get-Item "$dossier.zip").Length / 1KB)) Ko, SHA-256 : $h"
