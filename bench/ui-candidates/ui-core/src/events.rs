//! Adaptateur du flux renderer-neutre `ravum_lang_ir::UiEvent` vers [`Desc`].
//!
//! Le runtime partagé valide déjà les handles, les registres et les valeurs.
//! Cet adaptateur revalide défensivement le flux car [`UiEvent`] est public :
//! une racine unique, une pile équilibrée, la cible courante, des clés de
//! frères distinctes et les valeurs du registre v1 sont exigés. Les handles
//! générationnels ne font pas partie de [`UiEvent`] ; leur péremption reste
//! refusée par `UiQueue` avant l'adaptation.
//!
//! [`EventToDesc`] possède uniquement le candidat en construction. [`finish`]
//! ne rend un [`Desc`] qu'une fois le flux complet et valide : l'appelant peut
//! donc le passer à [`Ui::patch`] sans qu'un flux invalide ne modifie l'arbre
//! actif. Un texte répété remplace le précédent, comme une dernière écriture
//! sur la propriété courante.
//!
//! [`finish`]: EventToDesc::finish
//! [`Ui::patch`]: crate::Ui::patch

use std::collections::BTreeSet;

use ravum_lang_ir::UiEvent;

use crate::{Align, Cursor, Desc, Dir, Len, Style, MAX_UI_DEPTH, MAX_UI_EXTENT, MAX_UI_SCALE};

/// Refus défensif de l'adaptation du flux UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventError {
    /// Un flux vide ne décrit pas la racine exigée.
    MissingRoot,
    /// Une racine a déjà été fermée avant ce nouveau début.
    MultipleRoots { key: u64 },
    /// Une propriété ou un texte arrive sans nœud courant.
    NoCurrentNode,
    /// La cible de l'événement n'est pas le sommet de la pile.
    NotCurrentNode { expected: u64, got: u64 },
    /// Une fin arrive alors que la pile est vide.
    UnexpectedEnd { key: u64 },
    /// La même clé est déjà ouverte dans la chaîne d'imbrication.
    NodeAlreadyOpen { key: u64 },
    /// Tous les nœuds ouverts n'ont pas été fermés.
    UnbalancedStack { key: u64 },
    /// Deux enfants du même parent portent la même clé.
    DuplicateKey { parent: u64, key: u64 },
    /// Direction absente du registre v1 (`0 = Row`, `1 = Column`).
    UnknownDirection { key: u64, value: u32 },
    /// Propriété de longueur absente du registre v1 (`0 = width`, `1 = height`).
    UnknownLengthProperty { key: u64, value: u32 },
    /// Genre de longueur absent du registre v1 (`0 = Auto`, `1 = Fixed`,
    /// `2 = Fill`).
    UnknownLengthKind { key: u64, value: u32 },
    /// Propriété de style absente du registre v1 (`0..=5`).
    UnknownStyleProperty { key: u64, value: u32 },
    /// Valeur non finie, négative, hors borne ou booléenne non binaire.
    InvalidNumericValue { key: u64, value_bits: u32 },
    /// Profondeur maximale de l'arbre atteinte.
    DepthLimit { depth: usize },
    /// Un nœud porte à la fois un texte et des enfants : le layout d'un texte
    /// n'agrège pas ses enfants.
    TextWithChildren { key: u64 },
    /// Registre v2 : forme de pointeur hors de `0..=15`.
    UnknownCursor { key: u64, value: u32 },
}

#[derive(Debug)]
struct Frame {
    desc: Desc,
    child_keys: BTreeSet<u64>,
}

/// Builder transactionnel qui consomme les [`UiEvent`] possédés et rend un
/// candidat [`Desc`] à la fin d'un flux valide.
#[derive(Debug, Default)]
pub struct EventToDesc {
    stack: Vec<Frame>,
    open: BTreeSet<u64>,
    root: Option<Desc>,
}

impl EventToDesc {
    pub fn new() -> Self {
        Self::default()
    }

    /// Consomme un événement. En cas d'erreur, cet événement ne modifie pas le
    /// candidat ; aucun [`Desc`] partiel n'est exposé.
    pub fn push(&mut self, event: UiEvent) -> Result<(), EventError> {
        match event {
            UiEvent::Begin { key } => self.begin(key),
            UiEvent::Dir { key, dir } => {
                let style = &mut self.current_mut(key)?.desc.style;
                style.dir = match dir {
                    0 => Dir::Row,
                    1 => Dir::Column,
                    value => return Err(EventError::UnknownDirection { key, value }),
                };
                Ok(())
            }
            UiEvent::Len {
                key,
                prop,
                kind,
                value_bits,
            } => {
                let style = &mut self.current_mut(key)?.desc.style;
                let prop = match prop {
                    0 => 0,
                    1 => 1,
                    value => return Err(EventError::UnknownLengthProperty { key, value }),
                };
                let kind = match kind {
                    0 => 0,
                    1 => 1,
                    2 => 2,
                    value => return Err(EventError::UnknownLengthKind { key, value }),
                };
                let value = f32::from_bits(value_bits);
                if !value.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&value) {
                    return Err(EventError::InvalidNumericValue { key, value_bits });
                }
                let len = match kind {
                    0 => Len::Auto,
                    1 => Len::Fixed(value),
                    2 => Len::Fill(value),
                    _ => unreachable!("length kind was checked above"),
                };
                if prop == 0 {
                    style.width = len;
                } else {
                    style.height = len;
                }
                Ok(())
            }
            UiEvent::Style {
                key,
                prop,
                value_bits,
            } => {
                let value = f32::from_bits(value_bits);
                let style = &mut self.current_mut(key)?.desc.style;
                match prop {
                    0 | 1 => {
                        if !value.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        if prop == 0 {
                            style.padding = value;
                        } else {
                            style.gap = value;
                        }
                    }
                    2 | 3 => {
                        if !value.is_finite() || value.abs() > MAX_UI_EXTENT {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        if prop == 2 {
                            style.offset.0 = value;
                        } else {
                            style.offset.1 = value;
                        }
                    }
                    4 | 5 => {
                        if value_bits != 0 && value_bits != 1.0f32.to_bits() {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        let enabled = value_bits != 0;
                        if prop == 4 {
                            style.scroll = enabled;
                        } else {
                            style.focusable = enabled;
                        }
                    }
                    9 => {
                        // Registre v2 : border_width, finis et positif ; la
                        // couleur vient de `emit_style_u32(.., 6, ..)`.
                        if !value.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        let color = style.look.border.map_or(0, |(c, _)| c);
                        style.look.border = (value > 0.0).then_some((color, value));
                    }
                    10 => {
                        if !value.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        style.look.radius = value;
                    }
                    11 => {
                        // Registre v2 : opacité dans [0, 1].
                        if !(0.0..=1.0).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        style.look.opacity = value;
                    }
                    12 | 13 => {
                        // Registre v2 : ombre (décalage, flou), finie et
                        // positive ; une ombre nulle retire l'ombre.
                        if !value.is_finite() || !(0.0..=MAX_UI_EXTENT).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        let (dx, blur) = style.look.shadow.unwrap_or((0.0, 0.0));
                        let shadow = if prop == 12 {
                            (value, blur)
                        } else {
                            (dx, value)
                        };
                        style.look.shadow = (shadow.0 > 0.0 || shadow.1 > 0.0).then_some(shadow);
                    }
                    21 => {
                        // Registre v2 : cursor_tint — validé, pas encore peint.
                        if !(0.0..=1.0).contains(&value) {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                    }
                    15 => {
                        // Registre v2 : visible (défaut vrai). Un nœud masqué
                        // garde sa place : rien ne se déplace, il ne peint
                        // simplement rien et ne reçoit aucun événement.
                        if value_bits != 0 && value_bits != 1.0f32.to_bits() {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        style.look.visible = value_bits != 0;
                    }
                    19 | 20 => {
                        // Registre v2 : ellipsis, text_wrap — booléens
                        // bit-exacts, appliqués au texte peint.
                        if value_bits != 0 && value_bits != 1.0f32.to_bits() {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        let enabled = value_bits != 0;
                        if prop == 19 {
                            style.look.ellipsis = enabled;
                        } else {
                            style.look.wrap = enabled;
                        }
                    }
                    14 => {
                        // UI-D33 : z_index entier borné, ordre de peinture
                        // entre frères seulement. Une valeur fractionnaire est
                        // refusée plutôt qu'arrondie en silence.
                        if !value.is_finite() || value.abs() > MAX_UI_EXTENT {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        let rounded = value.round();
                        if (value - rounded).abs() > 1e-6 {
                            return Err(EventError::InvalidNumericValue { key, value_bits });
                        }
                        style.z_index = rounded as i32;
                    }
                    16..=18 => {
                        // Registre v2 : alignement début/centre/fin, exact.
                        let align = match value_bits {
                            b if b == 0.0f32.to_bits() => Align::Start,
                            b if b == 1.0f32.to_bits() => Align::Center,
                            b if b == 2.0f32.to_bits() => Align::End,
                            _ => return Err(EventError::InvalidNumericValue { key, value_bits }),
                        };
                        match prop {
                            16 => style.look.align_main = align,
                            17 => style.look.align_cross = align,
                            _ => style.look.text_align = align,
                        }
                    }
                    value => return Err(EventError::UnknownStyleProperty { key, value }),
                }
                Ok(())
            }
            UiEvent::StyleU32 { key, prop, value } => {
                // Registre v2 : une couleur RGBA et rien d'autre.
                let look = &mut self.current_mut(key)?.desc.style.look;
                match prop {
                    6 => {
                        let width = look.border.map_or(0.0, |(_, w)| w);
                        look.border = Some((value, width));
                    }
                    7 => look.background = Some(value),
                    8 => look.text_color = Some(value),
                    value => return Err(EventError::UnknownStyleProperty { key, value }),
                }
                Ok(())
            }
            UiEvent::Style3 { key, prop, bits } => {
                let values = bits.map(f32::from_bits);
                let style = &mut self.current_mut(key)?.desc.style;
                if !(22..=24).contains(&prop) {
                    return Err(EventError::UnknownStyleProperty { key, value: prop });
                }
                if values
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > MAX_UI_EXTENT)
                {
                    return Err(EventError::InvalidNumericValue {
                        key,
                        value_bits: bits[0],
                    });
                }
                // UI-D33 : échelle (22) et translation (24) agissent sur la
                // peinture **et** le test de frappe ; la rotation (23) est
                // refusée tant que le peintre ne sait pas la dessiner, sinon
                // l'image et le clic divergeraient — fail-closed.
                match prop {
                    22 => {
                        // STD-22.3 : scale(`a`,`b`) est une échelle par axe.
                        if values[2] != 0.0 {
                            return Err(EventError::UnknownStyleProperty { key, value: prop });
                        }
                        for (v, raw) in [(values[0], bits[0]), (values[1], bits[1])] {
                            if !(0.0..=MAX_UI_SCALE).contains(&v) {
                                return Err(EventError::InvalidNumericValue {
                                    key,
                                    value_bits: raw,
                                });
                            }
                        }
                        style.scale = (values[0], values[1]);
                    }
                    23 => {
                        if values != [0.0, 0.0, 0.0] {
                            return Err(EventError::UnknownStyleProperty { key, value: prop });
                        }
                    }
                    _ => {
                        if values[2] != 0.0 {
                            return Err(EventError::UnknownStyleProperty { key, value: prop });
                        }
                        style.translate = (values[0], values[1]);
                    }
                }
                Ok(())
            }
            UiEvent::Cursor { key, kind } => {
                // UI-D33 : le curseur est appliqué à la fenêtre, jamais au
                // layout ; une forme inconnue reste refusée.
                let Some(cursor) = Cursor::from_kind(kind) else {
                    return Err(EventError::UnknownCursor { key, value: kind });
                };
                self.current_mut(key)?.desc.style.cursor = Some(cursor);
                Ok(())
            }
            UiEvent::Text { key, text } => {
                let current = self.current_mut(key)?;
                if !current.desc.children.is_empty() {
                    // Layout sizes a text node by its text alone and never
                    // reaches its children, so a text with children would be
                    // placed outside its own (auto-sized) parent.
                    return Err(EventError::TextWithChildren { key });
                }
                current.desc.text = Some(text);
                Ok(())
            }
            UiEvent::End { key } => self.end(key),
        }
    }

    /// Adapte un flux possédé. La consommation s'arrête au premier refus et
    /// aucun candidat partiel n'est rendu.
    pub fn from_events(events: impl IntoIterator<Item = UiEvent>) -> Result<Desc, EventError> {
        let mut builder = Self::new();
        for event in events {
            builder.push(event)?;
        }
        builder.finish()
    }

    /// Termine le candidat : exige une racine et une pile vide.
    pub fn finish(self) -> Result<Desc, EventError> {
        if let Some(frame) = self.stack.last() {
            return Err(EventError::UnbalancedStack {
                key: frame.desc.key,
            });
        }
        self.root.ok_or(EventError::MissingRoot)
    }

    fn begin(&mut self, key: u64) -> Result<(), EventError> {
        if self.stack.len() >= MAX_UI_DEPTH {
            return Err(EventError::DepthLimit {
                depth: self.stack.len() + 1,
            });
        }
        if self.stack.is_empty() {
            if self.root.is_some() {
                return Err(EventError::MultipleRoots { key });
            }
        } else {
            let parent = self.stack.last().expect("non-empty stack");
            if parent.child_keys.contains(&key) {
                return Err(EventError::DuplicateKey {
                    parent: parent.desc.key,
                    key,
                });
            }
        }
        if !self.open.insert(key) {
            return Err(EventError::NodeAlreadyOpen { key });
        }
        if let Some(parent) = self.stack.last_mut() {
            parent.child_keys.insert(key);
        }
        self.stack.push(Frame {
            desc: Desc::new(key, Style::default()),
            child_keys: BTreeSet::new(),
        });
        Ok(())
    }

    fn end(&mut self, key: u64) -> Result<(), EventError> {
        let expected = self
            .stack
            .last()
            .ok_or(EventError::UnexpectedEnd { key })?
            .desc
            .key;
        if key != expected {
            return Err(EventError::NotCurrentNode { expected, got: key });
        }
        let frame = self.stack.pop().expect("current frame exists");
        self.open.remove(&key);
        if let Some(parent) = self.stack.last_mut() {
            parent.desc.children.push(frame.desc);
        } else {
            self.root = Some(frame.desc);
        }
        Ok(())
    }

    fn current_mut(&mut self, key: u64) -> Result<&mut Frame, EventError> {
        let frame = self.stack.last_mut().ok_or(EventError::NoCurrentNode)?;
        if frame.desc.key != key {
            return Err(EventError::NotCurrentNode {
                expected: frame.desc.key,
                got: key,
            });
        }
        Ok(frame)
    }
}
