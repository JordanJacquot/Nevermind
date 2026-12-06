//! Rejeu des enregistrements des mesures continues (cas\mesures\*.json, `cargo test` seulement) : les mêmes fichiers
//! que outils\tester-mesures.ps1 passe à la version PowerShell. Chaque demande passe par le canal (serveur::repondre),
//! sur le faux PC : PresentMon, la trace réseau et les tables TCP de Windows sont remplacés par l'enregistrement.
//! Les deux versions doivent donner exactement les réponses attendues.

use crate::actions::EtatAide;
use crate::essais::{ELODIE, FauxSysteme, NEVERMIND, etat_aide, p};
use crate::mesures::fps::Decoupeur;
use crate::serveur::{self, Journal};
use crate::systeme::{EvenementReseau, LigneTcp, RefusTrace, SortiePm, Systeme};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Un fichier du corpus cas\mesures
fn corpus(nom: &str, minimum: usize) -> Vec<Value> {
    let dossier =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("cas").join("mesures");
    let texte = std::fs::read_to_string(dossier.join(nom)).unwrap();
    let f: Value = serde_json::from_str(texte.trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(f["format"], 1, "{nom} : format");
    let cas = f["cas"].as_array().unwrap().clone();
    // (un fichier vidé ou coupé ne passe pas)
    assert!(cas.len() >= minimum, "{nom} : {} cas, au moins {minimum} attendus", cas.len());
    cas
}

/// Une demande, comme sur le canal ; la réponse en JSON
fn demander(s: &FauxSysteme, etat: &EtatAide, action: &str, p: &Value) -> Value {
    let ligne = json!({ "a": action, "p": p }).to_string();
    let (r, _) = serveur::repondre(&ligne, s, NEVERMIND as u32, etat, &Journal::default());
    serde_json::from_str(&r).unwrap()
}

/// Compare les réponses obtenues à celles attendues ; rend les différences
fn comparer(nom: &str, cas: &Value, reponses: &[Value], autres: &[(&str, Value)]) -> Vec<String> {
    let mut e = Vec::new();
    let attendues = cas["attendu"]["reponses"].as_array().unwrap();
    if attendues.len() != reponses.len() {
        e.push(format!("{nom} « {} » : {} réponses, {} attendues", cas["nom"], reponses.len(), attendues.len()));
    }
    for (k, (a, o)) in attendues.iter().zip(reponses).enumerate() {
        if a != o {
            e.push(format!("{nom} « {} », réponse {} :\n  attendu : {a}\n  obtenu  : {o}", cas["nom"], k + 1));
        }
    }
    for (n, o) in autres {
        if &cas["attendu"][n] != o {
            e.push(format!("{nom} « {} », {n} :\n  attendu : {}\n  obtenu  : {o}", cas["nom"], cas["attendu"][n]));
        }
    }
    e
}

#[test]
fn corpus_presentmon() {
    let mut echecs = Vec::new();
    for c in corpus("presentmon.json", 9) {
        let mut s = FauxSysteme::new();
        for (pid, nom) in c["entree"]["jeux"].as_object().unwrap() {
            s.processus.push(p(pid.parse().unwrap(), &format!("C:\\Jeux\\{}", nom.as_str().unwrap()), ELODIE));
        }
        let etat = etat_aide();
        let mut reponses = Vec::new();
        // (les sorties du PresentMon en cours, coupées en lignes comme le fait l'exe)
        let (mut sortie, mut erreurs) = (Decoupeur::default(), Decoupeur::default());
        let mut lances = 0;
        for e in c["entree"]["etapes"].as_array().unwrap() {
            if let Some(r) = e.get("presentmon_refus") {
                s.mesures.lock().unwrap().presentmon_refus = r.as_str().map(String::from);
                continue;
            }
            if let Some(a) = e["demande"].as_str() {
                reponses.push(demander(&s, &etat, a, &e["p"]));
                let n = s.mesures.lock().unwrap().lancements.iter().filter(|x| !x.contains("terminate")).count();
                if n != lances {
                    lances = n;
                    (sortie, erreurs) = (Decoupeur::default(), Decoupeur::default());
                }
                continue;
            }
            let rappel = s.mesures.lock().unwrap().rappel_pm.clone().expect("une sortie sans PresentMon lancé");
            if let Some(t) = e["sortie"].as_str() {
                sortie.ajouter(t.as_bytes(), |l| rappel(SortiePm::Ligne(l)));
            } else if let Some(t) = e["erreurs"].as_str() {
                erreurs.ajouter(t.as_bytes(), |l| rappel(SortiePm::Erreur(l)));
            } else {
                sortie.finir(|l| rappel(SortiePm::Ligne(l)));
                erreurs.finir(|l| rappel(SortiePm::Erreur(l)));
                rappel(SortiePm::Fin);
            }
        }
        let lancements = json!(s.mesures.lock().unwrap().lancements.clone());
        echecs.extend(comparer("presentmon.json", &c, &reponses, &[("lancements", lancements)]));
    }
    assert!(echecs.is_empty(), "\n{}", echecs.join("\n"));
}

/// Les données d'un événement de la trace, dans l'ordre de Windows : pid, taille, adresses de destination et source,
/// ports de destination et source (octets du réseau), puis la suite (non lue)
fn donnees(v: &Value) -> Option<Vec<u8>> {
    if v["vide"] == true {
        return None;
    }
    if let Some(h) = v["octets"].as_str() {
        return Some((0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect());
    }
    let v6 = [26, 27, 58, 59].contains(&v["id"].as_i64().unwrap());
    let mut b = Vec::new();
    b.extend((v["pid"].as_i64().unwrap() as i32).to_le_bytes());
    b.extend((v["taille"].as_i64().unwrap() as i32).to_le_bytes());
    for a in [&v["dst"], &v["src"]] {
        match a.as_str().unwrap().parse::<IpAddr>().unwrap() {
            IpAddr::V4(x) if v6 => b.extend(x.to_ipv6_mapped().octets()),
            IpAddr::V4(x) => b.extend(x.octets()),
            IpAddr::V6(x) => b.extend(x.octets()),
        }
    }
    for pt in [&v["dport"], &v["sport"]] {
        b.extend((pt.as_u64().unwrap() as u16).to_be_bytes());
    }
    b.extend([0u8; 8]);
    Some(b)
}

#[test]
fn corpus_trace_reseau() {
    let mut echecs = Vec::new();
    for c in corpus("trace-reseau.json", 4) {
        let s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
        let base = c["entree"]["base"].as_i64().unwrap();
        s.mesures.lock().unwrap().locales =
            c["entree"]["locales"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().parse().unwrap()).collect();
        let etat = etat_aide();
        let mut reponses = Vec::new();
        for e in c["entree"]["etapes"].as_array().unwrap() {
            if let Some(a) = e["demande"].as_str() {
                {
                    let mut m = s.mesures.lock().unwrap();
                    m.filetime = base + 10 * e["t"].as_i64().unwrap();
                    // Ce que Windows répond (codes de StartTrace dans l'ordre : 183, une session restée ouverte, est
                    // fermée par l'exe et la session redemandée ; puis EnableTraceEx2)
                    let w = &e["windows"];
                    let codes: Vec<u32> = w["demarrage"]
                        .as_array()
                        .map(|l| l.iter().map(|x| x.as_u64().unwrap() as u32).collect())
                        .unwrap_or_default();
                    let code = match codes.as_slice() {
                        [183, suite, ..] => *suite,
                        [c, ..] => *c,
                        [] => 0,
                    };
                    let activation = w["activation"].as_u64().unwrap_or(0) as u32;
                    m.trace_refus = if code != 0 {
                        Some(RefusTrace::Session(code))
                    } else if activation != 0 {
                        Some(RefusTrace::Fournisseur(activation))
                    } else {
                        None
                    };
                }
                reponses.push(demander(&s, &etat, a, &e["p"]));
            } else if e["fin"] == true {
                s.mesures.lock().unwrap().trace_tourne.store(false, Ordering::SeqCst);
            } else {
                for v in e["evenements"].as_array().unwrap() {
                    let d = donnees(v);
                    etat.mesures.flux.evenement(&EvenementReseau {
                        id: v["id"].as_u64().unwrap() as u16,
                        date: base + 10 * v["t"].as_i64().unwrap(),
                        donnees: d.as_deref(),
                    });
                }
            }
        }
        echecs.extend(comparer("trace-reseau.json", &c, &reponses, &[]));
    }
    assert!(echecs.is_empty(), "\n{}", echecs.join("\n"));
}

/// Un port en nombre, rangé comme Windows le range (octets du réseau dans un entier)
fn port_brut(p: &Value) -> u32 {
    let p = p.as_u64().unwrap() as u32;
    ((p & 0xFF) << 8) | ((p >> 8) & 0xFF)
}

fn adresse(t: &Value) -> [u8; 16] {
    let mut o = [0u8; 16];
    match t.as_str().unwrap().parse::<IpAddr>().unwrap() {
        IpAddr::V4(x) => o[..4].copy_from_slice(&x.octets()),
        IpAddr::V6(x) => o = x.octets(),
    }
    o
}

#[test]
fn corpus_tcp() {
    let mut echecs = Vec::new();
    for c in corpus("tcp.json", 3) {
        let s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
        let etat = etat_aide();
        let mut reponses = Vec::new();
        for passage in c["entree"]["passages"].as_array().unwrap() {
            {
                let mut m = s.mesures.lock().unwrap();
                for (i, cle) in ["v4", "v6"].into_iter().enumerate() {
                    m.tables[i] = passage[cle].as_array().map(|t| {
                        t.iter()
                            .map(|x| {
                                let l = LigneTcp {
                                    v6: i == 1,
                                    etat: x["etat"].as_u64().unwrap() as u32,
                                    adresse_locale: adresse(&x["local"]),
                                    adresse_distante: adresse(&x["distante"]),
                                    port_local: port_brut(&x["port_local"]),
                                    port_distant: port_brut(&x["port_distant"]),
                                    zone_locale: x["zone_locale"].as_u64().unwrap_or(0) as u32,
                                    zone_distante: x["zone_distante"].as_u64().unwrap_or(0) as u32,
                                    pid: x["pid"].as_u64().unwrap() as u32,
                                };
                                let octets =
                                    x["octets"].as_array().map(|o| (o[0].as_u64().unwrap(), o[1].as_u64().unwrap()));
                                (l, x["compter"] == true, octets)
                            })
                            .collect()
                    });
                }
            }
            reponses.push(demander(&s, &etat, "trafic.tcp", &Value::Null));
        }
        echecs.extend(comparer("tcp.json", &c, &reponses, &[]));
    }
    assert!(echecs.is_empty(), "\n{}", echecs.join("\n"));
}

/// Contre-épreuve : une réponse fausse glissée dans un cas fait échouer la comparaison
#[test]
fn contre_epreuve() {
    let mut c = corpus("tcp.json", 3).remove(0);
    let bonnes: Vec<Value> = c["attendu"]["reponses"].as_array().unwrap().clone();
    assert!(comparer("tcp.json", &c, &bonnes, &[]).is_empty());
    c["attendu"]["reponses"][0]["r"]["CompteursOk"] = json!(false);
    assert_eq!(comparer("tcp.json", &c, &bonnes, &[]).len(), 1);
}

/// Les âges se comptent dans l'horloge des événements (heure système) : un événement d'il y a 2,5 s a 2 500 ms, même
/// si l'heure système est très loin de zéro (avec un compteur QPC, l'âge vaudrait des milliards de ms : bug du 15/10)
#[test]
fn ages_en_heure_systeme() {
    let s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
    let etat = etat_aide();
    let maintenant = 134_064_000_000_000_000;
    s.mesures.lock().unwrap().filetime = maintenant;
    assert_eq!(demander(&s, &etat, "flux.demarrer", &Value::Null)["r"], "ok");
    let mut d = vec![0u8; 28];
    d[0] = 7;
    d[8..12].copy_from_slice(&[52, 1, 2, 3]);
    etat.mesures.flux.evenement(&EvenementReseau { id: 42, date: maintenant - 25_000_000, donnees: Some(&d) });
    let r = demander(&s, &etat, "flux.lire", &Value::Null);
    assert_eq!(r["r"][0], "7|udp|52.1.2.3|0|1|0|0|0|0|0|0|2500");
}

/// Au delà de 20 000 échanges, plus aucun n'est ajouté (20 001 gardés, comme NetFlow : « Count > 20000 »)
#[test]
fn echanges_bornes() {
    let s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
    let etat = etat_aide();
    assert_eq!(demander(&s, &etat, "flux.demarrer", &Value::Null)["r"], "ok");
    for i in 0..20_100u32 {
        let mut d = vec![0u8; 28];
        d[..4].copy_from_slice(&(100_000 + i).to_le_bytes()); // (des programmes du compte qui demande)
        d[8..12].copy_from_slice(&[52, 1, 2, 3]);
        etat.mesures.flux.evenement(&EvenementReseau { id: 42, date: 1, donnees: Some(&d) });
    }
    assert_eq!(demander(&s, &etat, "flux.lire", &Value::Null)["r"].as_array().unwrap().len(), 20_001);
}

/// Second audit du 09/11 (P2) : deux comptes ouverts en même temps. flux.lire ne rend que les programmes du compte qui
/// demande et ceux des comptes du système, comme lecture.chemins ; trafic.tcp rend toutes les connexions (n'importe quel
/// compte lit cette liste lui-même, comme la version PowerShell : essai réel du 10/11), mais les octets, que Windows ne
/// compte que pour un administrateur, seulement pour ceux-là : jamais le volume échangé par un autre compte
/// (800 : Élodie, qui demande ; 801 : Bruno ; 950 : un service ; 777 : compte illisible).
#[test]
fn trafic_et_trace_seulement_du_compte_qui_demande() {
    let mut s = FauxSysteme::new();
    s.processus.push(p(950, "C:\\Windows\\System32\\svchost.exe", "S-1-5-20"));
    let etat = etat_aide();
    // La trace : un échange de chacun
    assert_eq!(demander(&s, &etat, "flux.demarrer", &Value::Null)["r"], "ok");
    for pid in [800u32, 801, 950, 777] {
        let mut d = vec![0u8; 28];
        d[..4].copy_from_slice(&pid.to_le_bytes());
        d[8..12].copy_from_slice(&[52, 1, 2, 3]);
        etat.mesures.flux.evenement(&EvenementReseau { id: 42, date: 1, donnees: Some(&d) });
    }
    let r = demander(&s, &etat, "flux.lire", &Value::Null);
    let mut pids: Vec<&str> =
        r["r"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().split('|').next().unwrap()).collect();
    pids.sort_unstable();
    assert_eq!(pids, ["800", "950"], "{r}");
    // Les connexions TCP : une de chacun
    let ligne = |pid: u32| LigneTcp {
        v6: false,
        etat: 5,
        adresse_locale: [192, 168, 1, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        adresse_distante: [52, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        port_local: pid,
        port_distant: 0xBB01,
        zone_locale: 0,
        zone_distante: 0,
        pid,
    };
    let mut table: Vec<_> = [800, 801, 950, 777].map(|pid| (ligne(pid), true, Some((10, 20)))).to_vec();
    // (une connexion fermée qui attend, TIME_WAIT, sans programme : gardée, comme la version PowerShell)
    table.push((LigneTcp { etat: 11, ..ligne(0) }, false, None));
    s.mesures.lock().unwrap().tables[0] = Some(table);
    let r = demander(&s, &etat, "trafic.tcp", &Value::Null);
    let fins: Vec<(&str, &str)> = r["r"]["Lignes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let l = l.as_str().unwrap();
            (l.split('|').next().unwrap(), l.rsplit('|').nth(1).unwrap())
        })
        .collect();
    assert_eq!(fins, [("800", "10"), ("801", "0"), ("950", "10"), ("777", "0"), ("0", "0")], "{r}");
    assert!(r["r"]["Lignes"][1].as_str().unwrap().ends_with("|0|0"), "{r}");
    // Un programme dont le compte ne se lit pas : refusé, comme lecture.chemins
    let (r, _) = serveur::repondre(r#"{"a":"trafic.tcp"}"#, &s, 0, &etat, &Journal::default());
    assert!(r.contains("Demande refusée"), "{r}");
}

/// Audit du 08/11 : deux Aides (deux comptes ouverts en même temps, ou une copie d'essai à côté de la copie installée)
/// ont chacune leurs sessions de mesure (FPS et réseau) : l'une n'arrête plus jamais celles de l'autre
#[test]
fn deux_aides_ont_chacune_leurs_sessions() {
    use aide_regles::canal;
    let bruno = "S-1-5-21-1111111111-2222222222-3333333333-1002";
    let installee = canal::suffixe("C:\\Program Files\\Mindset\\Programmes\\Nevermind").unwrap();
    let essai = canal::suffixe("D:\\Essai\\Nevermind").unwrap();
    let mut vus = Vec::new();
    for (sid, suffixe) in [(ELODIE, &installee), (bruno, &installee), (ELODIE, &essai)] {
        let s = FauxSysteme::new();
        let etat = etat_aide();
        s.nommer_sessions(&canal::nom_session_fps(sid, suffixe), &canal::nom_session_reseau(sid, suffixe));
        assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
        assert_eq!(demander(&s, &etat, "flux.demarrer", &Value::Null)["r"], "ok");
        etat.mesures.arreter_tout(&s);
        let m = s.mesures.lock().unwrap();
        let fps = canal::nom_session_fps(sid, suffixe);
        // PresentMon lancé et sa session fermée sous le nom de cette Aide, jamais sous le nom commun
        assert!(
            m.lancements[0].ends_with(&format!("--stop_existing_session --session_name {fps}")),
            "{:?}",
            m.lancements
        );
        assert_eq!(m.lancements.last().unwrap(), &format!("--terminate_existing_session --session_name {fps}"));
        assert!(m.lancements.iter().all(|l| !l.ends_with("--session_name Nevermind")), "{:?}", m.lancements);
        assert_eq!(m.traces, vec![canal::nom_session_reseau(sid, suffixe)]);
        vus.push((fps, m.traces[0].clone()));
    }
    for (i, (f, r)) in vus.iter().enumerate() {
        assert!(vus.iter().skip(i + 1).all(|(g, t)| g != f && t != r), "{vus:?}");
    }
}

/// Au démarrage, l'Aide nomme ses sessions (compte servi et copie) et ferme seulement sa propre trace restée ouverte,
/// et (second audit du 09/11) sa propre session des FPS : PresentMon tué avec une Aide tuée la laisse dans Windows, et
/// la mesure suivante pouvait la trouver encore prise
#[test]
fn le_demarrage_nomme_les_sessions_et_ferme_la_trace_restee() {
    let f = Arc::new(FauxSysteme::new());
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    let suffixe = aide_regles::canal::suffixe("C:\\Program Files\\Mindset\\Programmes\\Nevermind").unwrap();
    let attendu = (
        aide_regles::canal::nom_session_fps(ELODIE, &suffixe),
        aide_regles::canal::nom_session_reseau(ELODIE, &suffixe),
    );
    assert_eq!(f.sessions(), attendu);
    assert_eq!(f.mesures.lock().unwrap().traces_fermees, vec![attendu.1]);
    assert_eq!(f.mesures.lock().unwrap().sessions_fps_fermees, vec![attendu.0]);
}

/// Second audit du 09/11 (P1) : l'Aide en SYSTEM (session 0) et l'Aide de secours (session de l'utilisateur) du même
/// compte. Le verrou est dans `Global\`, commun aux deux sessions (`Local\` : un par session, la seconde passait). Et
/// une seconde Aide qui n'a pas le canal (déjà pris par la première) s'arrête sans fermer la trace de la première.
#[test]
fn une_seconde_aide_ne_coupe_pas_la_trace_de_la_premiere() {
    let suffixe = aide_regles::canal::suffixe("C:\\Program Files\\Mindset\\Programmes\\Nevermind").unwrap();
    let f = Arc::new(FauxSysteme::new());
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    assert_eq!(f.verrous(), vec![format!("Global\\Nevermind-Aide-{ELODIE}-{suffixe}")]);
    // Le canal déjà pris : rien n'est fermé
    let seconde = Arc::new(FauxSysteme::new().avec_canal_pris());
    serveur::lancer(Arc::clone(&seconde), Some(ELODIE));
    let m = seconde.mesures.lock().unwrap();
    assert!(m.traces_fermees.is_empty() && m.sessions_fps_fermees.is_empty() && m.lancements.is_empty());
}

/// L'Aide qui s'arrête arrête PresentMon (et ferme sa session) et la trace
#[test]
fn arret_de_l_aide() {
    let s = FauxSysteme::new();
    let etat = etat_aide();
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
    assert_eq!(demander(&s, &etat, "flux.demarrer", &Value::Null)["r"], "ok");
    let tourne = Arc::clone(&s.mesures.lock().unwrap().trace_tourne);
    etat.mesures.arreter_tout(&s);
    assert!(!tourne.load(Ordering::SeqCst));
    assert_eq!(
        s.mesures.lock().unwrap().lancements.last().unwrap(),
        "--terminate_existing_session --session_name Nevermind"
    );
}

/// Gels (audit du 10/11, M3) : quand un nouveau PresentMon prend la place de celui qui tourne (la veille de bf6, guetté
/// d'office, puis un autre jeu qui démarre), l'Aide fermait d'abord la session de l'ancien (`--terminate_existing_session`,
/// jusqu'à 3 s) avant de répondre, et Nevermind attendait sur le fil des blocs. Le nouveau PresentMon ferme lui-même
/// cette session (`--stop_existing_session`) : l'ancien est coupé sans cette attente. Un vrai arrêt (`fps.arreter`)
/// ferme toujours la session. Faux PC à la fermeture lente (3 s).
#[test]
fn un_nouveau_presentmon_n_attend_pas_la_fermeture_de_l_ancien() {
    use std::time::{Duration, Instant};
    let mut s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
    s.processus.push(p(4242, r"C:\Jeux\Hades\Hades.exe", ELODIE));
    let etat = etat_aide();
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
    s.mesures.lock().unwrap().fermeture_lente = Some(Duration::from_secs(3));
    // Un autre jeu démarre : sa mesure remplace la veille
    let t = Instant::now();
    assert_eq!(demander(&s, &etat, "fps.demarrer", &json!({ "Pid": 4242 }))["r"], "ok");
    let duree = t.elapsed();
    assert!(
        duree < Duration::from_secs(1),
        "fps.demarrer a pris {duree:?} : la fermeture de l'ancienne session attendue"
    );
    let lancements = s.mesures.lock().unwrap().lancements.clone();
    assert_eq!(lancements.len(), 2, "{lancements:?}");
    assert!(lancements[1].starts_with("--process_id 4242 "), "{lancements:?}");
    assert!(lancements[1].contains("--stop_existing_session --session_name "), "{lancements:?}");
    // La partie finie : l'arrêt ferme bien la session
    s.mesures.lock().unwrap().fermeture_lente = None;
    assert_eq!(demander(&s, &etat, "fps.arreter", &Value::Null)["r"], "ok");
    let lancements = s.mesures.lock().unwrap().lancements.clone();
    assert!(lancements.last().unwrap().starts_with("--terminate_existing_session --session_name "), "{lancements:?}");
}

/// Audit du 28/11 : environ une partie sur dix sans FPS, « Use --session_name with a different name » (la session de
/// l'ancien PresentMon pas encore rendue). Le PresentMon qui le dit est relancé une fois, sans que Nevermind voie
/// l'erreur ni la fin ; au second refus, l'erreur et la fin passent comme avant.
#[test]
fn session_encore_prise_relance_une_fois() {
    let mut s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
    s.processus.push(p(4242, r"C:\Jeux\Hades\Hades.exe", ELODIE));
    let etat = etat_aide();
    let refus = "PresentMon: a session named X already exists.          Use --session_name with a different name to start a new session.";
    let parler = |s: &FauxSysteme, sortie: SortiePm| {
        let rappel = s.mesures.lock().unwrap().rappel_pm.clone().unwrap();
        rappel(sortie);
    };
    assert_eq!(demander(&s, &etat, "fps.demarrer", &json!({ "Pid": 4242 }))["r"], "ok");
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    let lu = demander(&s, &etat, "fps.lire", &Value::Null)["r"].as_str().unwrap().to_string();
    assert!(!lu.contains("#ERR") && !lu.contains("#FIN"), "{lu}");
    let lancements = s.mesures.lock().unwrap().lancements.clone();
    assert_eq!(lancements.len(), 2, "{lancements:?}");
    assert!(lancements[1].starts_with("--process_id 4242 "), "{lancements:?}");
    // Le second PresentMon mesure bien
    parler(&s, SortiePm::Ligne("Application,ProcessID".into()));
    parler(&s, SortiePm::Ligne("Hades.exe,4242".into()));
    let lu = demander(&s, &etat, "fps.lire", &Value::Null)["r"].as_str().unwrap().to_string();
    assert!(lu.contains("Hades.exe,4242"), "{lu}");
    // Un second refus de suite : plus de relance, l'erreur et la fin arrivent
    assert_eq!(demander(&s, &etat, "fps.arreter", &Value::Null)["r"], "ok");
    assert_eq!(demander(&s, &etat, "fps.demarrer", &json!({ "Pid": 4242 }))["r"], "ok");
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    let _ = demander(&s, &etat, "fps.lire", &Value::Null);
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    let lu = demander(&s, &etat, "fps.lire", &Value::Null)["r"].as_str().unwrap().to_string();
    assert!(lu.contains("#ERR") && lu.contains("#FIN"), "{lu}");
}

/// Audit du 06/12 : en veille avant un jeu, « session déjà ouverte » perdait la relance (elle n'avait lieu qu'à la
/// lecture d'une mesure rattachée) et la veille ne repartait qu'à la demande suivante, 30 s plus tard, sans second
/// essai, sans jamais fermer la session. L'entretien de l'Aide la relance aussitôt ; un jeu lancé ensuite s'y
/// rattache. Au second refus : la session est fermée et Nevermind l'apprend à sa demande de veille suivante.
#[test]
fn veille_session_encore_prise_relancee_aussitot() {
    let mut s = FauxSysteme::new().avec_compte_par_defaut(ELODIE);
    s.processus.push(p(4242, r"C:\Jeux\BF6\bf6.exe", ELODIE));
    let etat = etat_aide();
    let fps = &etat.mesures.fps;
    let refus = "PresentMon: a session named X already exists.          Use --session_name with a different name to start a new session.";
    let parler = |s: &FauxSysteme, sortie: SortiePm| {
        let rappel = s.mesures.lock().unwrap().rappel_pm.clone().unwrap();
        rappel(sortie);
    };
    let lancements = |s: &FauxSysteme| s.mesures.lock().unwrap().lancements.clone();
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
    assert!(!fps.relance_due());
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    // La relance attend l'entretien (boucle de l'Aide), pas la demande de veille suivante
    assert!(fps.relance_due());
    fps.entretenir(&s);
    assert!(!fps.relance_due());
    let l = lancements(&s);
    assert_eq!(l.len(), 2, "{l:?}");
    assert!(l[1].starts_with("--process_name \"bf6.exe\" "), "{l:?}");
    // La veille relancée est bien là : la même demande de veille ne relance rien, et le jeu s'y rattache
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
    assert_eq!(lancements(&s).len(), 2);
    assert_eq!(demander(&s, &etat, "fps.demarrer", &json!({ "Pid": 4242 }))["r"], "rattachee");
    assert_eq!(demander(&s, &etat, "fps.arreter", &Value::Null)["r"], "ok");

    // Deux refus de suite en veille : la session est fermée, l'échec dit une fois, puis une veille neuve
    let n = lancements(&s).len();
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    fps.entretenir(&s);
    parler(&s, SortiePm::Erreur(refus.into()));
    parler(&s, SortiePm::Fin);
    assert!(fps.relance_due());
    fps.entretenir(&s);
    assert!(!fps.relance_due());
    let l = lancements(&s);
    assert_eq!(l.len(), n + 3, "{l:?}");
    assert!(l.last().unwrap().starts_with("--terminate_existing_session "), "{l:?}");
    let r = demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }));
    assert!(r["e"].as_str().unwrap_or_default().contains("veille relancée"), "{r}");
    assert!(lancements(&s).last().unwrap().starts_with("--process_name \"bf6.exe\" "));
    assert_eq!(demander(&s, &etat, "fps.veiller", &json!({ "Noms": ["bf6.exe"] }))["r"], "ok");
}
