//! Audit du 06/12 : parametres.json pris par un autre programme au démarrage (un antivirus, une sauvegarde dans le
//! cloud), sans copie de secours lisible : il était marqué « bloqué » et jamais relu, chaque préférence était refusée
//! jusqu'à la fermeture de Nevermind. Maintenant il est relu avant d'écrire : lu, la préférence s'ajoute aux
//! anciennes ; toujours pris, il n'est jamais écrasé.

#![cfg(windows)]

use nevermind_noyau::{Contexte, dossier_essai};
use serde_json::json;
use std::os::windows::fs::OpenOptionsExt;

#[test]
fn parametres_pris_au_demarrage_puis_relache_garde_les_anciens_reglages() {
    let d = dossier_essai("reglages-pris");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("parametres.json");
    let avant = r#"{"Theme":"sombre","Volume":40}"#;
    std::fs::write(&f, avant).unwrap();
    let ctx = Contexte::nouveau(d.join("appli"), d.clone(), false, true);
    // Le fichier tenu sans partage par « un autre programme » pendant la lecture
    let tenu = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
    assert_eq!(ctx.reglage("Theme"), None, "le fichier pris a pu être lu");
    // Toujours pris : rien n'est écrasé
    assert!(ctx.ecrire_reglage("Langue", json!("fr"), true).is_err());
    drop(tenu);
    assert_eq!(std::fs::read_to_string(&f).unwrap(), avant, "parametres.json pris a été écrasé");
    // Relâché : la préférence suivante est gardée, avec les anciennes
    assert_eq!(ctx.ecrire_reglage("Langue", json!("fr"), true), Ok(()));
    let lu: serde_json::Value =
        serde_json::from_str(std::fs::read_to_string(&f).unwrap().trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(lu["Theme"], json!("sombre"));
    assert_eq!(lu["Volume"], json!(40));
    assert_eq!(lu["Langue"], json!("fr"));
    assert_eq!(ctx.reglage("Volume"), Some(json!(40)));
    let _ = std::fs::remove_dir_all(&d);
}
