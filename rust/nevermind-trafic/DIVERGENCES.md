# Bloc « trafic » : différences voulues avec la version PowerShell

Chaque différence est voulue, avec sa preuve. Tout le reste est vérifié par les juges (`tests/juges`, exportés par
`outils\exporter-juges-trafic.ps1`).

## Défauts corrigés

1. **Pics de ping et téléchargements : le bon programme nommé** (`Get-LagSpikeLinks`). En PowerShell,
   `[Array]::Sort($tf, $fond)` trie les dates mais pas les relevés (PowerShell passe une copie de `$fond`) : le
   programme nommé dans « Un téléchargement sature ta connexion » est celui du relevé au même rang dans l'ordre
   d'origine, souvent un autre. Preuve : 26 cas sur 120 du juge `Get-LagSpikeLinks` ne s'expliquent qu'ainsi ;
   `stats::liens_comme_powershell` (le défaut reproduit) donne les 120 cas exacts, et la version corrigée donne les
   mêmes nombres de pics (`Local`, `BgHit`) sur les 120 (test `petites_fonctions`).
2. **Débit d'un programme** : divisé par le vrai temps entre deux passages (PowerShell divisait toujours par 2 s).
   Identique à 2 s ; juste quand la surveillance ralentit (voir Légèreté).

## Légèreté (le but de la nuit)

3. **Rythme de la surveillance du Trafic** : PowerShell relevait toutes les 2 s tant qu'elle était démarrée, même
   fenêtre cachée et en pleine partie (noté le 29/10). Ici : 2 s quand la page Trafic (ou le détail d'un programme)
   est regardée, 5 s sur une autre page, 10 s écran caché, 30 s pendant une partie. Les octets des connexions fermées
   entre deux passages ne sont pas comptés, comme avant entre deux passages de 2 s.
4. **Pas de relevé sans surveillance** : rien ne tourne tant que l'utilisateur ne l'a pas démarrée (comme
   PowerShell dans l'écran kit) ; la mesure du lag ne tourne que pendant une partie ou le test rapide.

## Écran

5. **Le graphique du ping dans le détail d'une mesure** : PowerShell l'envoyait en image (dessin WPF rendu en PNG).
   Ici une courbe de l'écran (`type: courbe`) par étape (box, Internet, serveur), les pertes à 0 ; la légende reste
   la même. Pas de WPF en Rust.
6. **Les panneaux** (détail d'une mesure, d'un programme, « Ce que Windows envoie à Microsoft ») sont construits
   directement en blocs du kit, en suivant pas à pas la traduction de `Add-BlocsWpf` (ecran-panneau.ps1) : titres
   « ●  LE PROGRAMME », lignes de tableau « nom / note / valeur », encadrés à un seul texte en `note`, boutons
   `panneau:b:N`. Pas de juge exporté pour eux (il faudrait la fenêtre WPF) : vérifiés par les tests du bloc.
7. **Ordre à égalité** : à gravité égale, PowerShell range les alertes (et les ports d'une alerte) dans l'ordre de
   sa table de hachage, au hasard des clés ; ici l'ordre où les programmes et les destinations ont été vus. Les juges
   comparent donc ces deux listes sans tenir compte de cet ordre (test `releves_et_page_trafic`).
8. **`{}` gardé** : `$(if ($faux) { ... })` dans une table donne `{}` dans le JSON (style d'un bouton, image d'un
   programme sans emplacement). Gardé tel quel pour des pages identiques au champ près ; le kit le prend comme absent.
9. **Icône des programmes** : `Get-IconeExeKit` lit le cache d'icônes d'un autre bloc (`$script:ExeFacts`) : ici
   toujours `null` (comme PowerShell quand l'icône n'a pas encore été lue).
10. **Les questions, bulles et écritures** passent par des signaux (le noyau n'a pas d'effet pour elles) :
    `question` (signal commun), `notification` (bulle de Windows), `historique` (signal commun),
    `sauvegarde-appliquer` (Set-Reg / Set-ServiceOff notés pour « Revenir en arrière »), `analyse-demandee`
    (analyse Defender). Voir le rapport.

## Windows

11. **Signatures** : `WinVerifyTrust` (fichier, puis catalogue de Windows), comme `Get-AuthenticodeSignature` ;
    la vérification des applis du Microsoft Store par leur paquet (`Get-AppxPackage`) n'est pas faite : une appli
    du Store non signée elle-même reste « Non signé ».
12. **Pings IPv6** : non envoyés (cible notée perdue) ; PowerShell (`Ping.Send`) savait. Les serveurs de jeu vus
    étaient en IPv4.
13. **Trace réseau sans l'Aide** : la trace « sur place » en administrateur (`[NetFlow]`) n'existe pas ici : sans
    l'Aide, seul le serveur de connexion du jeu (TCP) est vu, comme quand Windows refuse la trace.

## Fermeture après un blocage (ajout du coordinateur)

Stop-ProgrammeChemin ferme d'abord lui-même les processus permis, puis demande « processus.fermer » {Chemin} à l'Aide pour ceux qu'il ne peut pas lire. Ici, tout passe par « processus.fermer » {Chemin} à l'Aide, qui applique la même règle commune (aide-regles).

## Câblage avec les autres blocs (06/11)

- « analyse-finie » {Marque: {Reglage, Cle}, Resultat} (bloc protection, à la fin de l'analyse demandée) : « clean »
  pose la marque (`Set-TrafficMark 'TrafficScanned' $App.Key $true`, trafic.ps1:324).
- « trafic-microsoft » reçu en signal (la recherche du bloc divers) ouvre le panneau « Ce que Windows envoie à
  Microsoft », comme l'action du même nom.

## Trace réseau et veille (06/11, défaut de la 2.0.0)

- La trace est mise en veille avant les jeux guettés par le bloc perf (`flux.veiller`, Update-FpsVeille) : sans elle,
  la trace démarrée au lancement de Battlefield 6 était refusée par son anti-triche (journal de Jordan, 06/11 19:18).
  Ce bloc envoie « mesure-lag » {en_cours} au début et à la fin de chaque mesure du lag (`$script:LagSession`).
- `flux.demarrer`, `flux.lire`, `flux.arreter` : comme Start-FluxReseau, Get-FluxReseau, Stop-FluxReseau, après
  Test-MesuresAide et sans demande de Windows (avant : `ctx.aide`, qui pouvait montrer la demande de Windows en
  pleine partie). Le refus d'un anti-triche est reconnu comme Test-FpsRefus (accès refusé), et le refus est compté
  avec ceux de la mesure des FPS (`Contexte::refus_anti_triche` du noyau) : le jeu n'est guetté qu'au second refus de
  suite, sur deux parties, et pas si un autre jeu guetté est ouvert (audit du 06/12 ; PowerShell le guettait au premier).
  Le signal `veille-jeu-ajouter` n'existe plus.

## Ce que l'Aide rend des autres comptes (second audit du 09/11, essai réel du 10/11)
- `trafic.tcp` rend toutes les connexions, comme la version PowerShell (cette liste, tout compte la lit lui-même, et
  Nevermind la lit sans l'Aide) ; seuls les octets d'une connexion d'un autre compte (ni celui de Nevermind, ni un
  compte du système) sont mis à 0 : Windows ne les compte que pour un administrateur. Une Aide sans droits ne compte
  rien : sa réponse est celle de PowerShell.
- `flux.lire` (la trace du noyau, réservée aux administrateurs) ne rend que les échanges des programmes du compte de
  Nevermind et des comptes du système (services gardés) : « Lag en ligne » ne regarde que le jeu.
