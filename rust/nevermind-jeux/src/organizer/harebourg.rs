//! L'aide « Comte Harebourg » : ses confusions font tourner les sorts autour de la case de celui qui les lance. Jordan
//! marque la case de son perso et celle des monstres, choisit la confusion que le jeu lui affiche, et l'aide montre par
//! dessus le jeu la case où taper. Rien n'est lu dans le jeu et aucun clic n'est fait à sa place.
//!
//! Les calculs et l'état, sans Windows (la fenêtre par-dessus le jeu et le panneau : `windows::organizer_harebourg`).
//!
//! Les cases du jeu sont des losanges deux fois plus larges que hauts. Une case est repérée par deux nombres : `u` (vers
//! le bas à droite) et `v` (vers le bas à gauche). Un quart de tour dans le sens des aiguilles d'une montre y est
//! exactement (u, v) donne (-v, u), quelle que soit la taille de la fenêtre.

/// Les deux touches de l'aide, et celles de départ (pas écrites dans organizer.json tant qu'elles ne changent pas).
pub const PERSO: &str = "HP";
pub const MONSTRE: &str = "HM";
pub const TOUCHES: [(&str, &str); 2] = [(PERSO, "F9"), (MONSTRE, "F10")];

/// Le nombre de monstres marqués au plus (un de plus : le plus ancien s'en va).
pub const MAX_MONSTRES: usize = 4;

/// La demi-hauteur d'une case, en part de la hauteur de la fenêtre du jeu (mesurée sur trois captures de 1920 x 1009 :
/// cases de 86,95 pixels de large, 43,475 de haut).
const DEMI_CASE: f32 = 21.7375 / 1009.0;
/// Le centre d'une case, par rapport au centre de la fenêtre (en demi-hauteurs de case ; mêmes captures).
const ORIGINE: (f32, f32) = (-1.0, 0.37);
/// Les proportions de la fenêtre où cette grille a été mesurée : ailleurs, les repères ne sont pas calés.
const PROPORTION: f32 = 1920.0 / 1009.0;
/// La carte : 14 cases et demie de large, centrée (la case la plus au bord, en demi-hauteurs de case).
const BORD_CARTE: f32 = 27.5;

/// Une case (ou un point, quand les repères ne sont pas calés sur les cases).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub u: f32,
    pub v: f32,
}

/// La fenêtre du jeu : sa place à l'écran et sa taille, sans la barre de titre (en pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cadre {
    pub x: i32,
    pub y: i32,
    pub l: i32,
    pub h: i32,
}

impl Cadre {
    /// La demi-hauteur d'une case, en pixels.
    pub fn demi_case(&self) -> f32 {
        self.h as f32 * DEMI_CASE
    }

    fn origine(&self) -> (f32, f32) {
        let d = self.demi_case();
        (self.l as f32 / 2.0 + ORIGINE.0 * d, self.h as f32 / 2.0 + ORIGINE.1 * d)
    }

    /// La grille est-elle connue pour cette forme de fenêtre ?
    pub fn grille_connue(&self) -> bool {
        self.h > 0 && (self.l as f32 / self.h as f32 - PROPORTION).abs() < 0.03
    }

    /// La case sous un point de l'écran (`None` : hors de la fenêtre du jeu).
    pub fn case(&self, x: i32, y: i32, caler: bool) -> Option<Case> {
        let (px, py) = (x - self.x, y - self.y);
        if px < 0 || py < 0 || px >= self.l || py >= self.h {
            return None;
        }
        let (d, o) = (self.demi_case(), self.origine());
        let (a, b) = ((px as f32 - o.0) / d / 2.0, (py as f32 - o.1) / d);
        let c = Case { u: (b + a) / 2.0, v: (b - a) / 2.0 };
        Some(if caler && self.grille_connue() { Case { u: c.u.round(), v: c.v.round() } } else { c })
    }

    /// Le centre d'une case, en pixels dans la fenêtre du jeu.
    pub fn point(&self, c: Case) -> (f32, f32) {
        let (d, o) = (self.demi_case(), self.origine());
        (o.0 + 2.0 * d * (c.u - c.v), o.1 + d * (c.u + c.v))
    }

    /// La case est-elle sur la carte (et à l'écran) ?
    pub fn sur_la_carte(&self, c: Case) -> bool {
        let (x, y) = self.point(c);
        (x - self.l as f32 / 2.0).abs() <= BORD_CARTE * self.demi_case() && y >= 0.0 && y < self.h as f32
    }
}

/// La case où taper pour que le sort tombe sur `cible`, avec une confusion de `quarts` quarts de tour dans le sens des
/// aiguilles d'une montre : la cible tournée d'autant dans l'autre sens autour du perso.
pub fn taper(perso: Case, cible: Case, quarts: u8) -> Case {
    let (u, v) = (cible.u - perso.u, cible.v - perso.v);
    let (u, v) = match quarts % 4 {
        1 => (v, -u),
        2 => (-u, -v),
        3 => (-v, u),
        _ => (u, v),
    };
    Case { u: perso.u + u, v: perso.v + v }
}

/// La confusion en mots, comme le jeu l'écrit.
pub fn nom_confusion(quarts: u8) -> &'static str {
    match quarts % 4 {
        1 => "Horaire 1 Pi/2 (90°)",
        2 => "Demi-tour 2 Pi/2 (180°)",
        3 => "Contre horaire 1 Pi/2 (90°)",
        _ => "Aucune confusion",
    }
}

/// Un bouton du panneau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bouton {
    /// « Confusion horaire : n Pi/2 »
    Horaire(u8),
    /// « Confusion contre horaire : n Pi/2 »
    Contre(u8),
    Aucune,
    /// Un quart de tour de plus (plusieurs confusions s'ajoutent, un coup au corps à corps aussi).
    PlusHoraire,
    PlusContre,
    /// Plus de monstre marqué (un nouveau combat, une nouvelle salle).
    Effacer,
    /// Les repères se calent sur les cases, ou restent où la souris était.
    Caler,
}

/// Un perso marqué : sa case et sa confusion (gardées pour chaque compte).
#[derive(Debug, Clone, PartialEq)]
struct Repere {
    nom: String,
    case: Option<Case>,
    quarts: u8,
}

/// Ce que l'aide retient (jamais enregistré : un combat à la fois).
#[derive(Debug, Clone, Default)]
pub struct Harebourg {
    persos: Vec<Repere>,
    /// Les monstres, les mêmes pour tous les comptes (même carte, fenêtres de la même taille).
    monstres: Vec<Case>,
}

impl Harebourg {
    fn repere(&mut self, nom: &str) -> &mut Repere {
        let i = self.persos.iter().position(|p| super::meme_nom(&p.nom, nom)).unwrap_or_else(|| {
            self.persos.push(Repere { nom: nom.to_string(), case: None, quarts: 0 });
            self.persos.len() - 1
        });
        &mut self.persos[i]
    }

    pub fn marquer_perso(&mut self, nom: &str, c: Case) {
        self.repere(nom).case = Some(c);
    }

    /// Un monstre marqué ; la même case une deuxième fois : il est enlevé.
    pub fn marquer_monstre(&mut self, c: Case) {
        let meme = |m: &Case| (m.u - c.u).abs() < 0.6 && (m.v - c.v).abs() < 0.6;
        if let Some(i) = self.monstres.iter().position(meme) {
            self.monstres.remove(i);
            return;
        }
        if self.monstres.len() >= MAX_MONSTRES {
            self.monstres.remove(0);
        }
        self.monstres.push(c);
    }

    /// Un bouton du panneau, pour le perso devant (« Caler » est un réglage, pas géré ici).
    pub fn bouton(&mut self, nom: &str, b: Bouton) {
        let r = self.repere(nom);
        match b {
            Bouton::Horaire(n) => r.quarts = n % 4,
            Bouton::Contre(n) => r.quarts = (4 - n % 4) % 4,
            Bouton::Aucune => r.quarts = 0,
            Bouton::PlusHoraire => r.quarts = (r.quarts + 1) % 4,
            Bouton::PlusContre => r.quarts = (r.quarts + 3) % 4,
            Bouton::Effacer => self.monstres.clear(),
            Bouton::Caler => {}
        }
    }

    /// Ce qu'il faut montrer pour le perso devant.
    pub fn affichage(&self, nom: &str, cadre: Cadre, libre: bool, touches: [String; 2]) -> Affichage {
        let r = self.persos.iter().find(|p| super::meme_nom(&p.nom, nom));
        let quarts = r.map(|r| r.quarts).unwrap_or(0);
        let perso = r.and_then(|r| r.case);
        let visees =
            self.monstres.iter().map(|&m| Visee { monstre: m, taper: perso.map(|p| taper(p, m, quarts)) }).collect();
        Affichage { nom: nom.to_string(), cadre, perso, visees, quarts, libre, touches }
    }
}

/// Un monstre marqué et la case où taper (`None` : le perso n'est pas encore marqué).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Visee {
    pub monstre: Case,
    pub taper: Option<Case>,
}

/// Ce que montre l'aide par-dessus le jeu : redessinée seulement quand il change.
#[derive(Debug, Clone, PartialEq)]
pub struct Affichage {
    pub nom: String,
    pub cadre: Cadre,
    pub perso: Option<Case>,
    pub visees: Vec<Visee>,
    pub quarts: u8,
    /// Les repères restent où la souris était (pas calés sur les cases).
    pub libre: bool,
    /// Les touches « ma case » et « un monstre », en mots.
    pub touches: [String; 2],
}

impl Affichage {
    /// La consigne du panneau : ce qu'il reste à faire.
    pub fn consigne(&self) -> String {
        let [p, m] = &self.touches;
        if self.perso.is_none() {
            format!("Souris sur ta case, puis {p}")
        } else if self.visees.is_empty() {
            format!("Souris sur le monstre, puis {m}")
        } else if self.visees.iter().any(|v| v.taper.is_some_and(|t| !self.cadre.sur_la_carte(t))) {
            "En rouge : hors de la carte, bouge d'abord".into()
        } else {
            format!("Si ça bouge : {p} ta case, {m} un monstre")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Cadre = Cadre { x: 0, y: 23, l: 1920, h: 1009 };

    fn c(u: f32, v: f32) -> Case {
        Case { u, v }
    }

    /// Le sort lancé sur `visee` tombe là, avec cette confusion (la règle du combat, à l'endroit).
    fn tombe(perso: Case, visee: Case, quarts: u8) -> Case {
        let (mut u, mut v) = (visee.u - perso.u, visee.v - perso.v);
        for _ in 0..quarts {
            (u, v) = (-v, u);
        }
        Case { u: perso.u + u, v: perso.v + v }
    }

    #[test]
    fn le_sort_tombe_sur_le_monstre() {
        let p = c(3.0, -2.0);
        for q in 0..4 {
            for u in -6..7 {
                for v in -6..7 {
                    let m = c(u as f32, v as f32);
                    assert_eq!(tombe(p, taper(p, m, q), q), m, "{q} quart(s), {m:?}");
                }
            }
        }
    }

    #[test]
    fn horaire_tourne_comme_une_montre_a_l_ecran() {
        // (viser en bas à droite avec 90° horaire : le sort part en bas à gauche, comme l'aiguille de 4 h vers 8 h)
        let o = c(0.0, 0.0);
        let (ox, oy) = C.point(o);
        let (x, y) = C.point(tombe(o, c(3.0, 0.0), 1));
        assert!(x < ox && y > oy);
        // (monstre en bas à gauche : il faut donc taper en bas à droite)
        assert_eq!(taper(o, c(0.0, 3.0), 1), c(3.0, 0.0));
    }

    #[test]
    fn cases_des_captures() {
        // (capture du 12/12 : des croisements de lignes mesurés à x = 24,85 + 43,475 k et y = 13,4 + 21,7375 n de
        // l'écran, k et n de même parité ; les centres des cases sont les autres)
        for (k, n) in [(8, 25), (20, 21), (15, 30), (31, 34)] {
            let (x, y) = (24.85 + 43.475 * k as f32, 13.4 + 21.7375 * n as f32);
            let case = C.case(x as i32, y as i32, true).unwrap();
            let (cx, cy) = C.point(case);
            assert!((cx - x).abs() < 2.5 && (cy + 23.0 - y).abs() < 2.5, "{x} {y} : {cx} {}", cy + 23.0);
            // (n'importe où dans la case : la même)
            for (dx, dy) in [(30, 0), (-30, 0), (0, 14), (0, -14), (18, 8), (-18, -8)] {
                assert_eq!(C.case(x as i32 + dx, y as i32 + dy, true), Some(case));
            }
        }
    }

    #[test]
    fn sans_calage_et_hors_fenetre() {
        assert_eq!(C.case(500, 10, true), None, "la barre de titre");
        assert_eq!(C.case(1920, 500, true), None);
        let p = C.case(700, 500, false).unwrap();
        let (x, y) = C.point(p);
        assert!((x - 700.0).abs() < 0.1 && (y + 23.0 - 500.0).abs() < 0.1);
        // (une fenêtre d'une autre forme : la grille n'est pas connue, le repère reste sous la souris)
        let autre = Cadre { x: 0, y: 0, l: 1280, h: 1000 };
        assert!(!autre.grille_connue());
        let (x, y) = autre.point(autre.case(300, 300, true).unwrap());
        assert!((x - 300.0).abs() < 0.1 && (y - 300.0).abs() < 0.1);
    }

    #[test]
    fn boutons_comme_le_jeu() {
        let mut h = Harebourg::default();
        let q = |h: &Harebourg| h.affichage("Ana", C, false, Default::default()).quarts;
        h.bouton("Ana", Bouton::Horaire(1));
        assert_eq!(q(&h), 1);
        // (contre horaire 3 Pi/2 = horaire 1 Pi/2 ; 2 Pi/2 : le même demi-tour des deux côtés)
        h.bouton("Ana", Bouton::Contre(3));
        assert_eq!(q(&h), 1);
        h.bouton("Ana", Bouton::Contre(2));
        assert_eq!(q(&h), 2);
        h.bouton("Ana", Bouton::PlusContre);
        h.bouton("Ana", Bouton::PlusContre);
        assert_eq!(q(&h), 0);
        h.bouton("Ana", Bouton::PlusContre);
        assert_eq!(q(&h), 3);
        // (chaque compte a la sienne)
        assert_eq!(h.affichage("Bob", C, false, Default::default()).quarts, 0);
    }

    #[test]
    fn monstres_communs_perso_propre() {
        let mut h = Harebourg::default();
        h.marquer_perso("Ana", c(0.0, 0.0));
        h.marquer_monstre(c(2.0, 0.0));
        h.bouton("Ana", Bouton::Horaire(1));
        let a = h.affichage("Ana", C, false, ["F9".into(), "F10".into()]);
        assert_eq!(a.visees, [Visee { monstre: c(2.0, 0.0), taper: Some(c(0.0, -2.0)) }]);
        let b = h.affichage("Bob", C, false, ["F9".into(), "F10".into()]);
        assert_eq!((b.perso, b.visees[0].taper), (None, None));
        assert!(b.consigne().contains("F9"));
        // (la même case encore : le monstre est enlevé ; quatre au plus)
        h.marquer_monstre(c(2.0, 0.0));
        assert!(h.affichage("Ana", C, false, Default::default()).visees.is_empty());
        for i in 0..6 {
            h.marquer_monstre(c(i as f32, 0.0));
        }
        let v = h.affichage("Ana", C, false, Default::default()).visees;
        assert_eq!((v.len(), v[0].monstre), (MAX_MONSTRES, c(2.0, 0.0)));
        h.bouton("Ana", Bouton::Effacer);
        assert!(h.affichage("Ana", C, false, Default::default()).visees.is_empty());
    }

    #[test]
    fn hors_de_la_carte() {
        assert!(C.sur_la_carte(c(0.0, 0.0)));
        // (la case la plus à gauche d'une rangée, puis une de plus)
        assert!(C.sur_la_carte(c(-6.0, 7.0)));
        assert!(!C.sur_la_carte(c(-7.0, 8.0)));
    }
}
