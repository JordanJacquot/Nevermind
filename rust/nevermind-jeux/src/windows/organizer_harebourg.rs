//! L'aide « Comte Harebourg » par-dessus le jeu, en deux fenêtres qui ne prennent jamais le focus :
//! - les repères (la case du perso, les monstres, « TAPE ICI »), que la souris traverse : les clics vont au jeu ;
//! - le panneau de la confusion, aux mêmes mots que le jeu, qu'on glisse par son titre.
//!
//! Elles ne sont redessinées que si quelque chose change : rien ne tourne par-dessus le jeu.

use super::barre::{Surface, bmp, zone_travail};
use super::dessin::{self, Couleur, Mise, Peinture, Police, Toile};
use super::{Etat, Theme, hwnd};
use crate::organizer::harebourg::{Affichage, Bouton, nom_confusion};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    LoadCursorW, MA_NOACTIVATE, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetCursor, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

type Boite = (f32, f32, f32, f32);

/// La largeur du panneau (avant l'échelle de l'écran).
const LARGEUR: f32 = 268.0;
const TITRE_H: f32 = 30.0;

pub struct Aide {
    theme: Theme,
    reperes: isize,
    panneau: isize,
    surface_r: Surface,
    surface_p: Surface,
    toile_r: Toile,
    toile_p: Toile,
    montre: Option<Affichage>,
    boutons: Vec<(Boite, Bouton)>,
    survol: Option<Bouton>,
    appui: Option<Bouton>,
    glisse: Option<(POINT, POINT)>,
    place: Option<(f64, f64)>,
    echelle: f32,
}

impl Aide {
    pub fn nouvelle(theme: Theme, place: Option<(f64, f64)>) -> Self {
        Aide {
            theme,
            reperes: 0,
            panneau: 0,
            surface_r: Surface::default(),
            surface_p: Surface::default(),
            toile_r: Toile::nouvelle(1, 1),
            toile_p: Toile::nouvelle(1, 1),
            montre: None,
            boutons: Vec::new(),
            survol: None,
            appui: None,
            glisse: None,
            place,
            echelle: 1.0,
        }
    }

    fn creer(&mut self) {
        if self.panneau != 0 {
            return;
        }
        unsafe {
            let Ok(inst) = GetModuleHandleW(PCWSTR::null()) else { return };
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc_aide),
                hInstance: inst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: w!("NevermindOrganizerHarebourg"),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let fenetre = |plus: WINDOW_EX_STYLE| {
                CreateWindowExW(
                    style | plus,
                    w!("NevermindOrganizerHarebourg"),
                    w!("Nevermind Comte Harebourg"),
                    WS_POPUP,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None,
                    Some(inst.into()),
                    None,
                )
                .map(|h| h.0 as isize)
                .unwrap_or(0)
            };
            // (WS_EX_TRANSPARENT : la souris traverse les repères, le jeu reçoit les clics)
            self.reperes = fenetre(WS_EX_TRANSPARENT);
            self.panneau = fenetre(WINDOW_EX_STYLE(0));
            if self.panneau != 0 {
                self.echelle = GetDpiForWindow(hwnd(self.panneau)).max(96) as f32 / 96.0;
            }
        }
    }

    /// Montre l'aide pour le perso devant (`None` : cachée).
    pub fn montrer(&mut self, a: Option<Affichage>) {
        // (la souris est partie du panneau : plus de bouton allumé)
        if self.survol.is_some() && !self.survolee() {
            self.survoler(None);
        }
        if a == self.montre {
            return;
        }
        // (le panneau reste en place pendant qu'on le glisse)
        if a.is_none() && self.glisse.is_some() {
            return;
        }
        let avant = self.montre.take();
        self.montre = a;
        let Some(a) = self.montre.clone() else {
            self.survol = None;
            self.appui = None;
            for h in [self.reperes, self.panneau] {
                if h != 0 {
                    unsafe {
                        let _ = ShowWindow(hwnd(h), SW_HIDE);
                    }
                }
            }
            return;
        };
        self.creer();
        if self.panneau == 0 || self.reperes == 0 {
            return;
        }
        self.peindre_reperes(&a);
        self.peindre_panneau();
        let place = if avant.is_none() { Some(self.place_panneau(&a)) } else { None };
        self.surface_p.poser(self.panneau, &self.toile_p, place);
        for h in [self.reperes, self.panneau] {
            unsafe {
                let _ = ShowWindow(hwnd(h), SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    hwnd(h),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    /// La place du panneau : celle choisie si elle est encore à l'écran, sinon à droite de la fenêtre du jeu.
    fn place_panneau(&self, a: &Affichage) -> (i32, i32) {
        let s = self.echelle;
        if let Some((x, y)) = self.place
            && super::barre::sur_un_ecran(x / f64::from(s), y / f64::from(s))
        {
            return (x as i32, y as i32);
        }
        let c = a.cadre;
        let bas = zone_travail().bottom - self.toile_p.h;
        (c.x + c.l - self.toile_p.l - (110.0 * s) as i32, (c.y + (170.0 * s) as i32).min(bas))
    }

    // ------------------------------------------------------------------ les repères

    fn peindre_reperes(&mut self, a: &Affichage) {
        let d = a.cadre.demi_case();
        // (la fenêtre ne couvre que les repères, pas tout le jeu)
        let mut points = Vec::new();
        points.extend(a.perso.map(|c| a.cadre.point(c)));
        for v in &a.visees {
            points.push(a.cadre.point(v.monstre));
            points.extend(v.taper.map(|c| a.cadre.point(c)));
        }
        let (mx, haut, bas) = (d * 2.0 + 60.0, d + 46.0, d + 10.0);
        let borne = |v: f32, m: i32| (v.max(0.0) as i32).min(m);
        let x0 = borne(points.iter().map(|p| p.0).fold(f32::MAX, f32::min) - mx, a.cadre.l);
        let y0 = borne(points.iter().map(|p| p.1).fold(f32::MAX, f32::min) - haut, a.cadre.h);
        let x1 = borne(points.iter().map(|p| p.0).fold(0.0, f32::max) + mx, a.cadre.l);
        let y1 = borne(points.iter().map(|p| p.1).fold(0.0, f32::max) + bas, a.cadre.h);
        let mut t = if points.is_empty() { Toile::nouvelle(1, 1) } else { Toile::nouvelle(x1 - x0, y1 - y0) };
        let place = |c| {
            let (x, y) = a.cadre.point(c);
            (x - x0 as f32, y - y0 as f32)
        };
        let vert = Couleur::hex("#22D37A");
        let orange = Couleur::hex("#FFB020");
        let rouge = Couleur::hex("#FF4D4D");
        let unie = Peinture::Unie;
        let ombre = unie(Couleur::hex("#B0000000"));
        let e = (d * 0.13).max(2.0);
        // Les traits d'abord (sous les cases)
        for v in &a.visees {
            if let Some(tp) = v.taper {
                let (m, p) = (place(v.monstre), place(tp));
                if a.quarts != 0 {
                    t.segment(m, p, e + 2.0, &ombre);
                    t.segment(m, p, e, &unie(orange.opacite(0.85)));
                }
            }
        }
        if let Some(c) = a.perso {
            let (x, y) = place(c);
            t.losange(x, y, d, None, &unie(vert.opacite(0.22)));
            t.losange(x, y, d + 1.5, Some(e + 2.0), &ombre);
            t.losange(x, y, d, Some(e), &unie(vert));
            self.etiquette(&mut t, &a.nom, x, y - d, vert);
        }
        for (i, v) in a.visees.iter().enumerate() {
            let n = i + 1;
            let (x, y) = place(v.monstre);
            t.losange(x, y, d + 1.5, Some(e + 2.0), &ombre);
            t.losange(x, y, d, Some(e), &unie(orange));
            self.etiquette(&mut t, &format!("Monstre {n}"), x, y - d, orange);
        }
        // « TAPE ICI » par-dessus tout le reste
        for (i, v) in a.visees.iter().enumerate() {
            let Some(c) = v.taper else { continue };
            let ok = a.cadre.sur_la_carte(c);
            let couleur = if ok { self.theme.p } else { rouge };
            let (x, y) = place(c);
            t.losange(x, y, d, None, &unie(couleur.opacite(0.38)));
            t.losange(x, y, d + 1.5, Some(e + 3.0), &ombre);
            t.losange(x, y, d, Some(e + 1.0), &unie(couleur));
            t.disque(x, y, d * 0.24 + 1.5, &ombre);
            t.disque(x, y, d * 0.24, &unie(Couleur::hex("#FFFFFF")));
            let texte = match (ok, a.visees.len()) {
                (false, _) => format!("{} : hors de la carte", i + 1),
                (true, 1) => "TAPE ICI".to_string(),
                (true, _) => format!("TAPE ICI pour {}", i + 1),
            };
            self.etiquette(&mut t, &texte, x, y - d, couleur);
        }
        self.surface_r.poser(self.reperes, &t, Some((a.cadre.x + x0, a.cadre.y + y0)));
        self.toile_r = t;
    }

    /// Une étiquette centrée au-dessus d'une case (`y` : le haut de la case), gardée dans l'image.
    fn etiquette(&self, t: &mut Toile, texte: &str, x: f32, y: f32, c: Couleur) {
        let s = self.echelle;
        let f = self.police(13.0, 700);
        let (l, h) = dessin::mesurer(texte, &f, None);
        let (l, h) = (l as f32 + 16.0 * s, h as f32 + 6.0 * s);
        let bx = (x - l / 2.0).min(t.l as f32 - l).max(0.0);
        let by = (y - h - 4.0 * s).max(0.0);
        let r = self.theme.rayon(8.0, 2.0) * s;
        t.rect_arrondi(bx, by, l, h, r, &Peinture::Unie(Couleur::hex("#E60F0C24")));
        t.contour_arrondi(bx, by, l, h, r, 1.5 * s, &Peinture::Unie(c));
        dessin::ecrire(
            t,
            texte,
            &f,
            Couleur::hex("#FFFFFF"),
            bx as i32,
            by as i32,
            l.ceil() as i32,
            h.ceil() as i32,
            Mise::Centre,
        );
    }

    // ------------------------------------------------------------------ le panneau

    fn police(&self, taille: f32, graisse: i32) -> Police {
        Police { familles: self.theme.police, taille: (taille * self.echelle).round() as i32, graisse }
    }

    fn peindre_panneau(&mut self) {
        let Some(a) = self.montre.clone() else { return };
        let s = self.echelle;
        let p = self.theme.p;
        let (blanc, gris) = (Couleur::hex("#FFFFFF"), Couleur::hex("#A6A1BC"));
        let l = LARGEUR * s;
        let m = 12.0 * s;
        let utile = l - 2.0 * m;
        let consigne = a.consigne();
        let fc = self.police(12.0, 600);
        let hc = dessin::mesurer(&consigne, &fc, Some(utile as i32)).1 as f32;
        // (titre, confusion du moment, deux rangées de trois boutons avec leur nom, la rangée des ajouts, la consigne,
        // la rangée du bas)
        let (bh, ecart) = (36.0 * s, 6.0 * s);
        let h = TITRE_H * s + 26.0 * s + 2.0 * (18.0 * s + bh + ecart) + (30.0 * s + 2.0 * ecart) + hc + 46.0 * s;
        let mut t = Toile::nouvelle(l.ceil() as i32, h.ceil() as i32);
        let r = self.theme.rayon(16.0, 3.0) * s;
        t.rect_arrondi(0.0, 0.0, l, h, r, &Peinture::Vertical(Couleur::hex("#F01A1538"), Couleur::hex("#F00F0C24")));
        t.contour_arrondi(0.0, 0.0, l, h, r, 1.0 * s, &self.theme.plasma(40.0, 0.7));
        let ecrire = |t: &mut Toile, tx: &str, f: &Police, c: Couleur, b: Boite, mise: Mise| {
            dessin::ecrire(t, tx, f, c, b.0 as i32, b.1 as i32, b.2.ceil() as i32, b.3.ceil() as i32, mise);
        };
        // Le titre (la poignée pour glisser le panneau)
        let icones = Police {
            familles: "Segoe Fluent Icons, Segoe MDL2 Assets",
            taille: (12.0 * s).round() as i32,
            graisse: 400,
        };
        ecrire(&mut t, "\u{E76F}", &icones, gris, (m, 4.0 * s, 14.0 * s, TITRE_H * s), Mise::Centre);
        let titre = format!("Harebourg · {}", a.nom);
        let b = (m + 20.0 * s, 4.0 * s, utile - 20.0 * s, TITRE_H * s);
        ecrire(&mut t, &titre, &self.police(13.5, 700), blanc, b, Mise::Ligne);
        let mut y = TITRE_H * s + 4.0 * s;
        let c = if a.quarts == 0 { gris } else { p };
        ecrire(&mut t, nom_confusion(a.quarts), &self.police(13.0, 700), c, (m, y, utile, 20.0 * s), Mise::Ligne);
        y += 24.0 * s;
        let mut boutons: Vec<(Boite, Bouton)> = Vec::new();
        let trois = (utile - 2.0 * ecart) / 3.0;
        for (nom, contre) in [("Confusion horaire", false), ("Confusion contre horaire", true)] {
            ecrire(&mut t, nom, &self.police(11.5, 600), gris, (m, y, utile, 16.0 * s), Mise::Ligne);
            y += 18.0 * s;
            for n in 1..=3u8 {
                let b = (m + f32::from(n - 1) * (trois + ecart), y, trois, bh);
                let (z, q) = if contre { (Bouton::Contre(n), 4 - n) } else { (Bouton::Horaire(n), n) };
                self.fond_bouton(&mut t, b, z, a.quarts == q);
                // (les deux écritures du jeu : en Pi/2 et en Pi/4)
                let haut = (b.0, b.1 + 3.0 * s, b.2, 17.0 * s);
                let bas = (b.0, b.1 + 18.0 * s, b.2, 15.0 * s);
                ecrire(&mut t, &format!("{n} Pi/2"), &self.police(12.5, 700), blanc, haut, Mise::Centre);
                ecrire(&mut t, &format!("ou {} Pi/4", 2 * n), &self.police(10.5, 400), gris, bas, Mise::Centre);
                boutons.push((b, z));
            }
            y += bh + ecart;
        }
        y += ecart;
        let mut rangee = |t: &mut Toile, y: f32, l: &[(&str, Bouton, bool)]| {
            let larg = (utile - (l.len() - 1) as f32 * ecart) / l.len() as f32;
            for (i, (tx, z, actif)) in l.iter().enumerate() {
                let b = (m + i as f32 * (larg + ecart), y, larg, 28.0 * s);
                self.fond_bouton(t, b, *z, *actif);
                ecrire(t, tx, &self.police(11.0, 600), blanc, b, Mise::Centre);
                boutons.push((b, *z));
            }
        };
        rangee(
            &mut t,
            y,
            &[
                ("Aucune", Bouton::Aucune, a.quarts == 0),
                ("+1 horaire", Bouton::PlusHoraire, false),
                ("+1 contre", Bouton::PlusContre, false),
            ],
        );
        y += 28.0 * s + ecart + 2.0 * s;
        let calage = if a.libre { "Calé : non" } else { "Calé : oui" };
        rangee(
            &mut t,
            y + hc + 8.0 * s,
            &[("Effacer monstres", Bouton::Effacer, false), (calage, Bouton::Caler, !a.libre)],
        );
        let hors = consigne.starts_with("En rouge");
        let c = if hors { Couleur::hex("#FF8A80") } else { Couleur::hex("#FFD27A") };
        ecrire(&mut t, &consigne, &fc, c, (m, y + 2.0 * s, utile, hc), Mise::Lignes);
        self.boutons = boutons;
        self.toile_p = t;
    }

    fn fond_bouton(&self, t: &mut Toile, b: Boite, z: Bouton, actif: bool) {
        let s = self.echelle;
        let p = self.theme.p;
        let r = self.theme.rayon(9.0, 2.0) * s;
        let survol = self.survol == Some(z);
        let fond = match (actif, survol) {
            (true, _) => p.opacite(0.28),
            (false, true) => Couleur::hex("#2AFFFFFF"),
            _ => Couleur::hex("#14FFFFFF"),
        };
        t.rect_arrondi(b.0, b.1, b.2, b.3, r, &Peinture::Unie(fond));
        let bord = if actif { p } else { Couleur::hex(if survol { "#66FFFFFF" } else { "#26FFFFFF" }) };
        t.contour_arrondi(b.0, b.1, b.2, b.3, r, 1.0 * s, &Peinture::Unie(bord));
    }

    fn sous(&self, x: i32, y: i32) -> Option<Bouton> {
        let (x, y) = (x as f32, y as f32);
        self.boutons.iter().find(|(b, _)| x >= b.0 && x < b.0 + b.2 && y >= b.1 && y < b.1 + b.3).map(|b| b.1)
    }

    fn sur_le_titre(&self, y: i32) -> bool {
        (y as f32) < (TITRE_H + 4.0) * self.echelle
    }

    fn survolee(&self) -> bool {
        let (p, f) = (super::souris_ecran(), place_fenetre(self.panneau));
        self.sous(p.x - f.x, p.y - f.y).is_some()
    }

    fn survoler(&mut self, z: Option<Bouton>) {
        if z != self.survol {
            self.survol = z;
            self.peindre_panneau();
            self.surface_p.poser(self.panneau, &self.toile_p, None);
        }
    }

    pub fn detruire(&mut self) {
        for h in [self.reperes, self.panneau] {
            if h != 0 {
                unsafe {
                    let _ = DestroyWindow(hwnd(h));
                }
            }
        }
        (self.reperes, self.panneau) = (0, 0);
        self.surface_r.liberer();
        self.surface_p.liberer();
        self.montre = None;
    }

    /// Essai : les images des repères et du panneau en BMP.
    pub fn capturer(&self, dossier: &std::path::Path) -> bool {
        self.montre.is_some()
            && bmp(&self.toile_r, &dossier.join("harebourg-reperes.bmp"))
            && bmp(&self.toile_p, &dossier.join("harebourg-panneau.bmp"))
    }

    /// Essai : les fenêtres (repères, panneau).
    pub fn fenetres(&self) -> (isize, isize) {
        (self.reperes, self.panneau)
    }
}

fn place_fenetre(h: isize) -> POINT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd(h), &mut r);
    }
    POINT { x: r.left, y: r.top }
}

fn evenement(e: &mut Etat, h: isize, m: u32, lp: LPARAM) -> Option<LRESULT> {
    let a = &mut e.bureau.aide;
    if h != a.panneau {
        return None;
    }
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
    match m {
        WM_MOUSEMOVE => {
            if let Some((depart, fen)) = a.glisse {
                let p = super::souris_ecran();
                unsafe {
                    let _ = SetWindowPos(
                        hwnd(h),
                        None,
                        fen.x + p.x - depart.x,
                        fen.y + p.y - depart.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            } else {
                let z = a.sous(x, y);
                a.survoler(z);
            }
        }
        WM_LBUTTONDOWN => {
            if a.sur_le_titre(y) {
                a.glisse = Some((super::souris_ecran(), place_fenetre(h)));
                unsafe {
                    SetCapture(hwnd(h));
                }
            } else {
                a.appui = a.sous(x, y);
            }
        }
        WM_LBUTTONUP => {
            if a.glisse.take().is_some() {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let p = place_fenetre(h);
                a.place = Some((f64::from(p.x), f64::from(p.y)));
                let Etat { veille, bureau, .. } = e;
                veille.placer_harebourg(bureau, f64::from(p.x), f64::from(p.y));
                return Some(LRESULT(0));
            }
            let z = a.sous(x, y);
            let appui = a.appui.take();
            if let Some(z) = z.filter(|z| appui == Some(*z)) {
                let Etat { veille, bureau, .. } = e;
                veille.bouton_harebourg(bureau, z);
            }
        }
        WM_SETCURSOR => {
            let (p, f) = (super::souris_ecran(), place_fenetre(h));
            let c = if a.sur_le_titre(p.y - f.y) {
                IDC_SIZEALL
            } else if a.sous(p.x - f.x, p.y - f.y).is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            unsafe {
                SetCursor(LoadCursorW(None, c).ok());
            }
            return Some(LRESULT(1));
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn proc_aide(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // (l'aide ne prend jamais le focus au jeu)
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if matches!(m, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_SETCURSOR)
        && let Some(Some(r)) = super::avec(|e| evenement(e, h.0 as isize, m, lp))
    {
        return r;
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
