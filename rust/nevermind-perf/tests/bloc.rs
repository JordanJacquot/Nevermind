//! Le bloc entier sur un faux PC (rien n'est lu ni fait sur le vrai) : ce qu'il lit selon que l'écran est regardé ou
//! non, la partie détectée et ses signaux, la reprise d'un mode-jeu.json, les actions.

use nevermind_noyau::{Bloc, Contexte, Effet, Effets, dossier_essai};
use nevermind_perf::BlocPerf;
use nevermind_perf::systeme::{FauxCompteur, FauxSysteme, Nvidia, Programme};
use serde_json::{Value, json};

fn contexte(nom: &str) -> Contexte {
    let d = dossier_essai(&format!("perf-{nom}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Contexte::nouveau(d.join("appli"), d.join("donnees"), false, true)
}

fn pc() -> FauxSysteme {
    FauxSysteme {
        cpu: Some((100, 1000)),
        ram: Some((16e9, 8e9)),
        gpu: Some((vec![0, 0], 0)),
        nv: Some(Nvidia { temperature: Some(60.0), utilisation: Some(10.0), ..Default::default() }),
        perf: Some(100.0),
        disque: Some(3.0),
        progs: vec![Programme { pid: 10, nom: "explorer".into(), ..Default::default() }],
        ..Default::default()
    }
}

fn signaux(e: &Effets) -> Vec<(String, Value)> {
    e.0.iter()
        .filter_map(|x| match x {
            Effet::Signal { nom, donnees } => Some((nom.clone(), donnees.clone())),
            _ => None,
        })
        .collect()
}

/// Avance l'horloge du bloc et fait les passages prévus pendant `secondes`
fn faire(b: &mut BlocPerf, ctx: &Contexte, cache: bool, secondes: f64, e: &mut Effets) {
    let fin = b.horloge.unwrap_or(0.0) + secondes;
    while b.horloge.unwrap_or(0.0) < fin {
        let d = b.tic(ctx, cache, e).map(|d| d.as_secs_f64()).unwrap_or(1.0);
        b.horloge = Some(b.horloge.unwrap_or(0.0) + d);
    }
}

#[test]
fn ecran_regarde_puis_cache() {
    let ctx = contexte("ecran");
    let mut b = BlocPerf::avec(Box::new(pc()), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    faire(&mut b, &ctx, false, 60.0, &mut e);
    let vu = b.lectures();
    // Regardé : 5 lectures par seconde (processeur, mémoire, moteurs, NVIDIA, compteurs) + les programmes toutes les 5 s
    assert!((60 * 5..=60 * 5 + 20).contains(&vu), "{vu} lectures en une minute, écran regardé");
    assert!(signaux(&e).iter().any(|(n, _)| n == "mesures"));
    assert_eq!(b.direct().ram_totale, Some(16e9));
    let mut e = Effets::default();
    faire(&mut b, &ctx, true, 60.0, &mut e);
    let cache = b.lectures() - vu;
    // Caché : la température toutes les 10 s, et les programmes toutes les 5 s (la détection d'une partie)
    assert!(cache <= 6 + 12 + 1, "{cache} lectures en une minute, écran caché");
    assert!(!signaux(&e).iter().any(|(n, _)| n == "mesures"), "rien n'est envoyé quand l'écran est caché");
}

#[test]
fn partie_detectee_et_signaux() {
    let ctx = contexte("partie");
    let mut s = pc();
    s.progs.push(Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() });
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" }]), &mut e);
    faire(&mut b, &ctx, true, 6.0, &mut e);
    let sg = signaux(&e);
    let debut = sg.iter().find(|(n, _)| n == "partie-commencee").expect("la partie doit être vue");
    assert_eq!(debut.1["jeu"], "Rocket League");
    assert_eq!(debut.1["pid"], 4242);
    assert_eq!(debut.1["exe"], "RocketLeague");
    // La page dit que le mode jeu attend (désactivé ici)
    let p = b.pages(&ctx, "optimisation");
    assert_eq!(p["optimisation"]["onglets"][1]["module"]["titre"], "Mode jeu désactivé");
    assert_eq!(p["optimisation"]["onglets"][2]["blocs"][1]["texte"], "1 jeu dont Nevermind connaît le programme");
}

#[test]
fn reprise_du_mode_jeu() {
    let ctx = contexte("reprise");
    std::fs::create_dir_all(&ctx.donnees).unwrap();
    let f = ctx.donnees.join("mode-jeu.json");
    std::fs::write(
        &f,
        json!({ "Game": "bf6", "Pid": 999, "Proc": "bf6", "Start": "2026-11-05T20:00:00", "Closed": [
            { "Id": "onedrive", "Name": "OneDrive", "Path": r"C:\Users\x\AppData\Local\Microsoft\OneDrive\OneDrive.exe" },
            { "Id": "pirate", "Name": "Pirate", "Path": r"C:\pirate.exe" } ] })
        .to_string(),
    )
    .unwrap();
    let mut b = BlocPerf::avec(Box::new(pc()), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.tic(&ctx, true, &mut e);
    assert!(!f.exists(), "le fichier est effacé une fois les applis relancées");
    let n = signaux(&e).into_iter().find(|(n, _)| n == "notification").expect("une bulle");
    assert_eq!(n.1["titre"], "Fin du mode jeu");
    assert_eq!(n.1["texte"], "Les applis fermées ont été relancées.");
}

#[test]
fn actions_du_mode_jeu() {
    let ctx = contexte("actions");
    let mut b = BlocPerf::avec(Box::new(pc()), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    assert!(b.action(&ctx, "modejeu", &json!(true), &mut e));
    assert_eq!(ctx.reglage("GameMode"), Some(json!(true)));
    assert!(b.action(&ctx, "modejeu-app", &json!({ "valeur": "spotify", "oui": true }), &mut e));
    let sel = ctx.reglage("GameModeApps").unwrap();
    assert!(sel.as_array().unwrap().iter().any(|x| x == "spotify"));
    assert!(sel.as_array().unwrap().iter().any(|x| x == "onedrive"), "les applis cochées par défaut restent");
    assert!(b.action(&ctx, "modejeu-app", &json!({ "valeur": "onedrive", "oui": false }), &mut e));
    assert!(!ctx.reglage("GameModeApps").unwrap().as_array().unwrap().iter().any(|x| x == "onedrive"));
    // (les réglages, le démarrage et le nettoyage sont aux blocs qui ont leurs données)
    assert!(!b.action(&ctx, "tweak", &json!({ "valeur": "0", "oui": true }), &mut e));
    assert!(!b.action(&ctx, "dem:0", &json!(true), &mut e));
}

/// Le lancement d'un jeu ferme les applis du mode jeu par l'Aide, sans jamais proposer la demande de Windows : la
/// partie commence, l'utilisateur n'a rien cliqué (audit G5).
#[test]
fn lancement_d_un_jeu_sans_demande_de_windows() {
    let ctx = contexte("jeu-sans-demande");
    let vues = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let v = vues.clone();
    ctx.fausse_aide(std::sync::Arc::new(move |a: &str, _p: &Value| {
        v.lock().unwrap().push(a.to_string());
        Ok(json!(1))
    }));
    let mut s = pc();
    s.progs.push(Programme { pid: 77, nom: "OneDrive".into(), ..Default::default() });
    s.progs.push(Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() });
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    assert!(b.action(&ctx, "modejeu", &json!(true), &mut e));
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" }]), &mut e);
    faire(&mut b, &ctx, true, 6.0, &mut e);
    assert!(signaux(&e).iter().any(|(n, _)| n == "partie-commencee"), "la partie doit être vue");
    assert!(vues.lock().unwrap().iter().any(|a| a == "processus.fermer"), "OneDrive est fermé par l'Aide");
    assert_eq!(ctx.aide_demandes_relevees(), Vec::<String>::new(), "aucune demande de Windows au lancement d'un jeu");
}

/// La carte « Mode streameur » (signal « streameur » du bloc stream) : sous « Pour streamer », grisée sans logiciel ;
/// sans le signal, la page est celle d'avant
#[test]
fn carte_du_mode_streameur() {
    let ctx = contexte("streameur");
    let mut b = BlocPerf::avec(Box::new(pc()), Box::new(FauxCompteur::default()));
    let blocs = |b: &mut BlocPerf| b.pages(&ctx, "perf")["perf"]["blocs"].as_array().cloned().unwrap_or_default();
    assert!(!blocs(&mut b).iter().any(|x| x["texte"] == "Pour streamer"));
    let mut e = Effets::default();
    let carte = json!({ "id": "streameur", "nom": "Mode streameur", "note": "Pour utiliser le mode streameur, il faut avoir installé OBS ou Streamlabs.", "inactif": true });
    b.signal(&ctx, "streameur", &json!({ "disponible": false, "regle": false, "carte": carte }), &mut e);
    let l = blocs(&mut b);
    let k = l.iter().position(|x| x["texte"] == "Pour streamer").expect("titre « Pour streamer »");
    assert_eq!(l[k + 1]["type"], "outils");
    assert_eq!(l[k + 1]["elements"][0], carte);
}

/// M5 (audit du 08/11) : la carte graphique puissante d'un jeu (HKCU) est dans la liste fermée du noyau, sinon « Tout
/// restaurer » et le désinstalleur refuseraient de la remettre comme avant
#[test]
fn le_profil_gpu_ecrit_dans_la_liste_fermee() {
    for on in [true, false] {
        let l = nevermind_perf::changements_profil(&json!({ "exes": [r"C:\Jeux\Jeu\jeu.exe"] }), "gpu", on);
        assert_eq!(l.len(), 1);
        let (p, n) = (l[0]["Path"].as_str().unwrap(), l[0]["Name"].as_str().unwrap());
        assert!(nevermind_noyau::registre::utilisateur(p));
        assert!(nevermind_noyau::registre::utilisateur_permis(p, n), "{p}|{n} hors de la liste");
    }
}

/// Petit de l'audit du 08/11 : Mindset arrête l'appli 6 s après lui avoir demandé de quitter (contrat, partie 5).
/// Pendant une partie mesurée, la fermeture du bloc attendait l'arrêt des FPS par l'Aide (jusqu'à 8 s), puis le
/// bilan (jusqu'à 10 s), et seulement ensuite relançait les applis fermées pour la partie : Mindset tuait Nevermind
/// avant. Maintenant les applis sont relancées d'abord, et l'arrêt des FPS a un temps compté.
#[test]
fn la_fermeture_pendant_une_partie_mesuree_tient_dans_le_delai_de_mindset() {
    use std::time::{Duration, Instant};
    let ctx = contexte("fermeture").partage();
    ctx.fausse_aide(std::sync::Arc::new(|a: &str, _p: &Value| {
        if a == "fps.arreter" {
            // (une Aide lente : PresentMon met longtemps à s'arrêter)
            std::thread::sleep(Duration::from_secs(8));
        }
        Ok(if a == "fps.demarrer" { json!("nouvelle") } else { json!(1) })
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let mut s = pc();
    s.progs.push(Programme { pid: 77, nom: "OneDrive".into(), ..Default::default() });
    s.chemins.insert(77, r"C:\Users\x\AppData\Local\Microsoft\OneDrive\OneDrive.exe".into());
    s.progs.push(Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() });
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    assert!(b.action(&ctx, "modejeu", &json!(true), &mut e));
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" }]), &mut e);
    faire(&mut b, &ctx, true, 6.0, &mut e);
    assert!(signaux(&e).iter().any(|(n, _)| n == "partie-commencee"), "la partie doit être vue");
    let j = std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    assert!(j.contains("Mesure des FPS: Rocket League"), "la mesure doit avoir commencé : {j}");
    let mode_jeu = ctx.donnees.join("mode-jeu.json");
    // (lot I : les applis sont fermées dans un travail de fond, qui écrit mode-jeu.json lui-même ; sur une machine
    //  chargée, il peut finir après les tics simulés : attendu 10 s au plus)
    let attente = Instant::now();
    while !mode_jeu.exists() && attente.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(mode_jeu.exists(), "les applis fermées pour la partie sont notées");
    // (un tic de plus : le bloc reçoit le résultat du travail de fond, comme en vrai avant une fermeture)
    faire(&mut b, &ctx, true, 1.0, &mut e);
    let debut = Instant::now();
    b.fermer(&ctx);
    let duree = debut.elapsed();
    assert!(!mode_jeu.exists(), "la partie n'est pas finie : les applis fermées ne sont pas relancées");
    assert!(duree < Duration::from_secs(3), "la fermeture du bloc a pris {duree:?} (Mindset arrête l'appli à 6 s)");
}

/// Lot I, point 3 : au début d'une partie, le mode jeu ferme les applis une par une par l'Aide (chaque demande lit le
/// contexte de l'Aide par WMI). Avant, c'était dans le tic, sur le fil des blocs : Nevermind figé pendant que le jeu
/// charge. Maintenant c'est un travail de fond, toujours sous le verrou des gestes (prioritaire : jamais refusé), avec
/// son attente affichée ; la fin donne le même journal, le même fichier et la même bulle qu'avant.
#[test]
fn le_mode_jeu_ferme_les_applis_en_fond() {
    use std::time::{Duration, Instant};
    let ctx = contexte("mode-jeu-fond").partage();
    let (feu, attente) = std::sync::mpsc::channel::<()>();
    let attente = std::sync::Mutex::new(Some(attente));
    ctx.fausse_aide(std::sync::Arc::new(move |a: &str, _p: &Value| {
        if a == "processus.fermer" {
            // (l'Aide lente : elle lit son contexte par WMI pour chaque appli ; ici, le feu de l'essai)
            if let Some(r) = attente.lock().unwrap().take() {
                let _ = r.recv_timeout(Duration::from_secs(20));
            }
        }
        Ok(json!(1))
    }));
    let mut s = pc();
    s.progs.push(Programme { pid: 77, nom: "OneDrive".into(), ..Default::default() });
    s.chemins.insert(77, r"C:\Users\x\AppData\Local\Microsoft\OneDrive\OneDrive.exe".into());
    s.progs.push(Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() });
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    assert!(b.action(&ctx, "modejeu", &json!(true), &mut e));
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" }]), &mut e);
    // Les tics jusqu'au début de la partie : aucun n'attend l'Aide
    let mut tout = Vec::new();
    let pas = |b: &mut BlocPerf, tout: &mut Vec<Effet>| {
        let mut e = Effets::default();
        let d = Instant::now();
        b.tic(&ctx, true, &mut e);
        b.travaux_finis(&ctx, &mut e);
        assert!(d.elapsed() < Duration::from_secs(1), "un tic a pris {:?} : le mode jeu attendait l'Aide", d.elapsed());
        b.horloge = Some(b.horloge.unwrap_or(0.0) + 0.5);
        tout.extend(e.0);
        std::thread::sleep(Duration::from_millis(20));
    };
    let fin = Instant::now() + Duration::from_secs(10);
    while !tout.iter().any(|x| matches!(x, Effet::Signal { nom, .. } if nom == "partie-commencee")) {
        assert!(Instant::now() < fin, "la partie n'est pas vue");
        pas(&mut b, &mut tout);
    }
    // Pendant la fermeture : l'attente est montrée, le verrou des gestes est tenu (un clic est refusé)
    let fin = Instant::now() + Duration::from_secs(10);
    let attente_montree = |tout: &[Effet]| {
        tout.iter().any(|x| matches!(x, Effet::Signal { nom, donnees } if nom == "occupe" && donnees["texte"] == "Fermeture des applis pour ta partie..."))
    };
    while !attente_montree(&tout) {
        assert!(Instant::now() < fin, "l'attente du mode jeu n'est pas montrée : {tout:?}");
        pas(&mut b, &mut tout);
    }
    assert_eq!(
        ctx.prendre_geste("Essai", "Essai").unwrap_err(),
        "Attends la fin de « Début de partie » (Mode jeu)",
        "le mode jeu ne tient pas le verrou des gestes"
    );
    feu.send(()).unwrap();
    let journal = || std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    let fin = Instant::now() + Duration::from_secs(10);
    while !journal().contains("Mode jeu: Rocket League lancé, applis fermées: OneDrive") {
        assert!(Instant::now() < fin, "la fermeture ne finit pas : {}", journal());
        pas(&mut b, &mut tout);
    }
    for _ in 0..3 {
        pas(&mut b, &mut tout);
    }
    assert!(ctx.donnees.join("mode-jeu.json").exists(), "les applis fermées ne sont pas notées");
    assert!(
        signaux(&Effets(tout.clone())).iter().any(|(n, d)| n == "notification" && d["titre"] == "Mode jeu activé"),
        "pas de bulle du mode jeu"
    );
    let derniere = tout.iter().rev().find_map(|x| match x {
        Effet::Signal { nom, donnees } if nom == "occupe" => Some(donnees["texte"].clone()),
        _ => None,
    });
    assert_eq!(derniere, Some(json!("")), "l'attente reste à l'écran");
    assert!(ctx.prendre_geste("Essai", "Essai").is_ok(), "le verrou des gestes n'est pas rendu");
    assert_eq!(ctx.aide_demandes_relevees(), Vec::<String>::new(), "aucune demande de Windows au lancement d'un jeu");
}

/// Audit du 28/11 : un jeu, puis BF6 lancé 6 s après sa fin, et la mesure de BF6 était refusée (la veille, coupée par
/// la mesure du premier jeu, n'était redemandée qu'au passage suivant). Elle est redemandée dans le passage même qui
/// voit la fin de la partie.
#[test]
fn la_veille_repart_des_la_fin_d_une_partie() {
    use nevermind_perf::systeme::Partage;
    use std::sync::{Arc, Mutex};
    let ctx = contexte("veille-fin").partage();
    let demandes: Arc<Mutex<Vec<String>>> = Arc::default();
    let d2 = Arc::clone(&demandes);
    ctx.fausse_aide(Arc::new(move |a: &str, _p: &Value| {
        d2.lock().unwrap().push(a.to_string());
        Ok(if a == "fps.demarrer" {
            json!("nouvelle")
        } else if a == "fps.lire" {
            json!("")
        } else {
            json!("ok")
        })
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let jeu = Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() };
    let partage = Arc::new(Mutex::new(Partage { progs: vec![jeu], premier_plan: 0 }));
    let mut s = pc();
    s.partage = Some(Arc::clone(&partage));
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    // (BF6 installé : sans jeu guetté installé, pas de veille ; audit du 06/12)
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" },
        { "nom": "Battlefield 6", "exes": [r"C:\Jeux\BF6\bf6.exe"], "source": "EA" }]), &mut e);
    faire(&mut b, &ctx, true, 6.0, &mut e);
    assert!(demandes.lock().unwrap().iter().any(|a| a == "fps.demarrer"), "la mesure doit avoir commencé");
    // Le jeu se ferme : juste après le passage qui voit la fin, la veille est redemandée
    partage.lock().unwrap().progs.clear();
    demandes.lock().unwrap().clear();
    let journal = || std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    let mut tics = 0;
    while !journal().contains("fin de Rocket League") {
        let d = b.tic(&ctx, true, &mut e).map(|d| d.as_secs_f64()).unwrap_or(1.0);
        b.horloge = Some(b.horloge.unwrap_or(0.0) + d);
        tics += 1;
        assert!(tics < 100, "la fin de la partie n'est pas vue");
    }
    // (au passage suivant, 1 s plus tard : avant, 5 s)
    faire(&mut b, &ctx, true, 2.0, &mut e);
    let vues = demandes.lock().unwrap().clone();
    assert!(vues.iter().any(|a| a == "fps.veiller"), "veille pas redemandée juste après la partie : {vues:?}");
}

/// Audit du 06/12 : l'arrêt de la mesure de la partie prend plus de 1 s côté Aide, la demande de veille est remise
/// (« un arrêt part encore ») ; elle repart 1 s plus tard, pas au passage suivant, 5 s plus tard.
#[test]
fn la_veille_remise_par_un_arret_lent_repart_vite() {
    use nevermind_perf::systeme::Partage;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    let ctx = contexte("veille-arret-lent").partage();
    let veilles: Arc<Mutex<Vec<f64>>> = Arc::default();
    let refus = Arc::new(AtomicUsize::new(0));
    let horloge: Arc<Mutex<f64>> = Arc::default();
    let (v2, r2, h2) = (Arc::clone(&veilles), Arc::clone(&refus), Arc::clone(&horloge));
    ctx.fausse_aide(Arc::new(move |a: &str, _p: &Value| {
        if a == "fps.veiller" {
            v2.lock().unwrap().push(*h2.lock().unwrap());
            // (la première demande trouve un arrêt en train de partir)
            if r2.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(nevermind_noyau::aide::ERREUR_PAUSE.into());
            }
        }
        Ok(json!("ok"))
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let partage = Arc::new(Mutex::new(Partage { progs: vec![], premier_plan: 0 }));
    let mut s = pc();
    s.partage = Some(Arc::clone(&partage));
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(
        &ctx,
        "jeux-liste",
        &json!([{ "nom": "Battlefield 6", "exes": [r"C:\Jeux\BF6\bf6.exe"], "source": "EA" }]),
        &mut e,
    );
    let mut tics = 0;
    while veilles.lock().unwrap().len() < 2 {
        let d = b.tic(&ctx, true, &mut e).map(|d| d.as_secs_f64()).unwrap_or(1.0);
        let t = b.horloge.unwrap_or(0.0) + d;
        b.horloge = Some(t);
        *horloge.lock().unwrap() = t;
        tics += 1;
        assert!(tics < 200, "veille jamais redemandée : {:?}", veilles.lock().unwrap());
    }
    let v = veilles.lock().unwrap().clone();
    assert!(v[1] - v[0] < 2.0, "veille redemandée {} s après le refus : {v:?}", v[1] - v[0]);
}

/// Audit du 06/12 : la veille des FPS (PresentMon en administrateur) tournait pour bf6.exe même chez qui n'a pas
/// BF6. Seulement si un jeu guetté est installé ; arrêtée s'il est désinstallé.
#[test]
fn pas_de_veille_des_fps_sans_jeu_guette_installe() {
    use std::sync::{Arc, Mutex};
    let ctx = contexte("veille-installe").partage();
    let demandes: Arc<Mutex<Vec<String>>> = Arc::default();
    let d2 = Arc::clone(&demandes);
    ctx.fausse_aide(Arc::new(move |a: &str, _p: &Value| {
        d2.lock().unwrap().push(a.to_string());
        Ok(json!("ok"))
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let _ = ctx.ecrire_reglage("LagMeasure", json!(false), false);
    let mut s = pc();
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    let rl = json!({ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" });
    let bf6 = json!({ "nom": "Battlefield 6", "exes": [r"C:\Jeux\BF6\bf6.exe"], "source": "EA" });
    b.signal(&ctx, "jeux-liste", &json!([rl]), &mut e);
    faire(&mut b, &ctx, true, 40.0, &mut e);
    assert!(!demandes.lock().unwrap().iter().any(|a| a == "fps.veiller"), "{:?}", demandes.lock().unwrap());
    // BF6 installé : la veille part ; désinstallé : elle est arrêtée
    b.signal(&ctx, "jeux-liste", &json!([rl, bf6]), &mut e);
    faire(&mut b, &ctx, true, 10.0, &mut e);
    assert!(demandes.lock().unwrap().iter().any(|a| a == "fps.veiller"), "{:?}", demandes.lock().unwrap());
    b.signal(&ctx, "jeux-liste", &json!([rl]), &mut e);
    faire(&mut b, &ctx, true, 10.0, &mut e);
    let fin = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !demandes.lock().unwrap().iter().any(|a| a == "fps.arreter") {
        assert!(std::time::Instant::now() < fin, "veille pas arrêtée : {:?}", demandes.lock().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// 06/12 : la mise à jour de Nevermind par Mindset arrête la tâche de l'Aide et ne la relance pas. Hors partie,
/// la veille la relance par sa tâche (tâche simulée, jamais schtasks), sans boucle : au plus une fois par minute.
#[test]
fn la_veille_relance_l_aide_arretee_sans_boucle() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ctx = contexte("veille-relance-aide");
    let moi = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    ctx.regler_aide_essai(
        Some(moi),
        Some((std::time::Duration::from_millis(300), std::time::Duration::from_millis(300))),
    );
    // (sans droits, comme chez les utilisateurs : en administrateur, Nevermind ne passe pas par l'Aide, et les tests
    //  GitHub tournent en administrateur)
    ctx.regler_admin_essai(false).unwrap();
    let ctx = ctx.partage();
    let lancees = Arc::new(AtomicUsize::new(0));
    let l2 = Arc::clone(&lancees);
    ctx.tache_aide_essai(Arc::new(move || {
        l2.fetch_add(1, Ordering::SeqCst);
        true
    }))
    .unwrap();
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let _ = ctx.ecrire_reglage("LagMeasure", json!(false), false);
    let mut s = pc();
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(
        &ctx,
        "jeux-liste",
        &json!([{ "nom": "Battlefield 6", "exes": [r"C:\Jeux\BF6\bf6.exe"], "source": "EA" }]),
        &mut e,
    );
    faire(&mut b, &ctx, true, 60.0, &mut e);
    let fin = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while lancees.load(Ordering::SeqCst) == 0 {
        assert!(std::time::Instant::now() < fin, "la tâche de l'Aide n'est pas relancée");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    faire(&mut b, &ctx, true, 60.0, &mut e);
    assert_eq!(lancees.load(Ordering::SeqCst), 1, "relancée en boucle");
}

/// Audit du 28/11 : un seul refus (« accès refusé ») marquait un jeu pour toujours. Il en faut deux de suite, sur deux
/// parties.
#[test]
fn un_jeu_n_est_guette_qu_apres_deux_refus() {
    use nevermind_perf::systeme::Partage;
    use std::sync::{Arc, Mutex};
    let ctx = contexte("deux-refus").partage();
    ctx.fausse_aide(Arc::new(move |a: &str, _p: &Value| {
        Ok(match a {
            "fps.demarrer" => json!("nouvelle"),
            "fps.lire" => json!("#ERR Access denied.\n"),
            _ => json!("ok"),
        })
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let jeu = Programme { pid: 4242, nom: "RocketLeague".into(), ..Default::default() };
    let partage = Arc::new(Mutex::new(Partage { progs: vec![], premier_plan: 4242 }));
    let mut s = pc();
    s.partage = Some(Arc::clone(&partage));
    s.chemins.insert(4242, r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe".into());
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Rocket League", "exes": [r"C:\Jeux\RocketLeague\Binaries\Win64\RocketLeague.exe"], "source": "Epic" }]), &mut e);
    let veille = || nevermind_perf::pages::liste(ctx.reglage("FpsVeille").as_ref());
    // Première partie refusée : pas encore guetté
    partage.lock().unwrap().progs = vec![jeu.clone()];
    faire(&mut b, &ctx, true, 12.0, &mut e);
    let j = std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    assert!(j.contains("bloquée par l'anti-triche de Rocket League"), "{j}");
    assert!(veille().is_empty(), "guetté après un seul refus : {:?}", veille());
    partage.lock().unwrap().progs.clear();
    faire(&mut b, &ctx, true, 12.0, &mut e);
    // Seconde partie refusée : guetté
    partage.lock().unwrap().progs = vec![jeu];
    faire(&mut b, &ctx, true, 12.0, &mut e);
    assert_eq!(veille(), vec![json!("rocketleague.exe")]);
}

/// Audit du 28/11 : une veille par nom de programme voit toutes les fenêtres d'un jeu ouvert plusieurs fois ; seules
/// les images du programme mesuré comptent
#[test]
fn seules_les_images_du_programme_mesure_comptent() {
    let mut im = nevermind_perf::fps::Images::du_programme(10);
    im.ligne("Application,ProcessID,MsBetweenPresents");
    im.ligne("jeu.exe,10,16.6");
    im.ligne("jeu.exe,20,100.0");
    im.ligne("jeu.exe,10,16.6");
    assert_eq!(im.nombre(), 2);
    let mut tout = nevermind_perf::fps::Images::default();
    tout.ligne("Application,ProcessID,MsBetweenPresents");
    tout.ligne("jeu.exe,10,16.6");
    tout.ligne("jeu.exe,20,100.0");
    assert_eq!(tout.nombre(), 2, "sans programme donné, tout compte");
}

/// Choix de Jordan du 11/12 (audit du 06/12, constat 3) : un jeu ouvert plusieurs fois (plusieurs comptes) était
/// mesuré sur la seule fenêtre trouvée en premier, et la partie finissait quand elle se fermait. Maintenant la mesure
/// suit tous ses programmes par leur nom, compte les images de celui au premier plan, et la partie finit quand le
/// dernier se ferme.
#[test]
fn un_jeu_ouvert_plusieurs_fois_suit_la_fenetre_devant() {
    use nevermind_perf::systeme::Partage;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    let ctx = contexte("multi-compte").partage();
    let demandes: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let d = Arc::clone(&demandes);
    ctx.fausse_aide(Arc::new(move |a: &str, p: &Value| {
        let mut l = d.lock().unwrap();
        l.push((a.to_string(), p.clone()));
        // (rattachée seulement si la veille sur le nom du jeu a été demandée avant)
        let veille = l.iter().any(|(x, p)| x == "fps.veiller" && p.to_string().contains("monjeu.exe"));
        Ok(match a {
            "fps.demarrer" => json!(if veille { "rattachee" } else { "nouvelle" }),
            // Le compte 10 tourne à 100 FPS (10 ms), le compte 20, au premier plan, à 20 FPS (50 ms)
            "fps.lire" => json!(format!(
                "Application,ProcessID,MsBetweenPresents\n{}",
                "MonJeu.exe,10,10.0\nMonJeu.exe,20,50.0\n".repeat(6)
            )),
            _ => json!("ok"),
        })
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let exe = r"C:\Jeux\MonJeu\MonJeu.exe";
    let compte = |pid| Programme { pid, nom: "MonJeu".into(), ..Default::default() };
    let partage = Arc::new(Mutex::new(Partage { progs: vec![compte(10), compte(20)], premier_plan: 20 }));
    let mut s = pc();
    s.partage = Some(Arc::clone(&partage));
    s.chemins.insert(10, exe.into());
    s.chemins.insert(20, exe.into());
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "MonJeu", "exes": [exe], "source": "Steam" }]), &mut e);
    faire(&mut b, &ctx, true, 60.0, &mut e);
    let journal = || std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    assert!(journal().contains("MonJeu est ouvert 2 fois"), "{}", journal());
    assert!(
        demandes.lock().unwrap().iter().any(|(a, p)| a == "fps.veiller" && p["Noms"] == json!(["monjeu.exe"])),
        "la mesure ne suit pas le jeu par son nom"
    );
    // Le premier compte se ferme : la partie continue sur l'autre
    partage.lock().unwrap().progs = vec![compte(20)];
    faire(&mut b, &ctx, true, 12.0, &mut e);
    assert!(!signaux(&e).iter().any(|(n, _)| n == "partie-finie"), "la partie a fini alors qu'un compte reste ouvert");
    assert!(journal().contains("MonJeu encore ouvert dans une autre fenêtre, la partie continue"), "{}", journal());
    // Le dernier se ferme : la partie finit, et son bilan ne compte que les images du compte au premier plan
    partage.lock().unwrap().progs.clear();
    faire(&mut b, &ctx, true, 6.0, &mut e);
    assert!(signaux(&e).iter().any(|(n, _)| n == "partie-finie"), "la partie ne finit pas avec le dernier compte");
    let fichier = ctx.donnees.join("fps.json");
    let debut = Instant::now();
    while !fichier.exists() && debut.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
        faire(&mut b, &ctx, true, 0.5, &mut e);
    }
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&fichier).expect("fps.json")).unwrap();
    let partie = if v.is_array() { v[0].clone() } else { v };
    let moyenne = partie["Avg"].as_f64().unwrap();
    assert!((moyenne - 20.0).abs() < 0.5, "moyenne {moyenne} : les images d'un autre compte ont compté");
}

/// Audit du 06/12, constat 6 : en veille par nom, les images d'un autre programme du même nom (jeu relancé par son
/// lanceur) étaient toutes jetées, puis la mesure se disait « bloquée par l'anti-triche ». Après 10 s sans une image du
/// programme suivi, alors que celles d'un autre arrivent, la mesure le suit.
#[test]
fn les_images_d_un_autre_programme_du_jeu_sont_suivies() {
    use nevermind_perf::systeme::Partage;
    use std::sync::{Arc, Mutex};
    let ctx = contexte("repli-pid").partage();
    ctx.fausse_aide(Arc::new(move |a: &str, _p: &Value| {
        Ok(match a {
            "fps.demarrer" => json!("rattachee"),
            // Seul le programme 99 affiche, à 50 FPS
            "fps.lire" => json!(format!("Application,ProcessID,MsBetweenPresents\n{}", "jeu.exe,99,20.0\n".repeat(10))),
            _ => json!("ok"),
        })
    }));
    let _ = ctx.ecrire_reglage("FpsMeasure", json!(true), false);
    let _ = ctx.ecrire_reglage("FpsVeille", json!(["jeu.exe"]), false);
    let exe = r"C:\Jeux\Jeu\Jeu.exe";
    let partage = Arc::new(Mutex::new(Partage {
        progs: vec![Programme { pid: 4242, nom: "Jeu".into(), ..Default::default() }],
        premier_plan: 4242,
    }));
    let mut s = pc();
    s.partage = Some(Arc::clone(&partage));
    s.chemins.insert(4242, exe.into());
    s.fichiers.push(ctx.appli.join("outils-tiers").join("PresentMon.exe").to_string_lossy().to_string());
    let mut b = BlocPerf::avec(Box::new(s), Box::new(FauxCompteur::default()));
    let mut e = Effets::default();
    b.signal(&ctx, "jeux-liste", &json!([{ "nom": "Jeu", "exes": [exe], "source": "Steam" }]), &mut e);
    // (le programme 99 vit aussi, sous un autre nom de fenêtre : il n'est pas reconnu comme le jeu)
    partage.lock().unwrap().progs.push(Programme { pid: 99, nom: "JeuRendu".into(), ..Default::default() });
    faire(&mut b, &ctx, true, 50.0, &mut e);
    let j = std::fs::read_to_string(ctx.donnees.join("journal.txt")).unwrap_or_default();
    assert!(j.contains("celles du programme 99 sont comptées"), "{j}");
    assert!(!j.contains("bloquée par l'anti-triche"), "{j}");
}
