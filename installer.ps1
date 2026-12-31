# Installe Déclic pour l'utilisateur courant et le lance avec Windows.
# Relancer ce script met à jour la version installée. Aucun droit administrateur requis.
#
#   .\installer.ps1                 installe ou met à jour
#   .\installer.ps1 -Desinstaller   retire le programme, garde le journal
param([switch]$Desinstaller)
$ErrorActionPreference = 'Stop'

$dossier = Join-Path $env:LOCALAPPDATA 'Programs\Declic'
$exe = Join-Path $dossier 'declic.exe'
$raccourci = Join-Path ([Environment]::GetFolderPath('Startup')) 'Declic.lnk'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Déclic.lnk'
$copie = Join-Path $dossier 'ancien-demarrage.lnk'
$shell = New-Object -ComObject WScript.Shell

Add-Type -Namespace Declic -Name Fenetre -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string classe, IntPtr titre);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint message, IntPtr w, IntPtr l);
'@

function Close-Declic([string]$nom) {
    # Fermeture normale (WM_CLOSE) : les derniers totaux sont enregistrés avant de quitter.
    foreach ($classe in "$nom-ecran", $nom) {
        $h = [Declic.Fenetre]::FindWindow($classe, [IntPtr]::Zero)
        if ($h -ne [IntPtr]::Zero) { [void][Declic.Fenetre]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    }
    for ($i = 0; $i -lt 50; $i++) {
        # La fenêtre disparaît avant le programme, et l'écran est un programme à part : attendre la fin des deux.
        $reste = Get-Process $nom -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$env:LOCALAPPDATA\Programs\*" }
        if (-not $reste -and [Declic.Fenetre]::FindWindow($nom, [IntPtr]::Zero) -eq [IntPtr]::Zero) { return }
        Start-Sleep -Milliseconds 100
    }
    throw "$nom ne se ferme pas. Quitte-le depuis son icône, puis relance ce script."
}

function Test-NotreRaccourci([string]$lien) { (Test-Path $lien) -and $shell.CreateShortcut($lien).TargetPath -eq $exe }

function New-Raccourci([string]$lien, [string]$arguments) {
    $l = $shell.CreateShortcut($lien)
    $l.TargetPath = $exe
    $l.Arguments = $arguments
    $l.WorkingDirectory = $dossier
    $l.Description = 'Déclic, journal de frappe'
    $l.Save()
}

if ($Desinstaller) {
    Close-Declic 'Declic'
    foreach ($lien in $raccourci, $menu) { if (Test-NotreRaccourci $lien) { Remove-Item $lien } }
    if (Test-Path $exe) { Remove-Item $exe }
    Write-Host "Déclic est retiré. Ton journal reste dans $env:LOCALAPPDATA\Declic."
    if (Test-Path $copie) { Write-Host "L'ancien raccourci de démarrage est toujours dans $copie." }
    return
}

$source = @("$PSScriptRoot\declic.exe", "$PSScriptRoot\target\release\declic.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $source) { throw 'declic.exe est introuvable. Place-le à côté de ce script, ou lance : cargo build --release' }

if (-not [Environment]::Is64BitOperatingSystem -or [Environment]::OSVersion.Version.Build -lt 17763) { throw 'Déclic demande Windows 10 (version 1809 ou plus récente) ou Windows 11, en 64 bits.' }
# Ce réglage bloque tout programme non signé, sans exception possible : autant le dire avant de commencer.
$controle = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy' -ErrorAction SilentlyContinue).VerifiedAndReputablePolicyState
if ($controle -eq 1) { throw "Le « Contrôle intelligent des applications » de Windows est actif sur ce PC. Il bloque les programmes non signés, dont Déclic. Rien n'a été installé." }
$premiereFois = -not (Test-Path (Join-Path $env:LOCALAPPDATA 'Declic')) -and -not (Test-Path (Join-Path $env:LOCALAPPDATA 'WinWPM'))

New-Item -ItemType Directory -Force $dossier | Out-Null
Close-Declic 'Declic'
Copy-Item $source $exe -Force

# Déclic s'appelait WinWPM : reprendre son journal, puis le remplacer.
$ancienExe = Join-Path $env:LOCALAPPDATA 'Programs\WinWPM\winwpm.exe'
$ancienRaccourci = Join-Path ([Environment]::GetFolderPath('Startup')) 'WinWPM.lnk'
$anciennesDonnees = Join-Path $env:LOCALAPPDATA 'WinWPM'
$donnees = Join-Path $env:LOCALAPPDATA 'Declic'
Close-Declic 'WinWPM'
if (Test-Path $anciennesDonnees) {
    if (Test-Path $donnees) {
        Write-Warning "Un journal Déclic existe déjà : celui de WinWPM reste dans $anciennesDonnees."
    } else {
        Move-Item $anciennesDonnees $donnees
        Write-Host 'Le journal et les applications autorisées de WinWPM sont repris.'
    }
}
if (Test-Path $ancienRaccourci) {
    if ($shell.CreateShortcut($ancienRaccourci).TargetPath -ne $ancienExe) {
        Copy-Item $ancienRaccourci $copie -Force
        Write-Host "L'ancien raccourci de démarrage est remplacé. Copie : $copie"
    }
    Remove-Item $ancienRaccourci
}
if (Test-Path $ancienExe) { Remove-Item $ancienExe }

New-Raccourci $raccourci ''
# Dans le menu Démarrer, sauf si une autre application y porte déjà ce nom.
if (-not (Test-Path $menu) -or (Test-NotreRaccourci $menu)) { New-Raccourci $menu '--ouvrir' }

# Un fichier téléchargé garde sa marque d'origine : Windows peut demander confirmation, et c'est à la personne de répondre.
$attente = 50
if (Get-Item $exe -Stream Zone.Identifier -ErrorAction SilentlyContinue) {
    Write-Host 'Windows peut afficher « Windows a protégé votre ordinateur ». Pour lancer Déclic : Informations complémentaires, puis Exécuter quand même.'
    $attente = 1200
}

# Lancement par le raccourci lui-même, comme le fera Windows.
Start-Process explorer.exe "`"$raccourci`""
for ($i = 0; $i -lt $attente -and [Declic.Fenetre]::FindWindow('Declic', [IntPtr]::Zero) -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 100 }
if ([Declic.Fenetre]::FindWindow('Declic', [IntPtr]::Zero) -eq [IntPtr]::Zero) { throw "Déclic est installé dans $dossier mais n'a pas démarré." }
Write-Host "Déclic est installé dans $dossier et tourne."

# Windows retient à part les programmes désactivés : ne pas passer outre, mais le dire.
$cle = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder'
$etat = (Get-ItemProperty $cle -ErrorAction SilentlyContinue).'Declic.lnk'
if ($etat -and ($etat[0] -band 1)) {
    Write-Warning 'Windows a désactivé son démarrage. Réactive Déclic dans le Gestionnaire des tâches, onglet Applications de démarrage.'
} else {
    Write-Host 'Il se lancera à chaque ouverture de session.'
}

if ($premiereFois) {
    Write-Host "Pour l'ouvrir : cherche « Déclic » dans le menu Démarrer, ou clique sur le « D » près de l'horloge."
    Start-Process $exe '--ecran'
}
