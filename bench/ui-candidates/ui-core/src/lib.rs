//! Prototype U2/U3 indépendant de la pile graphique (banc séparé, UI-D8).
//!
//! - **Arbre retained** à clés stables ; une description (`Desc`) est
//!   réconciliée par clé : un nœud dont la clé survit garde son identité
//!   et son état (focus, défilement).
//! - **Patch fail-closed** : une description invalide (clé dupliquée entre
//!   frères, taille négative ou non finie) est refusée et l'arbre précédent
//!   reste en place ; un patch construit sur une génération périmée est
//!   rejeté.
//! - **Layout** déterministe : rangées et colonnes, tailles fixes, `Fill`
//!   (partage du reste), `Auto` (contenu) ; texte mesuré par une métrique
//!   monospace fixe (le vrai moteur de texte vient avec la pile, U2).
//! - **Événements** : test de frappe sur le nœud le plus profond, focus,
//!   défilement.
//! - **Verify minimal** (U3) : débordement, sortie de conteneur,
//!   chevauchement entre frères ; diagnostics triés, donc déterministes.
//!
//! Aucune dépendance de rendu. Le seul lien hors banc est l'adaptateur
//! [`events`] vers `ravum-lang-ir`, par chemin local. Rien ici n'est adopté
//! par un crate Ravum.

pub mod events;
pub mod hot;
pub mod motion;
pub mod plugin;
pub mod responsive;
pub mod surfaces;
pub mod tokens;
pub mod verify;

use std::collections::{BTreeMap, BTreeSet};

pub const CHAR_W: f32 = 8.0;
pub const LINE_H: f32 = 16.0;
/// Profondeur maximale d'un arbre validé : borne la récursion native.
pub const MAX_UI_DEPTH: usize = 256;
/// Toute longueur, aire de padding/gap, offset et viewport tient sous cette
/// borne. Même avec le nombre maximal de nœuds, les sommes layout restent
/// finies en f32 au lieu de produire `inf`/`NaN`.
pub const MAX_UI_EXTENT: f32 = 1_000_000.0;
/// Facteur d'échelle maximal admis par `style.prop` 22 (UI-D33) : au-delà, un
/// nœud peut sortir de toute découpe et rendre le hit-testing trompeur.
pub const MAX_UI_SCALE: f32 = 16.0;

/// Forme du pointeur demandée par `emit_cursor` (STD-22.3, `0..=15`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Pointer,
    Text,
    Crosshair,
    Move,
    NotAllowed,
    Wait,
    Progress,
    Grab,
    Grabbing,
    Help,
    ResizeHorizontal,
    ResizeVertical,
    ResizeNwse,
    ResizeNesw,
    Zoom,
}

impl Cursor {
    /// `None` pour une forme hors registre : l'appelant refuse au lieu de
    /// retomber silencieusement sur la flèche.
    pub fn from_kind(kind: u32) -> Option<Cursor> {
        Some(match kind {
            0 => Cursor::Default,
            1 => Cursor::Pointer,
            2 => Cursor::Text,
            3 => Cursor::Crosshair,
            4 => Cursor::Move,
            5 => Cursor::NotAllowed,
            6 => Cursor::Wait,
            7 => Cursor::Progress,
            8 => Cursor::Grab,
            9 => Cursor::Grabbing,
            10 => Cursor::Help,
            11 => Cursor::ResizeHorizontal,
            12 => Cursor::ResizeVertical,
            13 => Cursor::ResizeNwse,
            14 => Cursor::ResizeNesw,
            15 => Cursor::Zoom,
            _ => return None,
        })
    }
}

/// Largeur du marqueur de troncature (`style.prop` 19), en pixels logiques :
/// le texte n'est jamais coupé au milieu de l'ellipse.
pub const ELLIPSIS_WIDTH: f32 = 12.0;
pub const ELLIPSIS_INDICATOR: char = '…';

/// A measured text size: finite and inside the bounded extent.
pub fn valid_size((w, h): (f32, f32)) -> bool {
    w.is_finite()
        && h.is_finite()
        && (0.0..=MAX_UI_EXTENT).contains(&w)
        && (0.0..=MAX_UI_EXTENT).contains(&h)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Fixed(f32),
    Fill(f32),
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub dir: Dir,
    pub width: Len,
    pub height: Len,
    pub padding: f32,
    pub gap: f32,
    /// Le contenu peut dépasser et défile (Verify ne signale pas le
    /// débordement dans l'axe principal).
    pub scroll: bool,
    pub focusable: bool,
    /// Décalage après placement (position relative) : la seule façon de
    /// faire se chevaucher deux frères, ce que Verify signale.
    pub offset: (f32, f32),
    /// `emit_cursor` : forme du pointeur au survol de ce nœud (`0..=15`,
    /// STD-22.3). Elle ne touche ni le layout ni la peinture : seule la
    /// fenêtre change de curseur.
    pub cursor: Option<Cursor>,
    /// `style.prop` 14 : ordre de peinture **entre frères seulement** (UI-D33).
    /// Il ne peut pas faire dessiner un enfant par-dessus un oncle : un menu
    /// qui masque un sous-arbre reste au-dessus de lui.
    pub z_index: i32,
    /// `style.prop` 24 : décalage de peinture **et** de test de frappe (UI-D33).
    /// Il ne déplace rien dans le layout, donc aucun frère ne bouge.
    pub translate: (f32, f32),
    /// `style.prop` 22 : échelle `(x, y)` autour du centre du nœud (STD-22.3),
    /// appliquée à la peinture **et** au test de frappe. `(1, 1)` = identité.
    pub scale: (f32, f32),
    /// Registre v2 : apparence peinte. Elle ne change ni la géométrie ni
    /// l'ordre de peinture, donc elle ne peut rendre fausse aucune mesure de
    /// placement ; un champ `None` garde l'apparence par défaut.
    pub look: Look,
}

/// Apparence peinte d'un nœud (registre `ui-events-v2`, UI-D26). Couleurs
/// brutes `0xRRGGBBAA` : les jetons et thèmes restent en U5 (non décidés).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// `style.prop` 7 : fond couvrant la boîte du nœud.
    pub background: Option<u32>,
    /// `style.prop` 8 : couleur du texte.
    pub text_color: Option<u32>,
    /// `style.prop` 6 et 9 : couleur et largeur de la bordure (0 = aucune).
    pub border: Option<(u32, f32)>,
    /// `style.prop` 10 : arrondi, borné à la moitié du plus petit côté.
    pub radius: f32,
    /// `style.prop` 11 : opacité de la boîte et de son texte, `1.0` par défaut.
    pub opacity: f32,
    /// `style.prop` 12 et 13 : ombre portée (décalage, flou), jamais peinte
    /// tant que les deux valent zéro.
    pub shadow: Option<(f32, f32)>,
    /// `style.prop` 16 : alignement des enfants sur l'axe principal.
    pub align_main: Align,
    /// `style.prop` 17 : alignement des enfants sur l'axe croisé.
    pub align_cross: Align,
    /// `style.prop` 18 : alignement du texte dans sa boîte.
    pub text_align: Align,
    /// `style.prop` 19 : un texte qui déborde est tronqué par `…`.
    pub ellipsis: bool,
    /// `style.prop` 20 : un texte qui déborde est replié par mots.
    pub wrap: bool,
    /// `style.prop` 15 : un nœud invisible ne peint rien et ne reçoit aucun
    /// événement, mais **reste** dans le layout (téléportation interdite : il
    /// garde sa place, donc aucun frère ne se déplace).
    pub visible: bool,
}

/// Alignement commun aux trois propriétés du registre v2 : `0` début,
/// `1` centre, `2` fin (bits exacts, comme les booléens du registre).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: None,
            text_color: None,
            border: None,
            radius: 0.0,
            opacity: 1.0,
            shadow: None,
            align_main: Align::Start,
            align_cross: Align::Start,
            text_align: Align::Start,
            ellipsis: false,
            wrap: false,
            visible: true,
        }
    }
}

impl Default for Style {
    fn default() -> Self {
        Style {
            dir: Dir::Column,
            width: Len::Auto,
            height: Len::Auto,
            padding: 0.0,
            gap: 0.0,
            scroll: false,
            focusable: false,
            offset: (0.0, 0.0),
            cursor: None,
            z_index: 0,
            translate: (0.0, 0.0),
            scale: (1.0, 1.0),
            look: Look::default(),
        }
    }
}

impl Look {
    /// Opacité effective: `1.0` quand rien n'est dit.
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Arrondi effectif borné par la boîte réellement peinte.
    pub fn radius(&self, rect: &Rect) -> f32 {
        self.radius.clamp(0.0, rect.w.min(rect.h) / 2.0)
    }
}

/// Description déclarative produite par la vue.
#[derive(Clone, Debug, PartialEq)]
pub struct Desc {
    pub key: u64,
    pub style: Style,
    pub text: Option<String>,
    pub children: Vec<Desc>,
}

impl Desc {
    pub fn new(key: u64, style: Style) -> Desc {
        Desc {
            key,
            style,
            text: None,
            children: Vec::new(),
        }
    }
    pub fn text(key: u64, s: &str) -> Desc {
        Desc {
            key,
            style: Style::default(),
            text: Some(s.to_string()),
            children: Vec::new(),
        }
    }
    pub fn with(mut self, c: Vec<Desc>) -> Desc {
        self.children = c;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    fn inside(&self, o: &Rect) -> bool {
        const E: f32 = 1e-3;
        self.x + E >= o.x
            && self.y + E >= o.y
            && self.x + self.w <= o.x + o.w + E
            && self.y + self.h <= o.y + o.h + E
    }
    fn overlaps(&self, o: &Rect) -> bool {
        const E: f32 = 1e-3;
        self.x + E < o.x + o.w
            && o.x + E < self.x + self.w
            && self.y + E < o.y + o.h
            && o.y + E < self.y + self.h
    }
}

/// Chemin de clés de la racine au nœud : l'identité stable d'un nœud.
pub type Path = Vec<u64>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchError {
    DuplicateKey { parent: Path, key: u64 },
    InvalidSize { path: Path },
    Stale { expected: u64, got: u64 },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeState {
    pub scroll: f32,
    /// Décalage d'animation (U7), appliqué au placement et donc au test de
    /// frappe : la zone cliquable suit ce qui est affiché.
    pub motion: (f32, f32),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    Overflow,
    OutOfContainer,
    Overlap,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Diagnostic {
    pub rule: Rule,
    pub path: Path,
    pub other: Option<Path>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Click { x: f32, y: f32 },
    Scroll { x: f32, y: f32, dy: f32 },
    FocusNext,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub created: usize,
    pub kept: usize,
    pub removed: usize,
}

/// Mesure d'un texte sur une ligne : (largeur, hauteur) en pixels logiques.
/// Fournie par la pile (U2 : Parley) ; par défaut, [`monospace`].
pub type Measure = std::rc::Rc<dyn Fn(&str) -> (f32, f32)>;

/// Mesure de substitution sans moteur de texte : `CHAR_W` × `LINE_H` par
/// caractère, déterministe partout.
pub fn monospace(t: &str) -> (f32, f32) {
    (t.chars().count() as f32 * CHAR_W, LINE_H)
}

pub struct Ui {
    measure: Measure,
    /// Taille de chaque texte distinct de la vue installée, calculée au plus
    /// une fois par vue : rempli par `validate_view_from_events`, lu par la
    /// disposition, jamais vidé par l'installation. Vidé quand la mesure
    /// change (`set_measure`).
    sizes: std::cell::RefCell<BTreeMap<String, (f32, f32)>>,
    /// Textes mesurés par ce renderer depuis la dernière remise à zéro.
    pending_measures: std::cell::Cell<u64>,
    root: Desc,
    generation: u64,
    states: BTreeMap<Path, NodeState>,
    focus: Option<Path>,
    rects: BTreeMap<Path, Rect>,
    paint_order: BTreeMap<Path, usize>,
    clicks: Vec<Path>,
    viewport: (f32, f32),
}

fn validate(d: &Desc, path: &mut Path) -> Result<(), PatchError> {
    validate_at(d, path, 0)
}

fn validate_at(d: &Desc, path: &mut Path, depth: usize) -> Result<(), PatchError> {
    if depth >= MAX_UI_DEPTH {
        return Err(PatchError::InvalidSize { path: path.clone() });
    }
    path.push(d.key);
    let bad = |l: Len| match l {
        Len::Fixed(v) | Len::Fill(v) => !v.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&v),
        Len::Auto => false,
    };
    let s = &d.style;
    if bad(s.width)
        || bad(s.height)
        || !s.padding.is_finite()
        || !(0.0..=MAX_UI_EXTENT).contains(&s.padding)
        || !s.gap.is_finite()
        || !(0.0..=MAX_UI_EXTENT).contains(&s.gap)
        || !s.offset.0.is_finite()
        || s.offset.0.abs() > MAX_UI_EXTENT
        || !s.offset.1.is_finite()
        || s.offset.1.abs() > MAX_UI_EXTENT
    {
        return Err(PatchError::InvalidSize { path: path.clone() });
    }
    let mut seen = BTreeSet::new();
    for c in &d.children {
        if !seen.insert(c.key) {
            return Err(PatchError::DuplicateKey {
                parent: path.clone(),
                key: c.key,
            });
        }
    }
    for c in &d.children {
        validate_at(c, path, depth + 1)?;
    }
    path.pop();
    Ok(())
}

/// Textes distincts de la vue, racine vide comprise (un libellé vide se
/// mesure comme les autres).
fn collect_texts_of(d: &Desc) -> Vec<String> {
    let mut refs = Vec::new();
    collect_texts(d, &mut refs);
    refs.push("");
    let mut out: Vec<String> = Vec::with_capacity(refs.len());
    for text in refs {
        let text = text.to_string();
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// Texte peint d'un nœud : replié par mots dans une largeur fixe, ou tronqué
/// avec `…`. Aucune coupe au milieu d'un caractère : la boucle avance par
/// `char`, donc l'ellipse n'est jamais déformée.
fn fit_text(text: &str, d: &Desc, measure: &Measure) -> String {
    let Len::Fixed(width) = d.style.width else {
        return text.to_string();
    };
    if width <= 0.0 || measure(text).0 <= width {
        return text.to_string();
    }
    if d.style.look.wrap {
        return wrap_words(text, width, measure);
    }
    if d.style.look.ellipsis {
        let budget = (width - ELLIPSIS_WIDTH).max(0.0);
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if measure(&out).0 > budget {
                out.pop();
                break;
            }
        }
        out.push(ELLIPSIS_INDICATOR);
        return out;
    }
    text.to_string()
}

/// Repli par mots : un mot plus large que la ligne à lui seul y reste, il
/// n'est jamais coupé.
fn wrap_words(text: &str, width: f32, measure: &Measure) -> String {
    let mut out = String::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && measure(&candidate).0 > width {
            out.push_str(&line);
            out.push('\n');
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    out.push_str(&line);
    out
}

fn collect_texts<'a>(d: &'a Desc, out: &mut Vec<&'a str>) {
    if let Some(t) = &d.text {
        out.push(t);
    }
    for c in &d.children {
        collect_texts(c, out);
    }
}

fn paths(d: &Desc, p: &mut Path, out: &mut BTreeSet<Path>) {
    p.push(d.key);
    out.insert(p.clone());
    for c in &d.children {
        paths(c, p, out);
    }
    p.pop();
}

fn first_focusable(d: &Desc, p: &mut Path, out: &mut Vec<Path>) {
    p.push(d.key);
    if d.style.focusable {
        out.push(p.clone());
    }
    for c in &d.children {
        first_focusable(c, p, out);
    }
    p.pop();
}

impl Ui {
    pub fn new(root: Desc, viewport: (f32, f32)) -> Result<Ui, PatchError> {
        if !viewport.0.is_finite()
            || !viewport.1.is_finite()
            || !(0.0..=MAX_UI_EXTENT).contains(&viewport.0)
            || !(0.0..=MAX_UI_EXTENT).contains(&viewport.1)
        {
            return Err(PatchError::InvalidSize { path: Vec::new() });
        }
        validate(&root, &mut Vec::new())?;
        let mut ui = Ui {
            measure: std::rc::Rc::new(monospace),
            sizes: std::cell::RefCell::new(BTreeMap::new()),
            pending_measures: std::cell::Cell::new(0),
            root: Desc::new(0, Style::default()),
            generation: 0,
            states: BTreeMap::new(),
            focus: None,
            rects: BTreeMap::new(),
            paint_order: BTreeMap::new(),
            clicks: Vec::new(),
            viewport,
        };
        ui.install(root);
        Ok(ui)
    }

    /// La mesure du texte active (pour construire un candidat mesuré de la
    /// même façon, par exemple la sonde du gate Verify).
    pub fn measure(&self) -> Measure {
        self.measure.clone()
    }

    /// Remplace la mesure du texte et refait le layout. Une mesure qui rend
    /// une taille négative ou non finie est refusée (fail-closed) : `false`
    /// et rien ne change. Elle est essayée sur chaque texte de l'arbre.
    pub fn set_measure(&mut self, m: Measure) -> bool {
        let mut texts = Vec::new();
        collect_texts(&self.root, &mut texts);
        texts.push("");
        // Fail-closed against a stateful closure: every text must measure the
        // same, finite, bounded size twice in a row, so the layout pass that
        // follows cannot see a different (NaN) geometry than this check.
        for text in &texts {
            let first = m(text);
            let second = m(text);
            if first != second || !valid_size(first) {
                return false;
            }
        }
        self.measure = m;
        self.sizes.borrow_mut().clear();
        self.relayout();
        true
    }

    /// La taille d'un texte : celle de la dernière validation de la vue
    /// installée quand elle existe, sinon celle de sa première mesure.
    /// Le booléen dit si la taille venait du cache (validation).
    ///
    /// `validate_view` mémorise tous les textes hors du chemin d'affichage ;
    /// une mesure étatique ne peut donc plus différer entre la validation et
    /// la disposition, et un rendu d'affichage ne rappelle jamais la closure
    /// pour un texte déjà connu de la vue.
    fn sized_text(&self, text: &str) -> ((f32, f32), bool) {
        if let Some(size) = self.sizes.borrow().get(text) {
            return ((*size), true);
        }
        self.measure_text(text)
    }

    /// Mesure un texte, retient sa taille dans le cache de la vue et la
    /// compte. Le booléen vaut faux : c'est une mesure, pas une lecture.
    fn measure_text(&self, text: &str) -> ((f32, f32), bool) {
        let size = (self.measure)(text);
        self.sizes.borrow_mut().insert(text.to_string(), size);
        self.pending_measures.set(self.pending_measures.get() + 1);
        (size, false)
    }

    /// Remet à zéro le compteur de mesures (avant un rendu).
    pub fn reset_pending_measures(&self) {
        self.pending_measures.set(0);
    }

    /// Chaque texte doit avoir une mesure finie et positive.
    fn validate_text(&self, root: &Desc) -> Result<(), PatchError> {
        fn walk(ui: &Ui, d: &Desc, p: &mut Path) -> Result<(), PatchError> {
            p.push(d.key);
            if let Some(t) = &d.text {
                // Read through the cache: the layout pass then uses exactly
                // the size this check accepted.
                let (size, _) = ui.sized_text(t);
                if !valid_size(size) || (ui.measure)(t) != size {
                    return Err(PatchError::InvalidSize { path: p.clone() });
                }
            }
            for c in &d.children {
                walk(ui, c, p)?;
            }
            p.pop();
            Ok(())
        }
        walk(self, root, &mut Vec::new())
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Applique une nouvelle description construite sur la génération
    /// `base`. Fail-closed : en cas d'erreur, rien ne change.
    pub fn patch(&mut self, base: u64, root: Desc) -> Result<Stats, PatchError> {
        if base != self.generation {
            return Err(PatchError::Stale {
                expected: self.generation,
                got: base,
            });
        }
        validate(&root, &mut Vec::new())?;
        self.validate_text(&root)?;
        Ok(self.install(root))
    }

    /// Valide une vue hors du chemin d'affichage : forme puis textes, en
    /// mémorisant la taille de chaque texte pour la disposition. `root` doit
    /// être la vue que `patch_validated` installera ensuite.
    pub fn validate_view(&self, root: &Desc) -> Result<(), PatchError> {
        validate(root, &mut Vec::new())?;
        // One measure per distinct text (empty text included), cached for the
        // layout that follows. Every size is validated first, then the cache
        // is replaced in one go: a refused view never leaves partial sizes.
        // A stateful closure must answer the same way twice in a row, so the
        // layout cannot see a different size than this check accepted.
        let mut sizes = BTreeMap::new();
        let mut invalid = false;
        for text in collect_texts_of(root) {
            let first = (self.measure)(&text);
            self.pending_measures.set(self.pending_measures.get() + 1);
            invalid |= !valid_size(first) || (self.measure)(&text) != first;
            sizes.insert(text, first);
        }
        if invalid {
            return Err(PatchError::InvalidSize { path: Vec::new() });
        }
        *self.sizes.borrow_mut() = sizes;
        Ok(())
    }

    /// Valide une vue produite hors de ce composant (par exemple par
    /// `EventToDesc` à partir des événements `std::ui`), sans interpolation
    /// `f32` : conversion, forme, puis une mesure mise en cache par texte.
    /// La vue renvoyée s'installe par [`Ui::patch_validated`], sans mesure.
    pub fn validate_view_from_events(
        &self,
        events: &[ravum_lang_ir::UiEvent],
    ) -> Result<Desc, String> {
        let root = crate::events::EventToDesc::from_events(events.iter().cloned())
            .map_err(|e| format!("{e:?}"))?;
        self.validate_view(&root).map_err(|e| format!("{e:?}"))?;
        Ok(root)
    }

    /// Textes mesurés depuis la dernière remise à zéro de ce compteur : un
    /// adaptateur d'affichage le remet à zéro avant chaque rendu et le relit
    /// après, pour prouver qu'il n'entre pas dans la mesure de texte.
    pub fn take_pending_measures(&self) -> u64 {
        let n = self.pending_measures.get();
        self.pending_measures.set(0);
        n
    }

    /// Installe une vue **déjà validée** (forme et textes) sans mesurer : le
    /// rendu d'affichage ne doit ni interpoler `f32`, ni rappeler une closure
    /// de mesure arbitraire, ni refuser sur une disposition. `validate_view`
    /// doit avoir été appliqué à `root` pour la même mesure ; un écart de
    /// génération est refusé comme pour [`Ui::patch`].
    pub fn patch_validated(&mut self, base: u64, root: Desc) -> Result<Stats, PatchError> {
        if base != self.generation {
            return Err(PatchError::Stale {
                expected: self.generation,
                got: base,
            });
        }
        Ok(self.install(root))
    }

    fn install(&mut self, root: Desc) -> Stats {
        let mut old = BTreeSet::new();
        paths(&self.root, &mut Vec::new(), &mut old);
        let mut new = BTreeSet::new();
        paths(&root, &mut Vec::new(), &mut new);
        let stats = Stats {
            created: new.difference(&old).count(),
            kept: new.intersection(&old).count(),
            removed: if self.generation == 0 {
                0
            } else {
                old.difference(&new).count()
            },
        };
        self.states.retain(|p, _| new.contains(p));
        for p in &new {
            self.states.entry(p.clone()).or_default();
        }
        self.root = root;
        if let Some(f) = &self.focus {
            let mut fs = Vec::new();
            first_focusable(&self.root, &mut Vec::new(), &mut fs);
            if !fs.contains(f) {
                self.focus = None;
            }
        }
        self.generation += 1;
        self.relayout();
        stats
    }

    pub fn state(&self, p: &[u64]) -> Option<&NodeState> {
        self.states.get(p)
    }
    pub fn focus(&self) -> Option<&Path> {
        self.focus.as_ref()
    }
    pub fn rect(&self, p: &[u64]) -> Option<Rect> {
        self.rects.get(p).copied()
    }
    pub fn rects(&self) -> &BTreeMap<Path, Rect> {
        &self.rects
    }
    /// Nœuds cliqués, dans l'ordre (la « logique » de l'application les lit).
    pub fn take_clicks(&mut self) -> Vec<Path> {
        std::mem::take(&mut self.clicks)
    }

    /// Fixe le décalage d'animation d'un nœud ; `false` si le nœud n'existe
    /// pas ou si le décalage n'est pas fini (rien ne change alors).
    pub fn set_motion_offset(&mut self, p: &[u64], off: (f32, f32)) -> bool {
        if !off.0.is_finite()
            || !off.1.is_finite()
            || off.0.abs() > MAX_UI_EXTENT
            || off.1.abs() > MAX_UI_EXTENT
        {
            return false;
        }
        match self.states.get_mut(p) {
            Some(st) => {
                st.motion = off;
                self.relayout();
                true
            }
            None => false,
        }
    }

    pub fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    /// Reprend focus et défilement d'une autre instance (mêmes chemins).
    pub fn copy_states_from(&mut self, other: &Ui) {
        for (p, st) in &other.states {
            if let Some(mine) = self.states.get_mut(p) {
                *mine = st.clone();
            }
        }
        self.focus = other.focus.clone().filter(|f| self.states.contains_key(f));
        self.relayout();
    }

    pub fn resize(&mut self, viewport: (f32, f32)) {
        if !viewport.0.is_finite()
            || !viewport.1.is_finite()
            || !(0.0..=MAX_UI_EXTENT).contains(&viewport.0)
            || !(0.0..=MAX_UI_EXTENT).contains(&viewport.1)
        {
            return;
        }
        self.viewport = viewport;
        self.relayout();
    }

    // ---------- layout ----------

    fn intrinsic(&self, d: &Desc) -> (f32, f32) {
        self.intrinsic_counted(d).0
    }

    /// `intrinsic`, plus le nombre de tailles lues hors du cache.
    fn intrinsic_counted(&self, d: &Desc) -> ((f32, f32), usize) {
        if let Some(t) = &d.text {
            let (size, cached) = self.sized_text(t);
            // Registre v2 : `text_wrap` replie dans une largeur fixe,
            // `ellipsis` réserve la place du marqueur. Les deux restent
            // calculés sur la mesure en cache : aucune mesure de rendu.
            let (w, h) = match d.style.width {
                Len::Fixed(width) if width > 0.0 && width < size.0 => {
                    if d.style.look.wrap {
                        (width, size.1 * (size.0 / width).ceil().max(1.0))
                    } else {
                        (width, size.1)
                    }
                }
                _ if d.style.look.ellipsis => (size.0 + ELLIPSIS_WIDTH, size.1),
                _ => size,
            };
            return ((w, h), usize::from(!cached));
        }
        let s = &d.style;
        let mut measured = 0;
        let kids: Vec<(f32, f32)> = d
            .children
            .iter()
            .map(|c| {
                let ((iw, ih), n) = self.intrinsic_counted(c);
                measured += n;
                (fixed_or(c.style.width, iw), fixed_or(c.style.height, ih))
            })
            .collect();
        let gaps = s.gap * kids.len().saturating_sub(1) as f32;
        let (w, h) = match s.dir {
            Dir::Row => (
                kids.iter().map(|k| k.0).sum::<f32>() + gaps,
                kids.iter().map(|k| k.1).fold(0.0, f32::max),
            ),
            Dir::Column => (
                kids.iter().map(|k| k.0).fold(0.0, f32::max),
                kids.iter().map(|k| k.1).sum::<f32>() + gaps,
            ),
        };
        ((w + 2.0 * s.padding, h + 2.0 * s.padding), measured)
    }

    fn relayout(&mut self) {
        self.rects.clear();
        self.paint_order.clear();
        let root = self.root.clone();
        let r = Rect {
            x: 0.0,
            y: 0.0,
            w: self.viewport.0,
            h: self.viewport.1,
        };
        self.place(&root, r, &mut Vec::new());
        // z_index ordonne la peinture **entre frères** (UI-D33) : à valeur
        // égale, l'ordre de déclaration ; il ne peut pas franchir un niveau,
        // donc un enfant ne passe jamais par-dessus un sous-arbre voisin.
        let mut rank = 0usize;
        let root = self.root.clone();
        self.rank_paint(&root, &mut Vec::new(), &mut rank);
    }

    fn rank_paint(&mut self, d: &Desc, path: &mut Path, rank: &mut usize) {
        path.push(d.key);
        self.paint_order.insert(path.clone(), *rank);
        *rank += 1;
        let mut order: Vec<&Desc> = d.children.iter().collect();
        order.sort_by_key(|c| c.style.z_index);
        for c in order {
            self.rank_paint(c, path, rank);
        }
        path.pop();
    }

    fn place(&mut self, d: &Desc, r: Rect, path: &mut Path) {
        path.push(d.key);
        self.rects.insert(path.clone(), r);
        self.paint_order
            .insert(path.clone(), self.paint_order.len());
        let s = &d.style;
        let inner = Rect {
            x: r.x + s.padding,
            y: r.y + s.padding,
            w: (r.w - 2.0 * s.padding).max(0.0),
            h: (r.h - 2.0 * s.padding).max(0.0),
        };
        let row = s.dir == Dir::Row;
        let main_avail = if row { inner.w } else { inner.h };
        let gaps = s.gap * d.children.len().saturating_sub(1) as f32;
        let mut fixed = 0.0;
        let mut weights = 0.0;
        let mut sizes = Vec::with_capacity(d.children.len());
        for c in &d.children {
            let (iw, ih) = self.intrinsic(c);
            let (main, cross) = if row {
                (c.style.width, c.style.height)
            } else {
                (c.style.height, c.style.width)
            };
            let (imain, icross) = if row { (iw, ih) } else { (ih, iw) };
            let m = match main {
                Len::Fixed(v) => Some(v),
                Len::Auto => Some(imain),
                Len::Fill(_) => None,
            };
            if let Some(v) = m {
                fixed += v;
            } else if let Len::Fill(wt) = main {
                weights += wt;
            }
            let cr = match cross {
                Len::Fixed(v) => v,
                Len::Fill(_) => {
                    if row {
                        inner.h
                    } else {
                        inner.w
                    }
                }
                Len::Auto => icross,
            };
            sizes.push((m, main, cr));
        }
        let rest = (main_avail - fixed - gaps).max(0.0);
        let scroll = self.states.get(path.as_slice()).map_or(0.0, |st| st.scroll);
        // Registre v2 : l'alignement principal centre ou termine le bloc
        // d'enfants dans la place restante. Un conteneur défilant garde le
        // début (sinon le défilement commencerait au milieu du contenu).
        let lead = if s.scroll {
            0.0
        } else {
            match s.look.align_main {
                Align::Start => 0.0,
                Align::Center => rest / 2.0,
                Align::End => rest,
            }
        };
        let mut cursor = if row {
            inner.x + lead
        } else {
            inner.y + lead - scroll
        };
        for (c, (m, main, cr)) in d.children.iter().zip(sizes) {
            let m = m.unwrap_or_else(|| match main {
                Len::Fill(wt) if weights > 0.0 => rest * wt / weights,
                _ => 0.0,
            });
            path.push(c.key);
            let (mx, my) = self
                .states
                .get(path.as_slice())
                .map_or((0.0, 0.0), |st| st.motion);
            path.pop();
            let (ox, oy) = (c.style.offset.0 + mx, c.style.offset.1 + my);
            // Alignement croisé : la boîte de l'enfant est placée dans la
            // bande croisée de la ligne (ou de la colonne).
            let (band, cross_size) = if row { (inner.h, cr) } else { (inner.w, cr) };
            let cross_lead = match s.look.align_cross {
                Align::Start => 0.0,
                Align::Center => (band - cross_size) / 2.0,
                Align::End => band - cross_size,
            };
            let cr_rect = if row {
                Rect {
                    x: cursor + ox,
                    y: inner.y + cross_lead + oy,
                    w: m,
                    h: cr,
                }
            } else {
                Rect {
                    x: inner.x + cross_lead + ox,
                    y: cursor + oy,
                    w: cr,
                    h: m,
                }
            };
            self.place(c, cr_rect, path);
            cursor += m + s.gap;
        }
        path.pop();
    }

    /// Rectangle d'un nœud **après** les transformations (`style.prop` 22 et
    /// 24) de la racine jusqu'à lui : c'est ce que la peinture dessine et ce
    /// que le test de frappe voit (UI-D33). Le layout, lui, n'est pas touché :
    /// aucun frère ne bouge.
    pub fn visual(&self, p: &[u64]) -> Option<Rect> {
        let r = *self.rects.get(p)?;
        let (mut x, mut y) = (r.x, r.y);
        let (mut w, mut h) = (r.w, r.h);
        for n in 1..=p.len() {
            let d = self.find(&p[..n])?;
            let cr = self.rects.get(&p[..n]).copied()?;
            let (cx, cy) = (cr.x + cr.w / 2.0, cr.y + cr.h / 2.0);
            // translation, puis échelle autour du centre : même ordre que
            // l'inverse utilisé par `hit`, sinon clic et image divergent.
            x += d.style.translate.0;
            y += d.style.translate.1;
            let (sx, sy) = d.style.scale;
            x = cx + (x - cx) * sx;
            y = cy + (y - cy) * sy;
            w *= sx;
            h *= sy;
        }
        Some(Rect { x, y, w, h })
    }

    /// Forme du pointeur au point `(x, y)` : celle du nœud atteint, ou celle
    /// de l'ancêtre le plus proche qui en déclare une, sinon `None` (l'hôte
    /// garde sa flèche). Le curseur ne modifie ni le layout ni la peinture.
    pub fn cursor_at(&self, x: f32, y: f32) -> Option<Cursor> {
        let hit = self.hit(x, y)?;
        for n in (1..=hit.len()).rev() {
            let d = self.find(&hit[..n])?;
            if let Some(c) = d.style.cursor {
                return Some(c);
            }
        }
        None
    }

    // ---------- events ----------

    /// Chemin du nœud le plus profond atteint par ce point, après clipping.
    /// Utilisé par l'adaptateur JIT pour traduire un clic en opération Ravum.
    pub fn hit(&self, x: f32, y: f32) -> Option<Path> {
        // Le plus profond, puis le dernier dans l'ordre (dessiné au-dessus).
        let mut best: Option<&Path> = None;
        for (p, r) in &self.rects {
            // L'ordre de peinture suffit : `rank_paint` donne toujours un rang
            // supérieur aux descendants, donc le plus profond gagne, et
            // `z_index` ne peut départager que des frères (UI-D33).
            let rank = self.paint_order.get(p).copied().unwrap_or(0);
            let better = match best {
                None => true,
                Some(b) => rank > self.paint_order.get(b).copied().unwrap_or(0),
            };
            let (lx, ly) = self.local_point(p, x, y);
            if r.contains(lx, ly) && self.visible(p, x, y) && better {
                best = Some(p);
            }
        }
        best.cloned()
    }

    /// Le point ramené dans l'espace **local** du nœud : chaque ancêtre défait
    /// sa translation puis son échelle autour de son centre (inverse exact de
    /// `visual`). Un test de frappe qui ignorerait une transformation
    /// désignerait un autre nœud que celui qui est dessiné.
    fn local_point(&self, p: &[u64], x: f32, y: f32) -> (f32, f32) {
        let (mut x, mut y) = (x, y);
        for n in 1..=p.len() {
            let (Some(d), Some(r)) = (self.find(&p[..n]), self.rects.get(&p[..n])) else {
                return (f32::NAN, f32::NAN);
            };
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            x -= d.style.translate.0;
            y -= d.style.translate.1;
            let (sx, sy) = d.style.scale;
            x = cx + (x - cx) / sx;
            y = cy + (y - cy) / sy;
        }
        (x, y)
    }

    /// Un point dans un enfant d'un conteneur défilant n'est atteignable que
    /// s'il est aussi dans chaque ancêtre (découpage) et si ni lui ni aucun
    /// ancêtre n'est marqué invisible (`style.prop` 15).
    fn visible(&self, p: &Path, x: f32, y: f32) -> bool {
        (1..p.len()).all(|n| self.rects.get(&p[..n]).is_some_and(|r| r.contains(x, y)))
            && self.painted(p)
    }

    /// Ni ce nœud ni un de ses ancêtres n'est invisible.
    pub fn painted(&self, p: &[u64]) -> bool {
        for n in 1..=p.len() {
            let Some(d) = self.find(&p[..n]) else {
                return false;
            };
            if !d.style.look.visible {
                return false;
            }
        }
        true
    }

    pub fn dispatch(&mut self, e: &Event) {
        match *e {
            Event::Click { x, y } => {
                if let Some(p) = self.hit(x, y) {
                    let mut fs = Vec::new();
                    first_focusable(&self.root, &mut Vec::new(), &mut fs);
                    if let Some(f) = fs
                        .iter()
                        .filter(|f| p.starts_with(f))
                        .max_by_key(|f| f.len())
                    {
                        self.focus = Some(f.clone());
                    }
                    self.clicks.push(p);
                }
            }
            Event::Scroll { x, y, dy } => {
                if !x.is_finite() || !y.is_finite() || !dy.is_finite() {
                    return;
                }
                let Some(mut p) = self.hit(x, y) else { return };
                loop {
                    if let Some(d) = self.find(&p) {
                        if d.style.scroll {
                            let max = self.scroll_max(&p, d);
                            let st = self.states.entry(p.clone()).or_default();
                            st.scroll = (st.scroll + dy).clamp(0.0, max);
                            self.relayout();
                            return;
                        }
                    }
                    if p.len() <= 1 {
                        return;
                    }
                    p.pop();
                }
            }
            Event::FocusNext => {
                let mut fs = Vec::new();
                first_focusable(&self.root, &mut Vec::new(), &mut fs);
                if fs.is_empty() {
                    return;
                }
                let i = self
                    .focus
                    .as_ref()
                    .and_then(|f| fs.iter().position(|x| x == f))
                    .map_or(0, |i| (i + 1) % fs.len());
                self.focus = Some(fs[i].clone());
            }
        }
    }

    /// Texte effectivement peint dans la boîte de `d` : replié par mots en
    /// largeur fixe, ou tronqué par `…` (registre v2).
    pub fn painted_text(&self, d: &Desc) -> Option<String> {
        let text = d.text.as_deref()?;
        Some(fit_text(text, d, &self.measure))
    }

    fn scroll_max(&self, p: &Path, d: &Desc) -> f32 {
        let r = self.rects[p];
        let (_, ih) = self.intrinsic(d);
        (ih - r.h).max(0.0)
    }

    pub fn find(&self, p: &[u64]) -> Option<&Desc> {
        let (first, rest) = p.split_first()?;
        if *first != self.root.key {
            return None;
        }
        let mut d = &self.root;
        for k in rest {
            d = d.children.iter().find(|c| c.key == *k)?;
        }
        Some(d)
    }

    // ---------- Verify minimal ----------

    /// Diagnostics triés : la même entrée donne toujours la même sortie.
    /// Diagnostics de disposition. Un sous-arbre masqué (`style.prop` 15)
    /// n'est pas analysé comme du contenu : il ne peint rien, donc un texte
    /// débordant ou un enfant hors conteneur sous un nœud invisible n'est pas
    /// une faute d'affichage. Il **reste** dans le layout, d'où son absence de
    /// cette analyse et du score (le nœud est compté dans `rects()`).
    pub fn verify(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        self.verify_node(&self.root, &mut Vec::new(), &mut out);
        out.sort();
        out
    }

    fn verify_node(&self, d: &Desc, path: &mut Path, out: &mut Vec<Diagnostic>) {
        path.push(d.key);
        if !d.style.look.visible {
            path.pop();
            return;
        }
        let r = self.rects[path.as_slice()];
        if d.text.is_some() {
            let (iw, _) = self.intrinsic(d);
            if iw > r.w + 1e-3 {
                out.push(Diagnostic {
                    rule: Rule::Overflow,
                    path: path.clone(),
                    other: None,
                });
            }
        }
        let s = &d.style;
        let inner = Rect {
            x: r.x + s.padding,
            y: r.y + s.padding,
            w: (r.w - 2.0 * s.padding).max(0.0),
            h: (r.h - 2.0 * s.padding).max(0.0),
        };
        let mut kids = Vec::new();
        for c in &d.children {
            path.push(c.key);
            let cr = self.rects[path.as_slice()];
            let ok = if s.scroll {
                // L'axe principal défile ; seul l'axe transverse est vérifié.
                match s.dir {
                    Dir::Column => {
                        cr.x + 1e-3 >= inner.x && cr.x + cr.w <= inner.x + inner.w + 1e-3
                    }
                    Dir::Row => cr.y + 1e-3 >= inner.y && cr.y + cr.h <= inner.y + inner.h + 1e-3,
                }
            } else {
                cr.inside(&inner)
            };
            if !ok {
                // Un texte trop long pour sa boîte est un débordement.
                let rule = if c.text.is_some() {
                    Rule::Overflow
                } else {
                    Rule::OutOfContainer
                };
                out.push(Diagnostic {
                    rule,
                    path: path.clone(),
                    other: None,
                });
            }
            kids.push((path.clone(), cr));
            path.pop();
        }
        for i in 0..kids.len() {
            for j in i + 1..kids.len() {
                if kids[i].1.w > 0.0
                    && kids[i].1.h > 0.0
                    && kids[j].1.w > 0.0
                    && kids[j].1.h > 0.0
                    && kids[i].1.overlaps(&kids[j].1)
                {
                    out.push(Diagnostic {
                        rule: Rule::Overlap,
                        path: kids[i].0.clone(),
                        other: Some(kids[j].0.clone()),
                    });
                }
            }
        }
        for c in &d.children {
            self.verify_node(c, path, out);
        }
        path.pop();
    }
}

fn fixed_or(l: Len, intrinsic: f32) -> f32 {
    match l {
        Len::Fixed(v) => v,
        _ => intrinsic,
    }
}
