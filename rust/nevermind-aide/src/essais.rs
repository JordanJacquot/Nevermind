//! Essais de l'exe sur un faux PC (`cargo test` seulement) : la couche Windows est remplacée, rien n'est touché sur le
//! vrai PC. Le corpus cas\aide\environnement.json y passe, avec le reste de ce que font les demandes.

use crate::actions::{self, EtatAide};
use crate::serveur::{self, Journal};
use crate::systeme::*;
use aide_regles::carte::{self, FicheCarte};
use aide_regles::demandes::{self, Carte, ContexteProgrammes, Demarrage, Pc, REGLE_ANCIENNE};
use aide_regles::demarrage::LecturesDemarrage;
use aide_regles::dossiers::Dossiers;
use aide_regles::fermeture::Fiche;
use aide_regles::registre::Ruche;
use aide_regles::texte;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub(crate) const ELODIE: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";
const BRUNO: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";
const RACINE: &str = "C:\\Program Files\\Mindset\\Programmes\\Nevermind";
/// Nevermind (Mindset.exe de la copie), celui qui fait les demandes
pub(crate) const NEVERMIND: i64 = 9000;
const MAINTENANT: i64 = 639_000_000_000_000_000;
const JOUR: i64 = 864_000_000_000;

/// Un faux processus
#[derive(Clone)]
pub(crate) struct FauxProcessus {
    pub(crate) pid: i64,
    pub(crate) chemin: String,
    compte: String,
    session: i64,
    protection: i64,
    eleve: i64,
}

#[derive(Default)]
struct Etat {
    registre: HashMap<(String, String), ValeurLue>,
    regles: Vec<String>,
    fermes: Vec<i64>,
    points: Vec<String>,
    effaces: Vec<String>,
    appels: Vec<String>,
}

/// Le faux PC
pub(crate) struct FauxSysteme {
    dossiers: Dossiers,
    compte: String,
    admin: bool,
    pub(crate) processus: Vec<FauxProcessus>,
    fichiers: HashMap<String, Vec<Entree>>,
    etat: Mutex<Etat>,
    // Pour le faux canal : les connexions qui arrivent, une par une
    connexions: Arc<Mutex<VecDeque<FausseConnexion>>>,
    reponses: Arc<Mutex<Vec<String>>>,
    /// M6 : ce numéro est redonné par Windows à ce processus juste après la lecture de la fiche (le processus visé
    /// s'est terminé entre-temps)
    pub(crate) redonne_apres_fiche: Mutex<HashMap<i64, FauxProcessus>>,
    redonnes: Mutex<HashMap<i64, FauxProcessus>>,
    /// Les noms des sessions de mesure, une fois donnés
    sessions: Mutex<Option<(String, String)>>,
    /// Les fausses mesures (PresentMon, trace réseau, tables TCP) : rejouées par essais_mesures
    pub(crate) mesures: Arc<Mutex<FaussesMesures>>,
    /// Les noms des verrous demandés au démarrage
    verrous: Mutex<Vec<String>>,
    /// Le canal est déjà pris par une autre Aide (le premier exemplaire est refusé par Windows)
    canal_pris: bool,
    /// Le verrou « une seule Aide » : nom public pris par un autre programme (l'Aide continue et le note), ou tenu par
    /// une autre Aide (elle s'arrête)
    nom_du_verrou_pris: bool,
    verrou_occupe: bool,
    /// Le compte des processus que le faux PC ne liste pas (aucun : illisible), comme ceux des mesures rejouées
    compte_par_defaut: Option<String>,
    /// La lecture des règles du pare-feu prend ce temps (le vrai PC les parcourt une par une, par COM)
    regles_lentes: Option<std::time::Duration>,
    /// Le dossier de l'Aide peut être modifié par les Utilisateurs
    dossier_ouvert: bool,
}

/// Ce que le faux PC répond pour les mesures continues
#[derive(Default)]
pub(crate) struct FaussesMesures {
    /// Refus de PresentMon (absent, mal signé) ; aucun : il est là et bien signé
    pub(crate) presentmon_refus: Option<String>,
    /// Ce qui est lancé, dans l'ordre : les arguments de chaque PresentMon, et ceux de la fermeture de sa session
    pub(crate) lancements: Vec<String>,
    /// La fermeture de la session d'un PresentMon arrêté prend ce temps (jusqu'à 3 s en vrai) ; gels
    pub(crate) fermeture_lente: Option<std::time::Duration>,
    /// Le nom de session de chaque trace réseau démarrée
    pub(crate) traces: Vec<String>,
    /// Les traces restées ouvertes fermées au démarrage de l'Aide (leur nom)
    pub(crate) traces_fermees: Vec<String>,
    /// Les sessions des FPS restées ouvertes fermées au démarrage de l'Aide (leur nom)
    pub(crate) sessions_fps_fermees: Vec<String>,
    /// Où parle le dernier PresentMon lancé
    pub(crate) rappel_pm: Option<RappelPm>,
    /// Ce que Windows répond au prochain démarrage de la trace (aucun : accepté)
    pub(crate) trace_refus: Option<RefusTrace>,
    /// Où arrivent les événements de la trace en cours, et si elle tourne
    pub(crate) rappel_trace: Option<RappelTrace>,
    pub(crate) trace_tourne: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) locales: Vec<std::net::IpAddr>,
    pub(crate) filetime: i64,
    /// Tables TCP (IPv4, IPv6 ; aucune : illisible), et pour chaque connexion (son index dans sa table) : comptage
    /// accepté, et octets lus
    pub(crate) tables: [Option<Vec<ConnexionFausse>>; 2],
}

/// Une connexion de la fausse table TCP : la ligne, comptage accepté, octets lus
pub(crate) type ConnexionFausse = (LigneTcp, bool, Option<(u64, u64)>);

/// Un faux PresentMon lancé (rien à arrêter : il ne parle que quand l'essai le fait parler)
struct FauxLance;

impl Lance for FauxLance {
    fn arreter(&mut self) {}
}

/// Une fausse trace
struct FausseTrace(Arc<std::sync::atomic::AtomicBool>);

impl Trace for FausseTrace {
    fn tourne(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn arreter(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Un faux processus tenu par sa poignée : il reste celui qui a été ouvert. Si son numéro est redonné après la lecture
/// de sa fiche, c'est qu'il s'est terminé (tant qu'une poignée est ouverte, Windows ne redonne pas un numéro : c'est le
/// seul cas possible)
struct FauxTenu<'a> {
    s: &'a FauxSysteme,
    x: FauxProcessus,
}

impl FauxTenu<'_> {
    fn remplace(&self) -> bool {
        self.s.redonnes.lock().unwrap().get(&self.x.pid).is_some_and(|n| n.chemin != self.x.chemin)
    }
}

impl ProcessusTenu for FauxTenu<'_> {
    fn fiche(&self) -> Fiche {
        let f = fiche_de(&self.x);
        if let Some(n) = self.s.redonne_apres_fiche.lock().unwrap().remove(&self.x.pid) {
            self.s.redonnes.lock().unwrap().insert(self.x.pid, n);
        }
        f
    }
    fn debut(&self) -> Option<i64> {
        Some(self.x.pid * 1000)
    }
    fn actif(&self) -> bool {
        !self.remplace()
    }
    fn chemin(&self) -> String {
        self.x.chemin.clone()
    }
    fn terminer(&self) -> bool {
        self.s.etat().fermes.push(self.x.pid);
        true
    }
}

fn fiche_de(x: &FauxProcessus) -> Fiche {
    Fiche {
        id: x.pid,
        chemin: x.chemin.clone(),
        session: Some(x.session),
        compte: x.compte.clone(),
        protection: Some(x.protection),
        eleve: Some(x.eleve),
    }
}

pub(crate) fn p(pid: i64, chemin: &str, compte: &str) -> FauxProcessus {
    FauxProcessus { pid, chemin: chemin.into(), compte: compte.into(), session: 1, protection: 0, eleve: 0 }
}

impl FauxSysteme {
    pub(crate) fn new() -> FauxSysteme {
        let w = "C:\\Windows";
        let entree = |chemin: &str, dossier: bool, lien: bool, age_jours: i64| Entree {
            chemin: chemin.into(),
            dossier,
            lien,
            lecture_seule: false,
            taille: 1000,
            ecrit: MAINTENANT - age_jours * JOUR,
        };
        let mut fichiers = HashMap::new();
        fichiers.insert(
            format!("{w}\\Minidump"),
            vec![
                entree(&format!("{w}\\Minidump\\ancien.dmp"), false, false, 3),
                entree(&format!("{w}\\Minidump\\recent.dmp"), false, false, 0),
                entree(&format!("{w}\\Minidump\\sous"), true, false, 3),
                entree(&format!("{w}\\Minidump\\lien"), true, true, 3),
            ],
        );
        fichiers.insert(
            format!("{w}\\Minidump\\sous"),
            vec![entree(&format!("{w}\\Minidump\\sous\\vieux.dmp"), false, false, 9)],
        );
        fichiers.insert(
            format!("{w}\\Minidump\\lien"),
            vec![entree("C:\\Users\\x\\Documents\\nevermind-piege.txt", false, false, 9)],
        );
        FauxSysteme {
            dossiers: Dossiers {
                windows: w.into(),
                programmes: "C:\\Program Files".into(),
                programmes_x86: "C:\\Program Files (x86)".into(),
                donnees_communes: "C:\\ProgramData".into(),
            },
            compte: "S-1-5-18".into(),
            admin: true,
            processus: vec![
                p(NEVERMIND, &format!("{RACINE}\\Mindset.exe"), ELODIE),
                p(800, "C:\\Jeux\\chrome.exe", ELODIE),
                p(801, "C:\\Jeux\\chrome.exe", BRUNO),
                p(802, "C:\\Windows\\chrome.exe", ELODIE),
                FauxProcessus { protection: 1, ..p(803, "C:\\Jeux\\chrome.exe", ELODIE) },
                p(804, "C:\\Autre\\chrome.exe", ELODIE),
                p(805, "C:\\Users\\x\\Downloads\\Mindset.exe", ELODIE),
            ],
            fichiers,
            etat: Mutex::default(),
            connexions: Arc::default(),
            reponses: Arc::default(),
            mesures: Arc::default(),
            redonne_apres_fiche: Mutex::default(),
            redonnes: Mutex::default(),
            sessions: Mutex::default(),
            verrous: Mutex::default(),
            canal_pris: false,
            nom_du_verrou_pris: false,
            verrou_occupe: false,
            compte_par_defaut: None,
            regles_lentes: None,
            dossier_ouvert: false,
        }
    }

    fn etat(&self) -> std::sync::MutexGuard<'_, Etat> {
        self.etat.lock().unwrap()
    }

    /// Le canal est déjà pris par une autre Aide : son premier exemplaire est refusé
    pub(crate) fn avec_canal_pris(mut self) -> Self {
        self.canal_pris = true;
        self
    }

    /// Le nom public du verrou est déjà pris par un programme sans droits : l'Aide garde son verrou protégé
    pub(crate) fn avec_nom_du_verrou_pris(mut self) -> Self {
        self.nom_du_verrou_pris = true;
        self
    }

    /// Une autre Aide tient déjà le verrou
    pub(crate) fn avec_verrou_occupe(mut self) -> Self {
        self.verrou_occupe = true;
        self
    }

    /// Le dossier de l'Aide peut être modifié par les Utilisateurs
    pub(crate) fn avec_dossier_ouvert(mut self) -> Self {
        self.dossier_ouvert = true;
        self
    }

    /// La lecture des règles du pare-feu prend ce temps
    pub(crate) fn avec_regles_lentes(mut self, d: std::time::Duration) -> Self {
        self.regles_lentes = Some(d);
        self
    }

    /// Les processus que le faux PC ne liste pas sont de ce compte
    pub(crate) fn avec_compte_par_defaut(mut self, sid: &str) -> Self {
        self.compte_par_defaut = Some(sid.into());
        self
    }

    /// Les noms des verrous demandés
    pub(crate) fn verrous(&self) -> Vec<String> {
        self.verrous.lock().unwrap().clone()
    }
}

impl LecturesDemarrage for FauxSysteme {
    fn commande_run(&self, _run32: bool, _nom: &str) -> Option<String> {
        None
    }
    fn antivirus(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Pc for FauxSysteme {
    fn dossiers(&self) -> &Dossiers {
        &self.dossiers
    }
    fn fichier_existe(&self, chemin: &str) -> bool {
        texte::finit(chemin, ".exe")
    }
    fn processus_existe(&self, pid: i64) -> bool {
        self.processus.iter().any(|x| x.pid == pid)
    }
    fn carte(&self, index: i32) -> Option<Carte> {
        (index == 12).then(|| Carte { index, guid: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0".into() })
    }
    fn fiche_carte(&self, index: i32) -> Option<FicheCarte> {
        // 12 : la carte de la connexion ; 13 : le Wi-Fi (route par défaut lui aussi) ; 14 : VirtualBox ; 15 : une
        // seconde prise Ethernet, sans route
        let ethernet = FicheCarte {
            description: "Intel(R) Ethernet Controller I226-V".into(),
            materielle: true,
            connecteur: true,
            type_carte: 6,
            support: 14,
            route_defaut: true,
        };
        match index {
            12 => Some(ethernet),
            13 => Some(FicheCarte {
                description: "Intel(R) Wi-Fi 6E AX211".into(),
                type_carte: 71,
                support: 9,
                ..ethernet
            }),
            14 => Some(FicheCarte {
                description: "VirtualBox Host-Only Ethernet Adapter".into(),
                materielle: false,
                connecteur: false,
                ..ethernet
            }),
            15 => Some(FicheCarte { route_defaut: false, ..ethernet }),
            _ => None,
        }
    }
    fn dns_locaux(&self, _carte: &Carte) -> Vec<String> {
        vec!["192.168.1.1".into()]
    }
    fn dns_origine(&self, _guid: &str) -> Option<String> {
        None
    }
    fn contexte(&self) -> Result<ContexteProgrammes, String> {
        Ok(ContexteProgrammes { services_pid: [600].into_iter().collect(), ..Default::default() })
    }
    fn processus_protege(&self, _chemin: &str) -> bool {
        false
    }
}

impl Systeme for FauxSysteme {
    fn identite(&self) -> Identite {
        Identite { compte: self.compte.clone(), admin: self.admin, pid: 4242 }
    }
    fn racine(&self) -> String {
        RACINE.into()
    }
    fn heure_locale(&self) -> String {
        "2026-10-26T12:00:00".into()
    }
    fn ticks_utc(&self) -> i64 {
        MAINTENANT
    }
    fn ticks_local(&self, utc: i64) -> i64 {
        utc + 36_000_000_000
    }
    fn reg_lire(&self, _ruche: Ruche, cle: &str, nom: &str) -> Option<ValeurLue> {
        self.etat().registre.get(&(cle.to_string(), nom.to_string())).cloned()
    }
    fn reg_ecrire(&self, _ruche: Ruche, cle: &str, nom: &str, valeur: &ValeurLue) -> Result<(), String> {
        self.etat().registre.insert((cle.into(), nom.into()), valeur.clone());
        Ok(())
    }
    fn reg_effacer(&self, _ruche: Ruche, cle: &str, nom: &str) -> Result<(), String> {
        self.etat().registre.remove(&(cle.to_string(), nom.to_string()));
        Ok(())
    }
    fn reg_effacer_arbre(&self, _ruche: Ruche, cle: &str) -> Result<(), String> {
        self.etat().registre.retain(|(c, _), _| !c.starts_with(cle));
        Ok(())
    }
    fn service_regler(&self, nom: &str, demarrage: Demarrage, lancer: bool, arreter: bool) -> Result<(), String> {
        self.etat().appels.push(format!("service {nom} {demarrage:?} {lancer} {arreter}"));
        Ok(())
    }
    fn dns_appliquer(&self, _carte: &Carte, serveurs: &[String]) -> Result<(), String> {
        self.etat().appels.push(format!("dns {}", serveurs.join(",")));
        Ok(())
    }
    fn dns_vider_cache(&self) {}
    fn carte_relancer(&self, index: i32) -> Result<(), String> {
        self.etat().appels.push(format!("relance carte {index}"));
        Ok(())
    }
    fn reseau_public(&self, index: i32) -> Result<(), String> {
        self.etat().appels.push(format!("public carte {index}"));
        Ok(())
    }
    fn pare_feu_regles(&self) -> Result<Vec<String>, String> {
        if let Some(d) = self.regles_lentes {
            std::thread::sleep(d);
        }
        Ok(self.etat().regles.clone())
    }
    fn pare_feu_ajouter(&self, nom: &str, programme: &str, service: Option<&str>, entrant: bool) -> Result<(), String> {
        self.etat().appels.push(format!("bloque {nom} {programme} {service:?} {entrant}"));
        self.etat().regles.push(nom.into());
        Ok(())
    }
    fn pare_feu_retirer(&self, nom: &str) -> Result<(), String> {
        self.etat().regles.retain(|r| r != nom);
        Ok(())
    }
    fn pare_feu_renommer(&self, ancien: &str, nouveau: &str) -> Result<(), String> {
        for r in self.etat().regles.iter_mut() {
            if r == ancien {
                *r = nouveau.into();
            }
        }
        Ok(())
    }
    fn pare_feu_activer(&self) -> Result<(), String> {
        Ok(())
    }
    fn point_restauration(&self, description: &str) -> Result<(), String> {
        self.etat().points.push(description.into());
        Ok(())
    }
    fn retirer_exclusion(&self, _element: &str) {}
    fn wifi_manuel(&self, _profil: &str) {}
    fn smb1_couper(&self, _client: bool) {}
    fn lecture_pc(&self) -> Value {
        json!({ "SecureBoot": null, "TpmOk": false, "Tpm": null, "Fiabilite": {} })
    }
    fn lecture_securite(&self) -> Value {
        json!({ "ExclusionsNombre": -1, "Menaces": [], "Detections": [], "DetectionsLues": false })
    }
    fn taches(&self) -> Vec<TacheVue> {
        let t = |nom: &str, dossier: &str, compte: &str, desactivee: bool| TacheVue {
            nom: nom.into(),
            dossier: dossier.into(),
            desactivee,
            compte: compte.into(),
            groupe: String::new(),
            actions: vec![("C:\\x.exe".into(), "-a".into())],
        };
        vec![
            t("A moi", "\\", ELODIE, false),
            t("Au système", "\\Mindset\\", "SYSTEM", false),
            t("A Bruno", "\\", BRUNO, false),
            t("Coupée", "\\", ELODIE, true),
            t("Microsoft", "\\Microsoft\\Windows\\", "SYSTEM", false),
        ]
    }
    fn traduire_compte(&self, nom: &str) -> Option<String> {
        texte::egal(nom, "SYSTEM").then(|| "S-1-5-18".into())
    }
    fn chemins_processus(&self) -> Vec<(i64, String)> {
        self.processus.iter().map(|x| (x.pid, x.chemin.clone())).collect()
    }
    fn entrees(&self, dossier: &str) -> Vec<Entree> {
        self.fichiers.get(dossier).cloned().unwrap_or_default()
    }
    fn dossier_existe(&self, dossier: &str) -> bool {
        self.fichiers.contains_key(dossier)
    }
    fn effacer_fichier(&self, chemin: &str, _lecture_seule: bool) -> Result<(), ErreurEffacement> {
        self.etat().effaces.push(chemin.into());
        Ok(())
    }
    fn effacer_dossier_vide(&self, dossier: &str) {
        self.etat().effaces.push(format!("{dossier}\\"));
    }
    fn processus(&self) -> Vec<ProcessusVu> {
        self.processus
            .iter()
            .map(|x| ProcessusVu { pid: x.pid, nom: texte::nom_fichier(&x.chemin).to_string() })
            .collect()
    }
    fn chemin_processus(&self, pid: i64) -> String {
        self.processus.iter().find(|x| x.pid == pid).map(|x| x.chemin.clone()).unwrap_or_default()
    }
    fn fiche(&self, pid: i64, chemin: &str) -> Fiche {
        let actuel = self.redonnes.lock().unwrap().get(&pid).cloned();
        let f = match actuel.as_ref().or_else(|| self.processus.iter().find(|x| x.pid == pid)) {
            Some(x) => fiche_de(x),
            None => Fiche { id: pid, chemin: chemin.into(), ..Default::default() },
        };
        // (la fiche lue, le processus visé se termine et son numéro est redonné)
        if let Some(n) = self.redonne_apres_fiche.lock().unwrap().remove(&pid) {
            self.redonnes.lock().unwrap().insert(pid, n);
        }
        f
    }
    fn compte_processus(&self, pid: i64) -> String {
        self.processus
            .iter()
            .find(|x| x.pid == pid)
            .map(|x| x.compte.clone())
            .or_else(|| self.compte_par_defaut.clone())
            .unwrap_or_default()
    }
    fn tenir_processus(&self, pid: i64) -> Option<Box<dyn ProcessusTenu + '_>> {
        let actuel = self.redonnes.lock().unwrap().get(&pid).cloned();
        let x = actuel.or_else(|| self.processus.iter().find(|x| x.pid == pid).cloned())?;
        Some(Box::new(FauxTenu { s: self, x }))
    }

    fn presentmon(&self) -> Result<String, String> {
        match &self.mesures.lock().unwrap().presentmon_refus {
            Some(e) => Err(e.clone()),
            None => Ok(format!("{RACINE}\\fichiers\\outils-tiers\\PresentMon.exe")),
        }
    }
    fn lancer_presentmon(&self, _chemin: &str, arguments: &str, rappel: RappelPm) -> Result<Box<dyn Lance>, String> {
        let mut m = self.mesures.lock().unwrap();
        m.lancements.push(arguments.into());
        m.rappel_pm = Some(rappel);
        Ok(Box::new(FauxLance))
    }
    fn fermer_session_presentmon(&self, _chemin: &str) {
        let lente = self.mesures.lock().unwrap().fermeture_lente;
        if let Some(d) = lente {
            std::thread::sleep(d);
        }
        let s = self.sessions().0;
        self.mesures.lock().unwrap().lancements.push(format!("--terminate_existing_session --session_name {s}"));
    }
    fn nommer_sessions(&self, fps: &str, reseau: &str) {
        *self.sessions.lock().unwrap() = Some((fps.into(), reseau.into()));
    }
    fn sessions(&self) -> (String, String) {
        self.sessions.lock().unwrap().clone().unwrap_or_else(|| {
            (aide_regles::canal::SESSION_FPS_COMMUNE.into(), aide_regles::canal::SESSION_RESEAU_COMMUNE.into())
        })
    }
    fn fermer_sessions_restees(&self) {
        let (fps, reseau) = self.sessions();
        let mut m = self.mesures.lock().unwrap();
        m.sessions_fps_fermees.push(fps);
        m.traces_fermees.push(reseau);
    }
    fn demarrer_trace(&self, rappel: RappelTrace) -> Result<Box<dyn Trace>, RefusTrace> {
        let session = self.sessions().1;
        let mut m = self.mesures.lock().unwrap();
        m.traces.push(session);
        if let Some(r) = m.trace_refus.take() {
            return Err(r);
        }
        m.rappel_trace = Some(rappel);
        m.trace_tourne = Arc::new(std::sync::atomic::AtomicBool::new(true));
        Ok(Box::new(FausseTrace(Arc::clone(&m.trace_tourne))))
    }
    fn adresses_locales(&self) -> Vec<std::net::IpAddr> {
        self.mesures.lock().unwrap().locales.clone()
    }
    fn filetime(&self) -> i64 {
        self.mesures.lock().unwrap().filetime
    }
    fn table_tcp(&self, v6: bool) -> Option<Vec<LigneTcp>> {
        let m = self.mesures.lock().unwrap();
        m.tables[usize::from(v6)].as_ref().map(|t| t.iter().map(|x| x.0.clone()).collect())
    }
    fn tcp_compter(&self, l: &LigneTcp) -> bool {
        let m = self.mesures.lock().unwrap();
        m.tables[usize::from(l.v6)].as_ref().and_then(|t| t.iter().find(|x| &x.0 == l)).is_some_and(|x| x.1)
    }
    fn tcp_octets(&self, l: &LigneTcp) -> Option<(u64, u64)> {
        let m = self.mesures.lock().unwrap();
        m.tables[usize::from(l.v6)].as_ref().and_then(|t| t.iter().find(|x| &x.0 == l)).and_then(|x| x.2)
    }
}

// --- Un faux canal

pub(crate) struct FausseConnexion {
    client: u32,
    morceaux: VecDeque<Option<Vec<u8>>>,
    reponses: Arc<Mutex<Vec<String>>>,
}

impl Connexion for FausseConnexion {
    fn client(&self) -> u32 {
        self.client
    }
    fn lire(&mut self, tampon: &mut [u8], _ms: u32) -> Result<Option<usize>, String> {
        match self.morceaux.pop_front() {
            None => Ok(Some(0)),
            Some(None) => Ok(None),
            Some(Some(o)) => {
                let n = o.len().min(tampon.len());
                tampon[..n].copy_from_slice(&o[..n]);
                if n < o.len() {
                    self.morceaux.push_front(Some(o[n..].to_vec()));
                }
                Ok(Some(n))
            }
        }
    }
    fn ecrire(&mut self, octets: &[u8]) -> Result<(), String> {
        self.reponses.lock().unwrap().push(String::from_utf8_lossy(octets).into_owned());
        Ok(())
    }
}

fn connexion(client: u32, morceaux: &[Option<&[u8]>], reponses: &Arc<Mutex<Vec<String>>>) -> FausseConnexion {
    FausseConnexion {
        client,
        morceaux: morceaux.iter().map(|m| m.map(<[u8]>::to_vec)).collect(),
        reponses: Arc::clone(reponses),
    }
}

pub(crate) struct FausseEcoute(Option<FausseConnexion>, Arc<Mutex<VecDeque<FausseConnexion>>>);

impl Ecoute for FausseEcoute {
    type C = FausseConnexion;
    fn attendre(&mut self, _ms: u32) -> Result<bool, String> {
        if self.0.is_some() {
            return Ok(true);
        }
        match self.1.lock().unwrap().pop_front() {
            Some(c) => {
                self.0 = Some(c);
                Ok(true)
            }
            // (plus de connexion : la boucle s'arrête)
            None => Err("fin de l'essai".into()),
        }
    }
    fn connexion(self) -> FausseConnexion {
        self.0.expect("connexion")
    }
}

impl Hote for FauxSysteme {
    type E = FausseEcoute;
    fn verrou(&self, nom: &str) -> Verrouillage {
        self.verrous.lock().unwrap().push(nom.into());
        if self.verrou_occupe {
            return Verrouillage::Occupe(format!("Une autre Aide tient déjà le verrou ({nom}), l'Aide s'arrête"));
        }
        let remarque = self.nom_du_verrou_pris.then(|| {
            format!("Le nom {nom} est déjà pris par un autre programme : l'Aide garde son verrou protégé et continue")
        });
        Verrouillage::Pris { garde: Box::new(()), remarque }
    }
    fn preparer_aide_temp(&self, _dossier: &str, _admin: bool) -> Result<(), String> {
        Ok(())
    }
    fn droits_dossier(&self, dossier: &str) -> Result<DroitsDossier, String> {
        let droit = |sid: &str, masque: u32| DroitLu { sid: sid.into(), masque, herite_seulement: false };
        let mut l = vec![droit("S-1-5-18", 0x1f01ff), droit("S-1-5-32-544", 0x1f01ff)];
        // (les Utilisateurs : en lecture, ou en modification dans le dossier de l'Aide « ouvert »)
        let ouvert = self.dossier_ouvert && dossier == RACINE;
        l.push(droit("S-1-5-32-545", if ouvert { 0x1301bf } else { 0x1200a9 }));
        Ok(DroitsDossier { proprietaire: "S-1-5-32-544".into(), autorisations: Some(l) })
    }
    fn canal(
        &self,
        nom: &str,
        sddl: &str,
        premier: bool,
        proprietaire: Option<&str>,
    ) -> Result<FausseEcoute, ErreurCanal> {
        self.etat().appels.push(format!("canal {nom} {sddl} {premier} {proprietaire:?}"));
        if premier && self.canal_pris {
            return Err(ErreurCanal::Indisponible("Tous les canaux sont occupés.".into()));
        }
        Ok(FausseEcoute(None, Arc::clone(&self.connexions)))
    }
}

pub(crate) fn etat_aide() -> EtatAide {
    EtatAide {
        admin: true,
        compte: "S-1-5-18".into(),
        pid: 4242,
        temp: format!("{RACINE}\\aide-temp\\"),
        dossier_ouvert: false,
        mesures: Default::default(),
    }
}

/// Une demande, comme sur le canal ; rend la réponse en JSON
fn demander(s: &FauxSysteme, client: u32, ligne: &str) -> Value {
    let (r, _) = serveur::repondre(ligne, s, client, &etat_aide(), &Journal::default());
    serde_json::from_str(&r).unwrap()
}

// ---------------------------------------------------------------------------------------------------------------

/// cas\aide\environnement.json : de vraies demandes, en lecture seule, à une Aide dont l'environnement est piégé.
/// Ici, l'Aide ne lit aucune variable d'environnement : les dossiers viennent du faux PC (C:\Windows).
#[test]
fn corpus_environnement() {
    let dossier = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("cas").join("aide");
    let dossier = std::env::var_os("NEVERMIND_CAS").map(std::path::PathBuf::from).unwrap_or(dossier);
    let f: Value = serde_json::from_str(
        std::fs::read_to_string(dossier.join("environnement.json")).unwrap().trim_start_matches('\u{feff}'),
    )
    .unwrap();
    assert_eq!(f["format"], 1);
    let cas = f["cas"].as_array().unwrap();
    assert!(cas.len() >= 8);
    let s = FauxSysteme::new();
    let mut echecs = Vec::new();
    for c in cas {
        let mut e = c["entree"].to_string();
        e = e.replace("{pid}", &NEVERMIND.to_string());
        let e: Value = serde_json::from_str(&e).unwrap();
        let ligne = json!({ "a": e["action"], "p": e["parametres"] }).to_string();
        let r = demander(&s, NEVERMIND as u32, &ligne);
        let a = &c["attendu"];
        let texte = r.to_string();
        let ok = r["ok"] == a["ok"]
            && a["contient"].as_str().is_none_or(|x| texte.contains(x))
            && a["absent"].as_str().is_none_or(|x| !texte.contains(x));
        if !ok {
            echecs.push(format!("{} : {texte}", c["nom"]));
        }
    }
    assert!(echecs.is_empty(), "environnement.json :\n{}", echecs.join("\n"));
}

#[test]
fn bonjour_et_demandes_inconnues() {
    let s = FauxSysteme::new();
    let r = demander(&s, 1, r#"{"a":"aide.bonjour","p":{}}"#);
    assert_eq!(r["r"]["Version"], 6);
    assert_eq!(r["r"]["Compte"], "S-1-5-18");
    assert_eq!(r["r"]["Temp"], format!("{RACINE}\\aide-temp\\"));
    assert_eq!(demander(&s, 1, r#"{"a":"reg.lire","p":{}}"#)["e"], "L'Aide ne connaît pas la demande « reg.lire ».");
    assert_eq!(demander(&s, 1, "pas du json")["ok"], false);
    assert_eq!(demander(&s, 1, r#"{"a":"fps.lire"}"#)["r"], "");
    assert_eq!(demander(&s, 1, r#"{"a":"flux.lire"}"#)["e"], "La trace réseau ne tourne pas.");
}

#[test]
fn registre_valeur_d_origine_gardee_une_fois() {
    let s = FauxSysteme::new();
    let cle = "HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers";
    s.reg_ecrire(
        Ruche::Machine,
        "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers",
        "HwSchMode",
        &ValeurLue::DWord(1),
    )
    .unwrap();
    let r = demander(
        &s,
        1,
        &json!({"a":"reg.ecrire","p":{"Cle":cle,"Nom":"HwSchMode","Valeur":2,"Type":"DWord"}}).to_string(),
    );
    assert_eq!(r["r"], "ok");
    let origine =
        s.reg_lire(Ruche::Machine, "SOFTWARE\\Mindset\\Nevermind\\Aide\\Origines", &format!("{cle}|HwSchMode"));
    let attendu =
        format!("{{\"Path\":{},\"Name\":\"HwSchMode\",\"Existed\":true,\"Value\":1,\"Kind\":\"DWord\"}}", json!(cle));
    assert_eq!(origine, Some(ValeurLue::Texte(attendu.clone())));
    // Une seconde fois : la toute première valeur reste
    demander(&s, 1, &json!({"a":"reg.ecrire","p":{"Cle":cle,"Nom":"HwSchMode","Valeur":1,"Type":"DWord"}}).to_string());
    let origine =
        s.reg_lire(Ruche::Machine, "SOFTWARE\\Mindset\\Nevermind\\Aide\\Origines", &format!("{cle}|HwSchMode"));
    assert_eq!(origine, Some(ValeurLue::Texte(attendu)));
    assert_eq!(
        s.reg_lire(Ruche::Machine, "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers", "HwSchMode"),
        Some(ValeurLue::DWord(1))
    );
    // Une valeur absente avant : notée absente
    demander(&s, 1, &json!({"a":"reg.effacer","p":{"Cle":"HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection","Nom":"AllowTelemetry"}}).to_string());
    let o = s.reg_lire(
        Ruche::Machine,
        "SOFTWARE\\Mindset\\Nevermind\\Aide\\Origines",
        "HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection|AllowTelemetry",
    );
    assert_eq!(
        o,
        Some(ValeurLue::Texte(
            "{\"Path\":\"HKLM:\\\\SOFTWARE\\\\Policies\\\\Microsoft\\\\Windows\\\\DataCollection\",\"Name\":\"AllowTelemetry\",\"Existed\":false,\"Value\":null,\"Kind\":null}".into()
        ))
    );
    // Oublier les origines
    demander(&s, 1, r#"{"a":"origines.oublier"}"#);
    assert!(s.etat().registre.keys().all(|(c, _)| !c.contains("Origines")));
}

#[test]
fn restauration_une_par_jour() {
    let s = FauxSysteme::new();
    let d = r#"{"a":"restauration.creer","p":{"Description":"Nevermind"}}"#;
    assert_eq!(demander(&s, 1, d)["r"], "ok");
    assert_eq!(s.etat().points, vec!["Nevermind".to_string()]);
    assert_eq!(
        s.reg_lire(Ruche::Machine, "SOFTWARE\\Mindset\\Nevermind\\Aide", "DerniereRestauration"),
        Some(ValeurLue::Texte(MAINTENANT.to_string()))
    );
    // Un point de moins de 24 h : c'est lui qui sert
    assert_eq!(demander(&s, 1, d)["r"], "recent");
    assert_eq!(s.etat().points.len(), 1);
}

#[test]
fn fermer_seulement_ce_que_la_regle_permet() {
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"processus.fermer","p":{"Nom":"chrome"}}"#);
    // 800 seulement : 801 (autre compte), 802 (dossier de Windows), 803 (protégé) restent ; 804 aussi est fermé
    assert_eq!(r["r"], 2);
    assert_eq!(s.etat().fermes, vec![800, 804]);
    // Par chemin : seulement ce programme-là
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"processus.fermer","p":{"Chemin":"C:\\Autre\\chrome.exe"}}"#);
    assert_eq!(r["r"], 1);
    assert_eq!(s.etat().fermes, vec![804]);
    // Sans savoir qui demande : refusé
    let r = demander(&s, 0, r#"{"a":"processus.fermer","p":{"Nom":"chrome"}}"#);
    assert_eq!(r["e"], "Demande refusée : programme qui fait la demande inconnu.");
    // Un Mindset.exe : jamais par son nom
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"processus.fermer","p":{"Nom":"Mindset"}}"#);
    assert_eq!(r["ok"], false);
}

/// M6 (audit du 08/11) : le programme visé se termine juste après la lecture de sa fiche, et Windows redonne aussitôt
/// son numéro à un autre processus (un service, un programme d'un autre compte) : l'Aide (SYSTEM) ne doit pas fermer
/// ce nouveau processus
#[test]
fn un_numero_redonne_entre_la_fiche_et_la_fermeture_n_est_pas_ferme() {
    let s = FauxSysteme::new();
    s.redonne_apres_fiche
        .lock()
        .unwrap()
        .insert(800, FauxProcessus { eleve: 1, ..p(800, "C:\\Windows\\System32\\svchost.exe", "S-1-5-18") });
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"processus.fermer","p":{"Nom":"chrome"}}"#);
    assert_eq!(r["r"], 1, "{r}");
    assert_eq!(s.etat().fermes, vec![804], "le processus qui a repris le numéro a été fermé : {:?}", s.etat().appels);
}

#[test]
fn pare_feu_regles_de_nevermind_seulement() {
    let s = FauxSysteme::new();
    s.etat().regles = vec![
        "Nevermind : bloque Truc".into(),
        format!("{REGLE_ANCIENNE}Truc"),
        "Nevermind : bloque Machin".into(),
        "Core Networking - DNS (UDP-Out)".into(),
    ];
    demander(&s, 1, r#"{"a":"pare-feu.debloquer","p":{"Nom":"Nevermind : bloque Truc"}}"#);
    assert_eq!(
        s.etat().regles,
        vec!["Nevermind : bloque Machin".to_string(), "Core Networking - DNS (UDP-Out)".to_string()]
    );
    demander(&s, 1, r#"{"a":"pare-feu.debloquer-tout"}"#);
    assert_eq!(s.etat().regles, vec!["Core Networking - DNS (UDP-Out)".to_string()]);
    // Anciennes règles renommées au démarrage
    s.etat().regles.push(format!("{REGLE_ANCIENNE}Vieux"));
    actions::renommer_anciennes_regles(&s).unwrap();
    assert!(s.etat().regles.contains(&"Nevermind : bloque Vieux".to_string()));
}

#[test]
fn nettoyage_sans_suivre_les_liens() {
    let s = FauxSysteme::new();
    let r = demander(&s, 1, r#"{"a":"nettoyage.lister","p":{"Id":"dump","Top":10}}"#);
    assert_eq!(r["r"]["Count"], 2, "{r}");
    assert_eq!(r["r"]["Size"], 2000.0);
    assert!(!r.to_string().contains("nevermind-piege"));
    // (dates en heure locale)
    assert_eq!(r["r"]["Top"][0][2], MAINTENANT - 3 * JOUR + 36_000_000_000);
    let r = demander(&s, 1, r#"{"a":"nettoyage.lancer","p":{"Id":"dump"}}"#);
    assert_eq!(r["r"]["Deleted"], 2);
    assert_eq!(r["r"]["Log"][0], "[SUPPRIMÉ] C:\\Windows\\Minidump\\ancien.dmp - 1 Ko");
    let effaces = s.etat().effaces.clone();
    assert!(!effaces.iter().any(|e| e.contains("recent") || e.contains("piege") || e.contains("lien")), "{effaces:?}");
    assert!(effaces.contains(&"C:\\Windows\\Minidump\\sous\\".to_string()));
}

/// Petit défaut de l'audit du 08/11 : un compte standard ne peut pas lire où sont les programmes des autres comptes ;
/// l'Aide ne les lui donne pas non plus (seulement les siens et ceux des comptes du système)
#[test]
fn chemins_du_compte_seulement() {
    let mut s = FauxSysteme::new();
    s.processus.push(p(4242, "C:\\Windows\\System32\\svchost.exe", "S-1-5-19"));
    s.processus.push(FauxProcessus { compte: String::new(), ..p(4343, "C:\\Illisible\\x.exe", "") });
    let r =
        demander(&s, NEVERMIND as u32, r#"{"a":"lecture.chemins","p":{"Pids":["800","801","4242","4343","9000"]}}"#);
    let mut pids: Vec<&String> = r["r"].as_object().unwrap().keys().collect();
    pids.sort();
    assert_eq!(pids, vec!["4242", "800", "9000"], "{r}");
    assert_eq!(r["r"]["800"], "C:\\Jeux\\chrome.exe");
    assert_eq!(demander(&s, 0, r#"{"a":"lecture.chemins","p":{"Pids":["800"]}}"#)["ok"], false);
}

#[test]
fn taches_du_compte_seulement() {
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"lecture.taches"}"#);
    let noms: Vec<&str> = r["r"].as_array().unwrap().iter().map(|t| t["Nom"].as_str().unwrap()).collect();
    assert_eq!(noms, vec!["A moi", "Au système"]);
    assert_eq!(demander(&s, 0, r#"{"a":"lecture.taches"}"#)["ok"], false);
}

#[test]
fn demande_trop_longue_trop_lente_ou_vide() {
    let s = FauxSysteme::new();
    let rep = Arc::new(Mutex::new(Vec::new()));
    let j = Journal::default();
    let gros = vec![b'x'; 70_000];
    serveur::traiter(connexion(1, &[Some(&gros)], &rep), &s, &etat_aide(), &j);
    serveur::traiter(connexion(1, &[Some(b"{\"a\":"), None], &rep), &s, &etat_aide(), &j);
    serveur::traiter(connexion(1, &[Some(b"\r\n")], &rep), &s, &etat_aide(), &j);
    assert!(rep.lock().unwrap().is_empty());
    let l = j.lignes();
    assert!(l[0].ends_with("Échange interrompu : demande trop longue (plus de 64 Ko), connexion coupée"), "{l:?}");
    assert!(l[1].ends_with("Échange interrompu : demande trop lente (plus de 5 s), connexion coupée"), "{l:?}");
    assert_eq!(l.len(), 2);
    // Une demande en deux morceaux, finie par une fin de ligne : une réponse, finie par \r\n
    serveur::traiter(
        connexion(1, &[Some(b"{\"a\":\"aide."), Some(b"bonjour\"}\r\nreste")], &rep),
        &s,
        &etat_aide(),
        &j,
    );
    let r = rep.lock().unwrap();
    assert_eq!(r.len(), 1);
    assert!(r[0].starts_with("{\"ok\":true") && r[0].ends_with("}\r\n"));
    assert!(j.lignes()[2].ends_with("aide.bonjour : fait"));
}

/// En SYSTEM, avec les droits administrateur : seulement Mindset.exe de ce dossier, sous le compte servi
#[test]
fn canal_client_et_compte_verifies() {
    let f = Arc::new(FauxSysteme::new());
    let rep = Arc::clone(&f.reponses);
    let ligne: &[u8] = b"{\"a\":\"aide.bonjour\"}\n";
    {
        let mut c = f.connexions.lock().unwrap();
        c.push_back(connexion(NEVERMIND as u32, &[Some(ligne)], &rep)); // Nevermind : répond
        c.push_back(connexion(805, &[Some(ligne)], &rep)); // un Mindset.exe ailleurs : refusé
        c.push_back(connexion(806, &[Some(ligne)], &rep)); // Mindset.exe de ce dossier, mais d'un autre compte : refusé
    }
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(rep.lock().unwrap().len(), 1);
    let appels = f.etat().appels.clone();
    let suffixe = aide_regles::canal::suffixe(RACINE).unwrap();
    assert!(
        appels[0].starts_with(&format!("canal Nevermind-Aide-{ELODIE}-{suffixe} O:SYD:P(D;;0x1f019f;;;NU)")),
        "{appels:?}"
    );
    assert!(appels[0].ends_with(" true None"), "{appels:?}");
    assert!(appels[1].ends_with(" false Some(\"S-1-5-18\")"), "{appels:?}");
}

/// Pour qui l'Aide démarre : jamais sans -Sid en SYSTEM, jamais pour un autre compte en secours
#[test]
fn demarrage_refuse_sans_le_bon_sid() {
    for (compte, sid) in [("S-1-5-18", None), ("S-1-5-18", Some("pas-un-sid")), (ELODIE, Some(BRUNO))] {
        let mut f = FauxSysteme::new();
        f.compte = compte.into();
        let f = Arc::new(f);
        serveur::lancer(Arc::clone(&f), sid);
        assert!(f.etat().appels.is_empty(), "{compte} {sid:?} : l'Aide a ouvert son canal");
    }
    // Contre-épreuve : le bon SID, le canal est ouvert
    let mut f = FauxSysteme::new();
    f.compte = ELODIE.into();
    let f = Arc::new(f);
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    assert!(!f.etat().appels.is_empty());
}

#[test]
fn verification_avant_action() {
    // Une demande refusée ne touche à rien
    let s = FauxSysteme::new();
    let r = demander(&s, 1, r#"{"a":"service.regler","p":{"Nom":"WinDefend","Demarrage":"Disabled"}}"#);
    assert!(demandes::est_un_refus(r["e"].as_str().unwrap()));
    assert!(s.etat().appels.is_empty());
    let r = demander(&s, 1, r#"{"a":"service.regler","p":{"Nom":"DiagTrack","Demarrage":"disabled","Arreter":true}}"#);
    assert_eq!(r["r"], "ok");
    assert_eq!(s.etat().appels, vec!["service DiagTrack Desactive false true".to_string()]);
    // DNS : seulement après vérification, et l'origine est retenue la première fois
    let r = demander(&s, 1, r#"{"a":"dns.regler","p":{"Index":12,"Serveurs":["1.1.1.1","1.0.0.1"]}}"#);
    assert_eq!(r["r"], "ok");
    assert!(
        s.reg_lire(Ruche::Machine, "SOFTWARE\\Mindset\\Nevermind\\Aide\\Dns", "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0")
            .is_some()
    );
}

/// Relancer une carte réseau : seulement la carte de la connexion (une vraie prise Ethernet qui porte la route par
/// défaut), et seulement après vérification ; une demande refusée ne touche à aucune carte
#[test]
fn carte_relancer_seulement_la_connexion() {
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"carte.relancer","p":{"Index":12}}"#);
    assert_eq!(r["r"], "ok", "{r}");
    assert_eq!(s.etat().appels, vec!["relance carte 12".to_string()]);
    let refus = [
        (r#"{"Index":13}"#, carte::PAS_FILAIRE),
        (r#"{"Index":14}"#, carte::VIRTUELLE),
        (r#"{"Index":15}"#, carte::SANS_ROUTE),
        (r#"{"Index":99}"#, carte::ABSENTE),
        (r#"{"Index":0}"#, carte::NON_VALABLE),
        (r#"{"Index":-12}"#, carte::NON_VALABLE),
        (r#"{"Index":"12"}"#, carte::NON_VALABLE),
        (r#"{"Index":12.0}"#, carte::NON_VALABLE),
        (r#"{"Index":true}"#, carte::NON_VALABLE),
        (r#"{"Index":[12]}"#, carte::NON_VALABLE),
        (r#"{"Index":4294967308}"#, carte::NON_VALABLE),
        (r#"{}"#, carte::NON_VALABLE),
    ];
    for (p, message) in refus {
        let s = FauxSysteme::new();
        let r = demander(&s, NEVERMIND as u32, &format!(r#"{{"a":"carte.relancer","p":{p}}}"#));
        assert_eq!(r["e"], message, "{p} : {r}");
        assert!(demandes::est_un_refus(message));
        assert!(s.etat().appels.is_empty(), "{p} : {:?}", s.etat().appels);
    }
}

/// « Tout restaurer » remet le DNS automatique avec une liste vide, que PowerShell 5.1 envoie parfois comme un objet
/// vide (« "Serveurs":{} », une liste vide sortie d'un « if ») : acceptée comme dans la version PowerShell (essai réel
/// du 27/10 sur GitHub : refusée, le DNS restait sur 1.1.1.1)
#[test]
fn dns_automatique_avec_une_liste_vide() {
    for serveurs in ["[]", "{}", "null", "\"\"", "[\"\"]"] {
        let s = FauxSysteme::new();
        let ligne = format!("{{\"a\":\"dns.regler\",\"p\":{{\"Index\":12,\"Serveurs\":{serveurs}}}}}");
        let r = demander(&s, NEVERMIND as u32, &ligne);
        assert_eq!(r["ok"], true, "Serveurs = {serveurs} : {r}");
        assert!(s.etat().appels.iter().any(|a| a == "dns "), "Serveurs = {serveurs} : {:?}", s.etat().appels);
    }
    // (un objet non vide n'est pas une liste de serveurs : refusé, comme en PowerShell)
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"dns.regler","p":{"Index":12,"Serveurs":{"a":"1.1.1.1"}}}"#);
    assert_eq!(r["ok"], false);
}

/// Lot K (audit du 10/11) : un programme sans droits a pris le nom public du verrou de l'Aide (`Global\Nevermind-Aide-...`)
/// avant elle. Avant : l'Aide s'arrêtait sans rien noter, et Nevermind restait sans Aide. Maintenant l'Aide garde son
/// verrou protégé (espace de noms privé, réservé aux administrateurs et au système), continue, et le note au journal.
#[test]
fn le_nom_du_verrou_pris_par_un_programme_sans_droits_est_note() {
    let f = Arc::new(FauxSysteme::new().avec_nom_du_verrou_pris());
    let rep = Arc::clone(&f.reponses);
    f.connexions.lock().unwrap().push_back(connexion(NEVERMIND as u32, &[Some(b"{\"a\":\"aide.journal\"}\n")], &rep));
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let r = rep.lock().unwrap().join("");
    assert!(r.contains("déjà pris par un autre programme"), "rien n'est noté au journal : {r}");
    assert!(r.contains("démarrée"), "l'Aide ne démarre pas : {r}");
}

/// Audit du 06/12 : l'Aide en SYSTEM vérifie elle-même que son dossier est réservé au système et aux administrateurs.
/// Sinon, elle le note au journal et ne lance pas PresentMon (pris dans ce dossier), mais le reste marche toujours.
#[test]
fn le_dossier_de_l_aide_modifiable_est_note_et_presentmon_refuse() {
    let demandes = [&b"{\"a\":\"aide.journal\"}\n"[..], b"{\"a\":\"fps.veiller\",\"p\":{\"Noms\":[\"bf6.exe\"]}}\n"];
    let lancer = |f: FauxSysteme| {
        let f = Arc::new(f);
        let rep = Arc::clone(&f.reponses);
        for d in demandes {
            f.connexions.lock().unwrap().push_back(connexion(NEVERMIND as u32, &[Some(d)], &rep));
        }
        serveur::lancer(Arc::clone(&f), Some(ELODIE));
        std::thread::sleep(std::time::Duration::from_millis(300));
        rep.lock().unwrap().join("")
    };
    let r = lancer(FauxSysteme::new().avec_dossier_ouvert());
    assert!(r.contains("Alerte : le dossier de l'Aide peut être modifié") && r.contains("S-1-5-32-545"), "{r}");
    assert!(r.contains("l'Aide ne lance pas PresentMon"), "{r}");
    assert!(r.contains("démarrée"), "l'Aide ne démarre pas : {r}");
    // Protégé (comme l'installation le fait) : rien à noter, PresentMon lancé
    let r = lancer(FauxSysteme::new());
    assert!(!r.contains("Alerte") && !r.contains("l'Aide ne lance pas PresentMon"), "{r}");
}

/// Lot E (gardé par le lot K) : une seconde Aide s'arrête au verrou, sans ouvrir de canal ni rien fermer
#[test]
fn une_seconde_aide_s_arrete_au_verrou() {
    let f = Arc::new(FauxSysteme::new().avec_verrou_occupe());
    serveur::lancer(Arc::clone(&f), Some(ELODIE));
    assert!(f.etat().appels.is_empty(), "la seconde Aide a ouvert son canal : {:?}", f.etat().appels);
    let m = f.mesures.lock().unwrap();
    assert!(m.traces_fermees.is_empty() && m.sessions_fps_fermees.is_empty());
}

/// Restes du 10/11 (« l'Aide muette à la toute première demande ») : au démarrage, l'Aide ouvre son canal, puis renommait
/// les anciennes règles du pare-feu (toutes les règles de Windows lues une par une par COM) AVANT d'écouter. Pendant ce
/// temps, Nevermind trouve le canal ouvert, s'y connecte (Windows accepte la connexion avant ConnectNamedPipe) et
/// attend une réponse qui ne vient qu'à la fin du renommage : sa sonde (1,5 s) conclut à une Aide muette. Maintenant le
/// renommage se fait à côté, et la première demande reçoit sa réponse tout de suite. Les anciennes règles sont quand
/// même renommées.
#[test]
fn la_premiere_demande_n_attend_pas_le_renommage_des_regles() {
    let f = Arc::new(FauxSysteme::new().avec_regles_lentes(std::time::Duration::from_millis(2500)));
    f.etat().regles = vec![format!("{REGLE_ANCIENNE}Vieux")];
    let rep = Arc::clone(&f.reponses);
    f.connexions.lock().unwrap().push_back(connexion(NEVERMIND as u32, &[Some(b"{\"a\":\"aide.bonjour\"}\n")], &rep));
    let debut = std::time::Instant::now();
    let f2 = Arc::clone(&f);
    let aide = std::thread::spawn(move || serveur::lancer(f2, Some(ELODIE)));
    while rep.lock().unwrap().is_empty() {
        assert!(debut.elapsed() < std::time::Duration::from_secs(10), "aucune réponse");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let attente = debut.elapsed();
    aide.join().unwrap();
    assert!(
        attente < std::time::Duration::from_millis(1000),
        "la première demande a attendu {attente:?} : plus que la sonde de Nevermind (1,5 s)"
    );
    assert!(rep.lock().unwrap()[0].contains("\"ok\":true"), "{:?}", rep.lock().unwrap());
    assert_eq!(f.etat().regles, vec!["Nevermind : bloque Vieux".to_string()], "anciennes règles pas renommées");
}

/// Audit du 28/11 : l'origine du DNS gardée par l'Aide n'était jamais oubliée. Elle l'est dès que le DNS est remis
/// comme avant Nevermind (ici : automatique), et reste tant qu'il ne l'est pas.
#[test]
fn origine_du_dns_oubliee_une_fois_remise() {
    let s = FauxSysteme::new();
    let lire =
        || s.reg_lire(Ruche::Machine, r"SOFTWARE\Mindset\Nevermind\Aide\Dns", "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0");
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"dns.regler","p":{"Index":12,"Serveurs":["1.1.1.1","1.0.0.1"]}}"#);
    assert_eq!(r["r"], "ok", "{r}");
    assert_eq!(lire(), Some(ValeurLue::Texte(String::new())), "origine (automatique) gardée");
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"dns.regler","p":{"Index":12,"Serveurs":["8.8.8.8","8.8.4.4"]}}"#);
    assert_eq!(r["r"], "ok", "{r}");
    assert!(lire().is_some(), "pas remis comme avant : l'origine reste");
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"dns.regler","p":{"Index":12,"Serveurs":[]}}"#);
    assert_eq!(r["r"], "ok", "{r}");
    assert_eq!(lire(), None, "remis comme avant : l'origine est oubliée");
}

/// Audit du 28/11 : l'Aide ne ferme plus un programme lancé en administrateur (tout programme du compte peut faire
/// parler Mindset.exe, sans la fenêtre « Voulez-vous autoriser » de Windows)
#[test]
fn pas_de_fermeture_d_un_programme_lance_en_administrateur() {
    let mut s = FauxSysteme::new();
    s.processus.retain(|x| x.pid != 800 && x.pid != 804);
    s.processus.push(FauxProcessus { eleve: 1, ..p(806, r"C:\Jeux\outil.exe", ELODIE) });
    s.processus.push(p(807, r"C:\Jeux\outil.exe", ELODIE));
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"processus.fermer","p":{"Nom":"outil"}}"#);
    assert_eq!(r["r"], 1, "{r}");
    assert_eq!(s.etat().fermes, vec![807]);
}

/// Audit du 28/11 : « Passer le réseau en Public » se fait par l'Aide (il demande les droits administrateur), seulement
/// sur une carte qui existe ; une demande refusée ne touche à rien
#[test]
fn reseau_public_par_l_aide() {
    let s = FauxSysteme::new();
    let r = demander(&s, NEVERMIND as u32, r#"{"a":"reseau.public","p":{"Index":12}}"#);
    assert_eq!(r["r"], "ok", "{r}");
    assert_eq!(s.etat().appels, vec!["public carte 12".to_string()]);
    for p in [r#"{"Index":99}"#, r#"{"Index":"12"}"#, r#"{"Index":0}"#, "{}"] {
        let s = FauxSysteme::new();
        let r = demander(&s, NEVERMIND as u32, &format!(r#"{{"a":"reseau.public","p":{p}}}"#));
        assert!(demandes::est_un_refus(r["e"].as_str().unwrap_or_default()), "{p} : {r}");
        assert!(s.etat().appels.is_empty(), "{p}");
    }
}
