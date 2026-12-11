//! Choix de Jordan du 11/12 (audit du 06/12, constat 2) : un jeu marqué « anti-triche » à tort (le 26/11)
//! restait guetté pour toujours, sans rien pour l'enlever. Dans Jeux, Perf. In Game, FPS : chaque jeu guetté a son
//! bouton « Ne plus guetter ce jeu », qui le retire de la veille et de la liste des jeux marqués, pour de bon.
//! Faux Windows, dossier d'essai : rien ne touche le vrai PC.

use nevermind_jeux::BlocJeux;
use nevermind_jeux::systeme::SystemeEssai;
use nevermind_noyau::{Bloc, Contexte, Effet, Effets, dossier_essai};
use serde_json::{Value, json};
use std::sync::Arc;

/// Les blocs de l'onglet FPS de la page Jeux
fn blocs_fps(b: &mut BlocJeux, ctx: &Contexte) -> Vec<Value> {
    let p = b.pages(ctx, "jeux");
    p["jeux"]["onglets"][1]["onglets"][0]["blocs"].as_array().cloned().expect("l'onglet FPS")
}

fn boutons_guetter(blocs: &[Value]) -> Vec<(String, String)> {
    blocs
        .iter()
        .filter(|b| b["bouton"]["texte"] == "Ne plus guetter ce jeu")
        .map(|b| (b["texte"].as_str().unwrap().to_string(), b["bouton"]["id"].as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn ne_plus_guetter_un_jeu_marque_anti_triche() {
    let d = dossier_essai("jeux-guettes");
    let _ = std::fs::remove_dir_all(&d);
    let donnees = d.join("donnees");
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::write(donnees.join("parametres.json"), r#"{"FpsVeille":["monjeu.exe"],"FpsRefus":{"monjeu.exe":1}}"#)
        .unwrap();
    let ctx = Contexte::nouveau(d.join("appli"), donnees, false, true);
    let mut b = BlocJeux::avec(Arc::new(SystemeEssai::default()));

    // Le jeu marqué est montré avec son bouton ; BF6, guetté d'office mais pas installé ici, ne l'est pas
    let blocs = blocs_fps(&mut b, &ctx);
    let boutons = boutons_guetter(&blocs);
    assert_eq!(boutons.len(), 1, "un seul jeu guetté à montrer : {boutons:?}");
    assert_eq!(boutons[0].0, "monjeu");
    assert!(blocs.iter().any(|b| b["type"] == "titre" && b["texte"] == "Jeux à anti-triche"));

    // Le bouton le retire de la veille, de la liste et du compte des refus
    let mut e = Effets::default();
    assert!(b.action(&ctx, &boutons[0].1, &Value::Null, &mut e), "le bouton n'est pas pris");
    assert!(e.0.iter().any(|x| matches!(x, Effet::Annonce(t) if t.contains("n'est plus guetté"))));
    assert!(!ctx.fps_veille_jeux().contains(&"monjeu.exe".to_string()), "monjeu.exe encore guetté");
    assert_eq!(ctx.reglage("FpsVeille"), Some(json!([])));
    assert_eq!(ctx.reglage("FpsRefus"), Some(json!({})));
    assert!(boutons_guetter(&blocs_fps(&mut b, &ctx)).is_empty(), "le jeu est encore montré");

    // Il n'y revient plus de lui-même : ni par la règle des deux refus, ni par un ajout direct
    ctx.refus_anti_triche("MonJeu", 10, &["MonJeu".into()]);
    ctx.refus_anti_triche("MonJeu", 11, &["MonJeu".into()]);
    ctx.ajouter_fps_veille("monjeu");
    assert!(!ctx.fps_veille_jeux().contains(&"monjeu.exe".to_string()), "monjeu.exe guetté de nouveau");
    assert_eq!(ctx.reglage("FpsVeille"), Some(json!([])));

    // Un bouton d'une liste dépassée ne fait rien
    let mut e = Effets::default();
    b.action(&ctx, "fps-oublier:7", &Value::Null, &mut e);
    assert!(!e.0.iter().any(|x| matches!(x, Effet::Annonce(_))));

    // BF6, connu d'office : il peut aussi être oublié
    assert!(ctx.oublier_fps_veille("bf6.exe"));
    assert!(ctx.fps_veille_jeux().is_empty(), "{:?}", ctx.fps_veille_jeux());
    let _ = std::fs::remove_dir_all(&d);
}
