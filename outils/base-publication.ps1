# Tests d'une publication (.github\workflows\tests.yml) : à partir de quel commit regarder ce qui a changé.
#
#   .\outils\base-publication.ps1 -Apres <sha>
#
# Rend « » si le numéro de version de ce commit est déjà publié (son tag existe) : un envoi ordinaire, comparé à l'envoi
# d'avant. Sinon une publication se prépare, et il rend le plus récent de ces deux commits :
#   - le dernier dont la suite complète est au vert sur GitHub (job « Contrat » réussi : une fois par semaine, ou après un
#     changement des fondations), s'il est dans l'historique de celui-ci ;
#   - celui de la dernière version publiée (son tag).
# Tout ce qui a changé depuis est donc retesté, même ce qu'un envoi d'avant avait laissé rouge.
param([Parameter(Mandatory = $true)][string]$Apres, [string]$Depot = 'JordanJacquot/Nevermind')
$ErrorActionPreference = 'Continue'   # (git et gh : seule leur réponse compte)
$racine = Split-Path $PSScriptRoot -Parent

function Test-Ancetre([string]$Ancien, [string]$Recent) {
    & git -C $racine merge-base --is-ancestor $Ancien $Recent 2>$null
    $LASTEXITCODE -eq 0
}

$toml = (& git -C $racine show "${Apres}:rust/nevermind-appli/Cargo.toml" 2>$null) -join "`n"
if ($toml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { $global:LASTEXITCODE = 0; return '' }
$version = $Matches[1]
& git -C $racine rev-parse -q --verify "refs/tags/v$version" 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { return '' }

$tag = ((& git -C $racine describe --tags --abbrev=0 --match 'v*' $Apres 2>$null) -join '').Trim()
$base = if ($tag) { ((& git -C $racine rev-list -n 1 $tag 2>$null) -join '').Trim() } else { '' }
# (aucune version publiée avant : rien à comparer, cibles-ci.ps1 lance tout)
if (-not $base) { $global:LASTEXITCODE = 0; return '0000000000000000000000000000000000000000' }

# Une suite complète au vert depuis cette version ? (GitHub ne répond pas : la version publiée sert de départ)
$json = (& gh run list --repo $Depot --workflow tests.yml --status success --limit 40 --json databaseId,headSha 2>$null) -join "`n"
if ($LASTEXITCODE -eq 0 -and $json) {
    foreach ($r in @($json | ConvertFrom-Json | ForEach-Object { $_ })) {
        if ($r.headSha -eq $base -or -not (Test-Ancetre $base $r.headSha) -or -not (Test-Ancetre $r.headSha $Apres)) { continue }
        $jobs = (& gh run view $r.databaseId --repo $Depot --json jobs 2>$null) -join "`n"
        if ($LASTEXITCODE -or -not $jobs) { continue }
        if (@(($jobs | ConvertFrom-Json).jobs | Where-Object { $_.name -eq 'Contrat' -and $_.conclusion -eq 'success' }).Count) { $base = $r.headSha; break }
    }
}
$global:LASTEXITCODE = 0
$base
