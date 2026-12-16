# Tests GitHub ciblés (.github\workflows\tests.yml, job « Ce qui est à retester ») : d'après les fichiers changés par un
# envoi, ce qui doit être retesté. Tout ce qui n'est pas touché ne tourne pas ; dans le doute, une étape tourne.
#
#   .\outils\cibles-ci.ps1 -Avant <sha> -Apres <sha>    fichiers changés entre ces deux commits (git diff)
#   .\outils\cibles-ci.ps1 -Avant <sha> -Apres <sha> -Publication   une publication : -Avant vient de
#                                                       outils\base-publication.ps1 (tout ce qui a changé depuis la
#                                                       dernière version publiée ou la dernière suite complète au vert)
#   .\outils\cibles-ci.ps1 -Fichiers a,b                une liste donnée (essais sur le PC)
#   .\outils\cibles-ci.ps1 -Complet -Raison '...'       tout
#
# Rend un objet (complet, publication, raison, crates, etapes) et, sur GitHub, l'écrit dans $env:GITHUB_OUTPUT :
#   complet  true : tout tourne, comme avant (constructions de publication, zip, contrat avec le vrai Mindset...)
#   crates   les crates Rust à tester (« a b c ») : celles qui ont un fichier changé, celles qui en dépendent (Cargo.toml,
#            dépendances par chemin), et les liens cachés notés plus bas ; vide : pas de cargo test
#   etapes   les étapes PowerShell du job « tests » à lancer, entre virgules (« ,aide,pont, »)
#
# Mode complet d'office : Cargo.lock, le Cargo.toml du workspace, rust-toolchain.toml, deny.toml, .github, ce script, un
# fichier testé seulement en mode complet (construction de publication, zip, contrat), un fichier de rust\ hors des
# crates ; et aussi une nouvelle branche ou un envoi dont le commit d'avant est introuvable. Le numéro de version seul
# (commit de version de outils\publier.ps1) ne compte pas (16/12, demande de Jordan : une publication retestait toute
# l'appli, 27 minutes) : release.yml construit le zip de ce commit et passe le contrat avec le vrai Mindset dessus.
param(
    [string]$Avant = '',
    [string]$Apres = '',
    [string[]]$Fichiers = @(),
    [switch]$Publication,
    [switch]$Complet,
    [string]$Raison = ''
)
$ErrorActionPreference = 'Stop'
$racine = Split-Path $PSScriptRoot -Parent

# --- La table « étape PowerShell -> fichiers qu'elle teste » (relevée dans chaque script : modules lus, cas, programmes
# compilés). « Nevermind/fichiers/modules/* » : le script parcourt tous les modules, ou copie et lance l'Aide entière.
$mod = 'Nevermind/fichiers/modules'
function Get-Modules([string[]]$Noms) { foreach ($n in $Noms) { "$mod/$n.ps1" } }
$lireCas = @('outils/lire-cas.ps1', 'cas/aide/*')
$lanceur = @('outils/lanceur.cs', 'outils/lanceur.manifest')
# NevermindPont.dll (outils\construire-pont.ps1) : construite seulement si une étape qui s'en sert tourne
$dll = @('rust/nevermind-pont/*', 'rust/aide-regles/*', 'outils/construire-pont.ps1', 'outils/pont-essai.ps1', 'Nevermind/fichiers/Nevermind.ps1')
$table = [ordered]@{
    'analyse'            = @('Nevermind/*.ps1', 'Nevermind/*.psm1', 'Nevermind/*.psd1')
    'aide'               = @('outils/tester-aide.ps1', 'Nevermind/fichiers/NevermindAide.ps1', "$mod/natif.cs") + (Get-Modules 'aide-actions') + $lireCas
    'aide-environnement' = @('outils/tester-aide-environnement.ps1', 'Nevermind/fichiers/*') + $lireCas + $lanceur
    'aide-systeme'       = @('outils/tester-aide-systeme.ps1', 'outils/essai-aide-reelle.ps1', 'Nevermind/fichiers/*') + $lireCas + $lanceur + $dll
    'declarations'       = @('outils/tester-declarations.ps1', "$mod/*")
    'presentmon'         = @('outils/tester-presentmon.ps1', 'Nevermind/fichiers/*')
    'desinstallation'    = @('outils/tester-desinstallation.ps1', 'Nevermind/fichiers/Nevermind.ps1', 'Nevermind/fichiers/*.bat') + (Get-Modules 'donnees', 'systeme') + $lanceur
    'donnees'            = @('outils/tester-donnees.ps1') + (Get-Modules 'accueil-console', 'analyse', 'assistance', 'donnees', 'evenements', 'interface', 'jeu', 'microsoft', 'onglets', 'systeme', 'themes')
    'memoire'            = @('outils/tester-memoire.ps1', "$mod/*") + $dll
    'bibliotheque'       = @('outils/tester-bibliotheque.ps1') + (Get-Modules 'analyse', 'bibliotheque', 'jeu', 'optimisations')
    'securite'           = @('outils/tester-securite.ps1', 'Nevermind/fichiers/Nevermind.ps1') + (Get-Modules 'securite', 'mises-a-jour')
    'fluidite'           = @('outils/tester-fluidite.ps1', 'Nevermind/fichiers/NevermindAide.ps1', "$mod/*")
    'reseau'             = @('outils/tester-reseau.ps1', 'Nevermind/fichiers/Nevermind.ps1', "$mod/*")
    'fps'                = @('outils/tester-fps.ps1', "$mod/natif.cs") + (Get-Modules 'aide-client', 'assistance', 'diagnostic-fps', 'donnees', 'jeu')
    'panneau'            = @('outils/tester-panneau.ps1') + (Get-Modules 'accueil-console', 'ecran-panneau', 'ecran-pc')
    'theme'              = @('outils/tester-theme.ps1', "$mod/*")
    'pont'               = @('outils/tester-pont.ps1', 'Nevermind/fichiers/Nevermind.ps1', "$mod/*") + $lireCas + $dll
}
# (toujours, car rapides et faites pour tout le dépôt : outils\verifier.ps1 et outils\tester-renommage.ps1, qui cherche
# l'ancien nom dans tous les fichiers ; elles n'ont pas d'entrée ici)

# --- Ce qui met en mode complet
$declencheurs = [ordered]@{
    'rust/Cargo.lock'                    = 'Cargo.lock (bibliothèques)'
    'rust/Cargo.toml'                    = 'Cargo.toml du workspace'
    'rust/rust-toolchain.toml'           = 'version de Rust'
    'rust/deny.toml'                     = 'règles de cargo deny'
    'rust/rustfmt.toml'                  = 'règles de mise en forme'
    'rust/.cargo/*'                      = 'options de construction de cargo'
    '.github/*'                          = 'fichiers de GitHub'
    'outils/cibles-ci.ps1'               = 'ce tri lui-même'
    # (testés seulement en mode complet : construction de publication, zip, contrat avec le vrai Mindset, mise à jour)
    'outils/construire-rust.ps1'         = 'construction de publication'
    'outils/contenu-rust.ps1'            = 'contenu du zip'
    'outils/zip-rust.ps1'                = 'zip'
    'outils/verifier-zip-rust.ps1'       = 'contrôle du zip'
    'outils/version-rust.ps1'            = 'numéro de version'
    'outils/LISEZMOI-rust.txt'           = 'LISEZMOI du zip'
    'outils/verifier-imports.ps1'        = 'contrôle du runtime C'
    'outils/entree-apps-*.json'          = 'contrat avec Mindset'
    'outils/tester-maj-rust.ps1'         = 'mise à jour depuis 1.15.6'
    'outils/tester-desinstalleur-rust.ps1' = 'désinstalleur pour de vrai'
    'Nevermind/fichiers/outils-tiers/*'  = 'PresentMon livré dans le zip'
}

# --- Les fichiers où outils\version-rust.ps1 écrit le numéro de version
$fichiersVersion = 'rust/nevermind-appli/Cargo.toml', 'rust/Cargo.lock', 'Nevermind/fichiers/Nevermind.ps1', 'outils/LISEZMOI-rust.txt'

# --- Liens entre crates que les Cargo.toml ne disent pas (relevés dans le code : #[path], build.rs, tests qui lisent des
# fichiers hors de leur crate). « code » : le code compilé change, ceux qui en dépendent sont retestés aussi ; « lecture » :
# seuls les tests de ces crates relisent le fichier.
$liensCode = @(
    @('rust/nevermind-aide/*', 'nevermind-desinstalleur'),                       # (#[path] : le code de l'Aide repris)
    @('rust/nevermind-appli/*', 'nevermind-desinstalleur', 'nevermind-relais'),  # (build.rs : version et icône de l'appli)
    @('Nevermind/fichiers/Nevermind.ps1', 'nevermind-aide', 'nevermind-pont')    # (build.rs : numéro de version)
)
$liensLecture = @(
    @('cas/aide/*', 'aide-regles', 'nevermind-aide'),
    @('cas/mesures/*', 'nevermind-aide'),
    @('Nevermind/fichiers/outils-tiers/*', 'nevermind-aide'),
    @('outils/contenu-rust.ps1', 'nevermind-appli'),
    @('rust/nevermind-perf/tests/juges/*', 'nevermind-jeux'),
    @('rust/nevermind-memoire/tests/juges/*', 'nevermind-appli'),
    # (garde-fous qui relisent le code de toutes les crates : nevermind-noyau, tests aide_seulement_sur_clic et
    # gestes_sous_verrou ; nevermind-appli, tests adresses et signaux)
    @('rust/*', 'nevermind-noyau', 'nevermind-appli')
)

function Test-Motif([string]$Chemin, [string[]]$Motifs) {
    foreach ($m in $Motifs) { if ($Chemin -like $m) { return $true } }
    $false
}

function Write-Sortie([bool]$Tout, [string]$Pourquoi, [string[]]$Crates, [string[]]$Etapes) {
    if ($Tout) { $Etapes = @($table.Keys) + 'pont-dll' }
    $o = [pscustomobject]@{
        complet = $Tout
        publication = [bool]$Publication
        raison  = $Pourquoi
        crates  = (@($Crates | Where-Object { $_ } | Sort-Object -Unique) -join ' ')
        etapes  = ',' + (@($Etapes | Where-Object { $_ } | Sort-Object -Unique) -join ',') + ','
    }
    if ($env:GITHUB_OUTPUT) {
        [IO.File]::AppendAllText($env:GITHUB_OUTPUT, "complet=$($o.complet.ToString().ToLower())`npublication=$($o.publication.ToString().ToLower())`ncrates=$($o.crates)`netapes=$($o.etapes)`n")
    }
    $quoi = if ($Publication) { "Publication, depuis $(if ($Avant) { $Avant.Substring(0, [Math]::Min(7, $Avant.Length)) } else { '?' }). " } else { '' }
    $texte = $quoi + $(if ($Tout) { "Mode complet : $Pourquoi" } else {
        "Mode ciblé ($Pourquoi). Crates Rust : $(if ($o.crates) { $o.crates } else { 'aucune' }). Étapes PowerShell : $(if ($o.etapes -ne ',,') { $o.etapes.Trim(',') } else { 'aucune' })."
    })
    Write-Host $texte
    if ($env:GITHUB_STEP_SUMMARY) { [IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY, "$texte`n") }
    $o
}

if ($Complet) { return Write-Sortie $true $(if ($Raison) { $Raison } else { 'demandé' }) @() @() }
# (rien à comparer : jamais « rien à tester » par défaut)
if (-not $Avant -and -not @($Fichiers | Where-Object { $_ }).Count) { return Write-Sortie $true 'pas de commit de comparaison' @() @() }

# --- Les fichiers changés
if ($Avant) {
    if ($Avant -match '^0+$') { return Write-Sortie $true 'nouvelle branche ou tag (pas d''envoi précédent)' @() @() }
    $ErrorActionPreference = 'Continue'
    & git -C $racine cat-file -e "$Avant^{commit}" 2>$null
    $existe = $LASTEXITCODE -eq 0
    $global:LASTEXITCODE = 0  # (« introuvable » ne doit pas devenir le code de sortie de l'étape : le choix est fait)
    $ErrorActionPreference = 'Stop'
    if (-not $existe) { return Write-Sortie $true "commit d'avant introuvable ($Avant)" @() @() }
    if (-not $Apres) { $Apres = 'HEAD' }
    $avantEnc = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
        $Fichiers = @(& git -C $racine -c core.quotepath=false diff --name-only --no-renames $Avant $Apres)
        if ($LASTEXITCODE) { return Write-Sortie $true 'git diff a échoué' @() @() }
        # Un fichier où seul le numéro de version de Nevermind a changé (outils\version-rust.ps1) ne change rien à tester
        $v = foreach ($c in $Avant, $Apres) { if (((& git -C $racine show "${c}:rust/nevermind-appli/Cargo.toml" 2>$null) -join "`n") -match '(?m)^version\s*=\s*"([^"]+)"') { $Matches[1] } else { '' } }
        if ($v[0] -and $v[1] -and $v[0] -ne $v[1]) {
            $Fichiers = @($Fichiers | Where-Object {
                if ($fichiersVersion -notcontains $_) { return $true }
                $d = @(& git -C $racine diff -U0 $Avant $Apres -- $_ | Where-Object { $_ -match '^[+-]' -and $_ -notmatch '^(\+\+\+|---) ' })
                $moins = @($d | Where-Object { $_[0] -eq '-' } | ForEach-Object { $_.Substring(1).Replace($v[0], $v[1]) }) -join "`n"
                $plus = @($d | Where-Object { $_[0] -eq '+' } | ForEach-Object { $_.Substring(1) }) -join "`n"
                $moins -cne $plus
            })
        }
    } finally { [Console]::OutputEncoding = $avantEnc }
}
$Fichiers = @($Fichiers | Where-Object { $_ } | ForEach-Object { ($_ -replace '\\', '/').Trim('"') })
foreach ($f in $Fichiers) {
    foreach ($m in $declencheurs.Keys) { if ($f -like $m) { return Write-Sortie $true "$f ($($declencheurs[$m]))" @() @() } }
}

# --- Les crates du workspace et leurs dépendances par chemin (Cargo.toml)
$cargo = [IO.File]::ReadAllText((Join-Path $racine 'rust/Cargo.toml'))
if ($cargo -notmatch '(?ms)^members\s*=\s*\[([^\]]*)\]') { return Write-Sortie $true 'membres du workspace illisibles' @() @() }
$membres = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
$dependants = @{}   # crate -> crates qui en dépendent
foreach ($m in $membres) { $dependants[$m] = @() }
foreach ($m in $membres) {
    $toml = [IO.File]::ReadAllText((Join-Path $racine "rust/$m/Cargo.toml"))
    foreach ($d in [regex]::Matches($toml, 'path\s*=\s*"\.\./([^"/]+)"')) {
        $nom = $d.Groups[1].Value
        if ($dependants.ContainsKey($nom)) { $dependants[$nom] += $m }
    }
}

$touchees = New-Object System.Collections.Generic.HashSet[string]   # code changé : elles et leurs dépendants
$lues = New-Object System.Collections.Generic.HashSet[string]       # seulement leurs tests
$etapes = New-Object System.Collections.Generic.HashSet[string]
foreach ($f in $Fichiers) {
    if ($f -like 'rust/*' -and $f -ne 'rust/.gitignore') {
        $crate = $f.Split('/')[1]
        if ($membres -notcontains $crate) { return Write-Sortie $true "$f (fichier de rust\ hors des crates)" @() @() }
        # (un test d'intégration, dans tests\, n'est compilé dans aucune autre crate)
        if ($f -like "rust/$crate/tests/*") { [void]$lues.Add($crate) } else { [void]$touchees.Add($crate) }
    }
    foreach ($l in $liensCode) { if ($f -like $l[0]) { foreach ($c in $l[1..($l.Count - 1)]) { [void]$touchees.Add($c) } } }
    foreach ($l in $liensLecture) { if ($f -like $l[0]) { foreach ($c in $l[1..($l.Count - 1)]) { [void]$lues.Add($c) } } }
    foreach ($e in $table.Keys) { if (Test-Motif $f $table[$e]) { [void]$etapes.Add($e) } }
    if (Test-Motif $f $dll) { [void]$etapes.Add('pont-dll') }
}
# Ceux qui dépendent d'une crate changée, de proche en proche
$file = New-Object System.Collections.Generic.Queue[string]
foreach ($c in $touchees) { $file.Enqueue($c) }
$crates = New-Object System.Collections.Generic.HashSet[string]
while ($file.Count) {
    $c = $file.Dequeue()
    if (-not $crates.Add($c)) { continue }
    foreach ($d in $dependants[$c]) { $file.Enqueue($d) }
}
foreach ($c in $lues) { [void]$crates.Add($c) }
foreach ($c in @($crates)) { if ($membres -notcontains $c) { return Write-Sortie $true "crate inconnue dans les liens : $c" @() @() } }
# NevermindPont.dll : pour les étapes qui s'en servent
if (@($etapes | Where-Object { $_ -in 'aide-systeme', 'memoire', 'pont' }).Count) { [void]$etapes.Add('pont-dll') }

Write-Sortie $false "$($Fichiers.Count) fichier(s) changé(s)" @($crates) @($etapes)
