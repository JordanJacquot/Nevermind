//! Tout ce que l'Aide demande à Windows, derrière un trait : l'exe livré n'a qu'une seule façon de faire, les vrais
//! appels de Windows (module `windows`) ; seuls les tests de `cargo test` le remplacent par un faux PC.

use aide_regles::demandes::{Carte, Demarrage, Pc};
use aide_regles::fermeture::Fiche;
use aide_regles::registre::Ruche;
use serde_json::Value;
use std::net::IpAddr;
use std::sync::Arc;

/// Une valeur lue dans le registre
#[derive(Clone, Debug, PartialEq)]
pub enum ValeurLue {
    Texte(String),
    TexteEtendu(String),
    Binaire(Vec<u8>),
    DWord(u32),
    QWord(u64),
    Multi(Vec<String>),
    /// Un autre type (son numéro), et ses octets
    Autre(u32, Vec<u8>),
}

/// Qui fait tourner l'Aide
#[derive(Clone, Debug)]
pub struct Identite {
    /// SID du compte (S-1-5-18 en SYSTEM)
    pub compte: String,
    /// Avec les droits administrateur
    pub admin: bool,
    /// Numéro du processus
    pub pid: u32,
}

/// Un fichier ou un dossier trouvé en parcourant un dossier
#[derive(Clone, Debug)]
pub struct Entree {
    pub chemin: String,
    pub dossier: bool,
    /// Lien (jonction, lien symbolique) : jamais suivi
    pub lien: bool,
    pub lecture_seule: bool,
    pub taille: u64,
    /// Dernière écriture, en ticks UTC de .NET
    pub ecrit: i64,
}

/// Pourquoi un fichier n'a pas été effacé
#[derive(Clone, Debug)]
pub enum ErreurEffacement {
    /// Accès refusé
    Refuse,
    /// Fichier utilisé par un programme (ou autre erreur d'entrée-sortie)
    Utilise,
}

/// Un processus en cours
#[derive(Clone, Debug)]
pub struct ProcessusVu {
    pub pid: i64,
    /// Nom du programme (« chrome.exe »)
    pub nom: String,
}

/// Un processus tenu par une poignée, gardée de la lecture de sa fiche jusqu'à sa fermeture (audit du 08/11, M6) : tant
/// qu'elle est ouverte, Windows ne peut pas redonner son numéro à un autre processus. Tout est lu, et il est fermé, par
/// cette même poignée, jamais rouvert par son numéro (comme la page RAM, nevermind-memoire `garder`, `verifier`,
/// `terminer`).
pub trait ProcessusTenu {
    /// Ce que Windows dit de lui (chemin, session, compte, protection, droits administrateur)
    fn fiche(&self) -> Fiche;
    /// Son heure de démarrage (FILETIME), `None` si illisible
    fn debut(&self) -> Option<i64>;
    /// Il tourne encore
    fn actif(&self) -> bool;
    /// Son chemin complet, relu maintenant (vide si illisible)
    fn chemin(&self) -> String;
    /// Le ferme (comme Process.Kill de .NET : code de sortie -1) ; vrai si Windows l'a fait
    fn terminer(&self) -> bool;
}

/// Une tâche planifiée
#[derive(Clone, Debug)]
pub struct TacheVue {
    pub nom: String,
    /// Son dossier, « \ » final compris (« \Mindset\ », « \ »)
    pub dossier: String,
    pub desactivee: bool,
    pub compte: String,
    pub groupe: String,
    /// Programme et arguments de chaque action (vides pour une action qui ne lance pas de programme)
    pub actions: Vec<(String, String)>,
}

/// Ce que dit PresentMon, ligne par ligne (comme `OutputDataReceived` et `ErrorDataReceived` de .NET)
#[derive(Clone, Debug, PartialEq)]
pub enum SortiePm {
    /// Une ligne de sa sortie normale (les colonnes, puis une ligne par image)
    Ligne(String),
    /// Une ligne de sa sortie d'erreur
    Erreur(String),
    /// PresentMon s'est arrêté
    Fin,
}

/// Où arrive ce que dit PresentMon (appelé depuis n'importe quel fil)
pub type RappelPm = Arc<dyn Fn(SortiePm) + Send + Sync>;

/// Un PresentMon lancé
pub trait Lance: Send {
    /// L'arrête (s'il tourne encore)
    fn arreter(&mut self);
}

/// Un événement de la trace réseau de Windows (fournisseur « Kernel-Network »)
pub struct EvenementReseau<'a> {
    /// Son numéro (10 : TCP envoyé, 11 : TCP reçu, 42 : UDP envoyé... ; voir mesures::flux)
    pub id: u16,
    /// Sa date, en heure système (FILETIME, 100 ns depuis 1601) : Windows la convertit pour le lecteur en temps réel.
    /// JAMAIS un compteur QPC (bug du 15/10 : des âges de -13 milliards de ms).
    pub date: i64,
    /// Ses données (`None` : aucune)
    pub donnees: Option<&'a [u8]>,
}

/// Où arrivent les événements de la trace (depuis le fil de la trace)
pub type RappelTrace = Arc<dyn Fn(&EvenementReseau) + Send + Sync>;

/// Pourquoi Windows refuse de démarrer la trace : l'appel qui a échoué et son code d'erreur
#[derive(Clone, Debug, PartialEq)]
pub enum RefusTrace {
    /// StartTrace (après un second essai si une session restée ouverte a été fermée)
    Session(u32),
    /// EnableTraceEx2
    Fournisseur(u32),
    /// OpenTrace
    Lecture(u32),
}

/// Une trace réseau en cours
pub trait Trace: Send {
    /// Elle reçoit encore les événements
    fn tourne(&self) -> bool;
    /// Ferme la session de Windows et attend la fin de la lecture (2 s au plus)
    fn arreter(&mut self);
}

/// Une connexion TCP de la table de Windows (`MIB_TCPROW_OWNER_PID`, `MIB_TCP6ROW_OWNER_PID`), telle quelle
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LigneTcp {
    pub v6: bool,
    /// État (2 : en écoute, 5 : établie)
    pub etat: u32,
    /// Adresses (les 4 premiers octets en IPv4), dans l'ordre du réseau
    pub adresse_locale: [u8; 16],
    pub adresse_distante: [u8; 16],
    /// Ports tels que Windows les range (octets du réseau dans un entier : voir mesures::tcp::port)
    pub port_local: u32,
    pub port_distant: u32,
    /// Zones IPv6 (0 en IPv4)
    pub zone_locale: u32,
    pub zone_distante: u32,
    pub pid: u32,
}

/// Les appels à Windows dont l'Aide se sert pour faire les demandes (après leur vérification)
pub trait Systeme: Pc + Send + Sync + 'static {
    // --- Qui, où, quand
    fn identite(&self) -> Identite;
    /// Le dossier de NevermindAide.exe (celui de cette copie de Nevermind)
    fn racine(&self) -> String;
    /// L'heure locale, « 2026-10-26T12:00:00 » (`Get-Date -Format s`)
    fn heure_locale(&self) -> String;
    /// Maintenant, en ticks UTC de .NET
    fn ticks_utc(&self) -> i64;
    /// Une heure UTC en heure locale (ticks de .NET), selon les règles d'heure d'été de cette date
    fn ticks_local(&self, utc: i64) -> i64;

    // --- Registre
    fn reg_lire(&self, ruche: Ruche, cle: &str, nom: &str) -> Option<ValeurLue>;
    fn reg_ecrire(&self, ruche: Ruche, cle: &str, nom: &str, valeur: &ValeurLue) -> Result<(), String>;
    /// Efface la valeur (rien à faire si la clé ou la valeur n'existent pas)
    fn reg_effacer(&self, ruche: Ruche, cle: &str, nom: &str) -> Result<(), String>;
    /// Efface la clé et tout ce qu'elle contient
    fn reg_effacer_arbre(&self, ruche: Ruche, cle: &str) -> Result<(), String>;

    // --- Réglages
    fn service_regler(&self, nom: &str, demarrage: Demarrage, lancer: bool, arreter: bool) -> Result<(), String>;
    /// Met ces serveurs DNS sur la carte (aucun : ceux de la box, par DHCP)
    fn dns_appliquer(&self, carte: &Carte, serveurs: &[String]) -> Result<(), String>;
    fn dns_vider_cache(&self);
    /// Relance la carte réseau de ce numéro (éteinte puis rallumée, comme Restart-NetAdapter), et attend que Windows
    /// l'ait fait
    fn carte_relancer(&self, index: i32) -> Result<(), String>;
    /// Passe le réseau de la carte de ce numéro en « Public » (comme Set-NetConnectionProfile)
    fn reseau_public(&self, index: i32) -> Result<(), String>;
    /// Les noms de toutes les règles du pare-feu
    fn pare_feu_regles(&self) -> Result<Vec<String>, String>;
    fn pare_feu_ajouter(&self, nom: &str, programme: &str, service: Option<&str>, entrant: bool) -> Result<(), String>;
    /// Retire toutes les règles de ce nom exact
    fn pare_feu_retirer(&self, nom: &str) -> Result<(), String>;
    fn pare_feu_renommer(&self, ancien: &str, nouveau: &str) -> Result<(), String>;
    /// Rallume le pare-feu pour les trois profils
    fn pare_feu_activer(&self) -> Result<(), String>;
    fn point_restauration(&self, description: &str) -> Result<(), String>;
    /// Retire cet élément des exclusions de l'antivirus de Windows (chemin, programme ou extension ; erreurs ignorées)
    fn retirer_exclusion(&self, element: &str);
    /// Passe ce profil Wi-Fi en connexion manuelle (erreurs ignorées)
    fn wifi_manuel(&self, profil: &str);
    /// Coupe SMB1 sur le serveur, et sur le client si demandé (erreurs ignorées)
    fn smb1_couper(&self, client: bool);

    // --- Lectures réservées aux administrateurs
    /// Secure Boot, puce TPM, santé des disques
    fn lecture_pc(&self) -> Value;
    /// Antivirus de Windows : nombre d'exclusions, menaces, détections
    fn lecture_securite(&self) -> Value;
    /// Toutes les tâches planifiées (cachées comprises)
    fn taches(&self) -> Vec<TacheVue>;
    /// Un nom de compte en SID, `None` si inconnu
    fn traduire_compte(&self, nom: &str) -> Option<String>;
    /// L'emplacement des programmes en cours (numéro, chemin)
    fn chemins_processus(&self) -> Vec<(i64, String)>;

    // --- Fichiers (nettoyage)
    /// Ce que contient le dossier (sans suivre les liens)
    fn entrees(&self, dossier: &str) -> Vec<Entree>;
    fn dossier_existe(&self, dossier: &str) -> bool;
    fn effacer_fichier(&self, chemin: &str, lecture_seule: bool) -> Result<(), ErreurEffacement>;
    /// Efface le dossier s'il est vide
    fn effacer_dossier_vide(&self, dossier: &str);

    // --- Processus
    fn processus(&self) -> Vec<ProcessusVu>;
    /// Le chemin complet du programme du processus (vide si illisible)
    fn chemin_processus(&self, pid: i64) -> String;
    /// Ce que Windows dit d'un processus (`Read-AideFiche` ; `chemin` : à défaut de le lire)
    fn fiche(&self, pid: i64, chemin: &str) -> Fiche;
    /// Le compte (SID) d'un processus, vide si Windows ne le dit pas
    fn compte_processus(&self, pid: i64) -> String;
    /// Ouvre le processus pour le lire puis peut-être le fermer, et garde sa poignée ; `None` s'il ne s'ouvre pas
    fn tenir_processus(&self, pid: i64) -> Option<Box<dyn ProcessusTenu + '_>>;

    // --- Mesures continues (étape 1b)
    /// Nomme les sessions de mesure de cette Aide (FPS, réseau), au démarrage : des noms propres à son compte et à sa
    /// copie (`canal::nom_session_fps`, `canal::nom_session_reseau`), pour que deux Aides ne se coupent jamais
    fn nommer_sessions(&self, fps: &str, reseau: &str);
    /// Les noms des sessions de mesure (FPS, réseau) ; les noms communs tant qu'elles n'ont pas été nommées
    fn sessions(&self) -> (String, String);
    /// Ferme les sessions de mesure de cette Aide restées ouvertes (Aide d'avant tuée ou plantée), au démarrage : la
    /// trace réseau, et la session des FPS que PresentMon tué laisse dans Windows
    fn fermer_sessions_restees(&self);
    /// PresentMon du dossier de Nevermind, seulement s'il est bien signé par Intel (`Get-AidePresentMon`) : son
    /// chemin, ou le message d'erreur
    fn presentmon(&self) -> Result<String, String>;
    /// Lance PresentMon avec ces arguments, sans fenêtre ; ses lignes arrivent dans `rappel`, puis `SortiePm::Fin`
    fn lancer_presentmon(&self, chemin: &str, arguments: &str, rappel: RappelPm) -> Result<Box<dyn Lance>, String>;
    /// Ferme la session de mesure des FPS que PresentMon arrêté de force laisse ouverte dans Windows (3 s au plus)
    fn fermer_session_presentmon(&self, chemin: &str);
    /// Démarre la trace réseau (la session réseau de cette Aide) : la trace, ou la raison du refus de Windows
    fn demarrer_trace(&self, rappel: RappelTrace) -> Result<Box<dyn Trace>, RefusTrace>;
    /// Les adresses de ce PC (toutes les cartes, bouclage compris)
    fn adresses_locales(&self) -> Vec<IpAddr>;
    /// Maintenant, en heure système (FILETIME, 100 ns depuis 1601) : l'horloge des événements de la trace
    fn filetime(&self) -> i64;
    /// La table des connexions TCP de Windows (`None` si Windows ne la donne pas)
    fn table_tcp(&self, v6: bool) -> Option<Vec<LigneTcp>>;
    /// Demande à Windows de compter les octets de cette connexion : vrai s'il accepte (administrateur seulement)
    fn tcp_compter(&self, l: &LigneTcp) -> bool;
    /// Octets envoyés et reçus de cette connexion depuis que Windows les compte (`None` si illisibles)
    fn tcp_octets(&self, l: &LigneTcp) -> Option<(u64, u64)>;
}

/// Une connexion au canal de l'Aide
pub trait Connexion: Send {
    /// Le processus qui s'est connecté (0 si inconnu)
    fn client(&self) -> u32;
    /// Lit ce qui arrive dans `tampon`, en attendant au plus `ms` millisecondes : `Ok(None)` si rien n'est arrivé à
    /// temps, `Ok(Some(0))` si le client a coupé
    fn lire(&mut self, tampon: &mut [u8], ms: u32) -> Result<Option<usize>, String>;
    /// Écrit tout, et attend que le client l'ait lu
    fn ecrire(&mut self, octets: &[u8]) -> Result<(), String>;
}

/// Le canal en attente d'une connexion
pub trait Ecoute: Send {
    type C: Connexion + 'static;
    /// Attend une connexion au plus `ms` millisecondes : `Ok(true)` si un client s'est connecté
    fn attendre(&mut self, ms: u32) -> Result<bool, String>;
    /// Le canal connecté, qui devient la connexion de ce client
    fn connexion(self) -> Self::C;
}

/// Pourquoi un exemplaire du canal n'a pas été créé
#[derive(Debug)]
pub enum ErreurCanal {
    /// Le canal a été pris par un autre programme (propriétaire inattendu) : l'Aide s'arrête
    Repris(String),
    /// Toutes les connexions sont prises, ou autre erreur passagère
    Indisponible(String),
}

/// Le verrou « une seule Aide à la fois » (lot K)
pub enum Verrouillage {
    /// Le verrou est pris, gardé tant que `garde` vit. `remarque` : à noter au journal (le nom public était déjà pris par
    /// un autre programme, l'Aide continue avec son verrou protégé)
    Pris { garde: Box<dyn Send>, remarque: Option<String> },
    /// Une autre Aide tient déjà le verrou (ou, sans droits administrateur, un autre programme a pris son nom) : l'Aide
    /// s'arrête, et dit pourquoi au journal
    Occupe(String),
}

/// Une entrée « Autoriser » des droits d'un dossier
#[derive(Clone, Debug)]
pub struct DroitLu {
    /// SID du compte ou du groupe (« S-1-5-32-545 »)
    pub sid: String,
    pub masque: u32,
    /// Seulement transmise à ce que le dossier contiendra (INHERIT_ONLY_ACE) : ne compte pas pour lui
    pub herite_seulement: bool,
}

/// Les droits d'un dossier, tels que Windows les donne
#[derive(Clone, Debug)]
pub struct DroitsDossier {
    /// SID du propriétaire (il peut toujours changer les droits)
    pub proprietaire: String,
    /// Les entrées « Autoriser » ; `None` : aucune liste, tout le monde a tous les droits
    pub autorisations: Option<Vec<DroitLu>>,
}

/// Ce dont le démarrage et l'écoute de l'Aide ont besoin, en plus des demandes
pub trait Hote: Systeme {
    /// Les droits de ce dossier (`Err` : illisibles)
    fn droits_dossier(&self, dossier: &str) -> Result<DroitsDossier, String>;
    type E: Ecoute;
    /// Prend le verrou « une seule Aide à la fois » de ce nom (`Global\Nevermind-Aide-<sid>-<suffixe>`, voir
    /// `aide_regles::canal::nom_verrou`) : voir [`Verrouillage`]
    fn verrou(&self, nom: &str) -> Verrouillage;
    /// Prépare le dossier aide-temp (réservé au système et aux administrateurs quand l'Aide en a les droits)
    fn preparer_aide_temp(&self, dossier: &str, admin: bool) -> Result<(), String>;
    /// Un exemplaire du canal `nom`, avec les droits `sddl`. `premier` : le tout premier (refusé par Windows si un autre
    /// programme a déjà un canal de ce nom). `proprietaire` : le propriétaire attendu des exemplaires suivants.
    fn canal(&self, nom: &str, sddl: &str, premier: bool, proprietaire: Option<&str>) -> Result<Self::E, ErreurCanal>;
}
