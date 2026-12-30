//! IR v1.3 run heap: `String` and `Vec<T>` objects of one run.
//!
//! An object is named by a handle (`Ty::Obj`, 8 bytes). Ownership is the
//! checker's (a moved value is never used again), so copying a handle is a
//! move, and a borrow (`&String`, `&mut Vec<T>`) is the handle itself. So a
//! value cannot be freed where the source drops it without trusting every
//! place a handle word was copied to. Objects are reclaimed instead by a
//! mark-and-sweep collection that the engines run between two instructions
//! (`Heap::wants_collect`, `Heap::collect`): an object is freed only when no
//! root word, and no word of a reachable object, names it (see
//! `docs/rfc/RFC-IR-HEAP-RECLAIM.md`). A handle carries the generation of its
//! slot, so a handle of a freed object is a fault, never another object.
//! A run that keeps more than [`HEAP_LIMIT`] bytes stops with a fault
//! (fail-closed), never with an out-of-memory crash.
//!
//! The same code serves the interpreter and the native backend: the
//! independent oracle for these operations is the rustc path (Rust's own
//! `String`/`Vec`), not this module.

/// Largest number of bytes one run may allocate.
pub const HEAP_LIMIT: usize = 256 << 20;

/// Bytes allocated before the first collection, and the least added to the
/// live size before the next one.
const GC_MIN_BYTES: usize = 1 << 20;

/// Set to `1` to collect at every allocating instruction (testing: a root
/// an engine forgets then faults at once).
pub const GC_STRESS_ENV: &str = "RAVUM_GC_STRESS";

/// Set to `1` to print the duration and live size of each collection on
/// stderr. The time the engine spends gathering its roots is not included.
pub const GC_LOG_ENV: &str = "RAVUM_GC_LOG";

/// Handle 0 is never a valid object (a zeroed slot is not an object).
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    Str(String),
    /// IR v1.6 (RFC-UI-LANG-1 P3): an ordered map. Keys are ordered by the
    /// spec's total order (numeric, or UTF-8 bytes for text); values are raw
    /// words (scalar bits or a handle).
    Map(MapKind, std::collections::BTreeMap<MapKey, u64>),
    /// Elements as raw 64-bit words (scalars only in IR v1.3).
    Vec(Vec<u64>),
    /// IR v1.8 (RFC-UI-LANG-2, STD-21): an arena of raw words. The `Map*`
    /// operations also apply to it, with handles as keys (see [`Arena`]).
    Arena(Arena),
}

/// STD-21.9: limits shared with the rustc path (`RV_ARENA_*` of the
/// prelude): a handle packs into one word, arena 20 bits, slot 20 bits,
/// generation 24 bits, so its numeric order is (arena, slot, generation)
/// (STD-21.11).
pub const ARENA_ID_MAX: u64 = (1 << 20) - 1;
pub const ARENA_SLOT_MAX: u64 = (1 << 20) - 1;
pub const ARENA_GEN_MAX: u64 = (1 << 24) - 1;

pub fn pack_handle(arena: u64, slot: u64, generation: u64) -> u64 {
    (arena << 44) | (slot << 24) | generation
}

pub fn unpack_handle(h: u64) -> (u64, u64, u64) {
    (h >> 44, (h >> 24) & ARENA_SLOT_MAX, h & ARENA_GEN_MAX)
}

/// An arena (STD-21.3..21.5): slots of (generation, element word); free
/// slots, the smallest reused first; a slot at the last generation is
/// retired (never in `free`).
#[derive(Debug, Clone, PartialEq)]
pub struct Arena {
    pub id: u64,
    pub slots: Vec<(u64, Option<u64>)>,
    pub free: std::collections::BTreeSet<u64>,
    pub len: usize,
}

impl Arena {
    /// The slot of a live handle of this arena (STD-21.3).
    fn live(&self, h: u64) -> Option<usize> {
        let (id, slot, g) = unpack_handle(h);
        let i = slot as usize;
        (id == self.id && i < self.slots.len() && self.slots[i].0 == g && self.slots[i].1.is_some())
            .then_some(i)
    }

    /// Live handles and words, in increasing slot order (STD-21.6).
    fn live_entries(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, (g, x))| x.map(|w| (pack_handle(self.id, i as u64, *g), w)))
    }
}

/// How the keys of a map are read from their raw word (fixed at creation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapKind {
    /// Signed integers (two's complement words, sign-extended).
    Signed,
    /// Unsigned integers, `bool`, `char`.
    Unsigned,
    /// `String`: the word is a string handle; the key is its contents.
    Text,
    /// IR v1.29, `i128`: the word is a [`Heap::wide_key`] handle.
    Signed128,
    /// IR v1.29, `u128`: likewise.
    Unsigned128,
}

impl MapKind {
    /// The `a` operand of `HeapOp::MapNew`.
    pub fn code(self) -> u64 {
        match self {
            MapKind::Signed => 0,
            MapKind::Unsigned => 1,
            MapKind::Text => 2,
            MapKind::Signed128 => 3,
            MapKind::Unsigned128 => 4,
        }
    }

    pub fn from_code(c: u64) -> Option<MapKind> {
        Some(match c {
            0 => MapKind::Signed,
            1 => MapKind::Unsigned,
            2 => MapKind::Text,
            3 => MapKind::Signed128,
            4 => MapKind::Unsigned128,
            _ => return None,
        })
    }
}

/// A key in its total order (STD map rules: numeric order, `false < true`,
/// code points for `char`, lexicographic UTF-8 bytes for text).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapKey {
    Signed(i64),
    Unsigned(u64),
    Text(String),
    Signed128(i128),
    Unsigned128(u128),
}

/// Why a heap operation stopped the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeapStop {
    /// A language trap: `index out of bounds: the len is {len} but the index
    /// is {index}` (EXPR-7.6, the text rustc prints).
    IndexOutOfBounds { len: u64, index: u64 },
    /// IR v1.8: a language panic with a fixed text (STD-21.9: `too many
    /// arenas in this run`, `arena is full`).
    Panic(&'static str),
    /// A fault: invalid handle (a compiler bug) or the heap limit.
    Fault(&'static str),
    /// IR v1.14: a renderer-neutral UI queue error (fixed message).
    Ui(ravum_lang_sema::ui_runtime::UiError),
}

/// One entry of the object table. The generation goes up each time its object
/// is freed, so that an older handle no longer matches. It starts at 1.
#[derive(Debug, Clone)]
struct Slot {
    generation: u32,
    object: Option<Object>,
}

/// The slot index a handle word names (the generation is in the high half).
fn slot_of(h: u64) -> Option<usize> {
    (h as u32).checked_sub(1).map(|i| i as usize)
}

/// A clone keeps every handle valid and naming an equal object: the JIT uses
/// it to run a call on a copy and drop it if the call fails.
#[derive(Debug, Clone)]
pub struct Heap {
    objects: Vec<Slot>,
    /// Indices of free slots.
    free: Vec<u32>,
    bytes: usize,
    /// Collect once `bytes` is above this.
    next_collect: usize,
    min_bytes: usize,
    /// STD-21.5: arenas created in this run (`ArenaNew` and clones).
    arenas: u64,
    /// IR v1.29: the word vector `[low, high]` of each 128-bit map key, one
    /// per distinct value, never written after its creation.
    wide_keys: std::collections::BTreeMap<(u64, u64), u64>,
    /// [`GC_LOG_ENV`].
    log: bool,
}

impl Default for Heap {
    fn default() -> Self {
        let stress = std::env::var_os(GC_STRESS_ENV).is_some_and(|v| v == "1");
        let min_bytes = if stress { 0 } else { GC_MIN_BYTES };
        Heap {
            objects: Vec::new(),
            free: Vec::new(),
            bytes: 0,
            next_collect: min_bytes,
            min_bytes,
            arenas: 0,
            wide_keys: Default::default(),
            log: std::env::var_os(GC_LOG_ENV).is_some_and(|v| v == "1"),
        }
    }
}

impl Object {
    /// Bytes this object really holds, its table entry included.
    fn footprint(&self) -> usize {
        std::mem::size_of::<Slot>()
            + match self {
                Object::Str(s) => s.capacity(),
                Object::Vec(v) => v.capacity() * 8,
                Object::Map(_, m) => m
                    .keys()
                    .map(|k| match k {
                        MapKey::Text(t) => 24 + t.len(),
                        MapKey::Signed128(_) | MapKey::Unsigned128(_) => 40,
                        MapKey::Signed(_) | MapKey::Unsigned(_) => 24,
                    })
                    .sum(),
                Object::Arena(a) => a.slots.capacity() * 16 + a.free.len() * 8,
            }
    }

    /// The words of this object that may be handles.
    fn words(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        match self {
            Object::Str(_) => Box::new(std::iter::empty()),
            Object::Vec(v) => Box::new(v.iter().copied()),
            Object::Map(_, m) => Box::new(m.values().copied()),
            Object::Arena(a) => Box::new(a.slots.iter().filter_map(|s| s.1)),
        }
    }
}

impl HeapStop {
    /// The `panic:`/`fault:` text of this stop.
    pub fn message(&self) -> String {
        match self {
            HeapStop::IndexOutOfBounds { len, index } => {
                format!("index out of bounds: the len is {len} but the index is {index}")
            }
            HeapStop::Panic(m) | HeapStop::Fault(m) => m.to_string(),
            HeapStop::Ui(e) => e.message().to_string(),
        }
    }
}

impl Heap {
    fn charge(&mut self, n: usize) -> Result<(), HeapStop> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > HEAP_LIMIT {
            return Err(HeapStop::Fault("heap limit"));
        }
        Ok(())
    }

    /// The fault `alloc` would report for `n` more bytes, without charging
    /// them: called before building a large result.
    fn fits(&self, n: usize) -> Result<(), HeapStop> {
        if self.bytes.saturating_add(n) > HEAP_LIMIT {
            return Err(HeapStop::Fault("heap limit"));
        }
        Ok(())
    }

    /// [`Heap::fits`] for one object of `payload` bytes.
    fn fits_object(&self, payload: usize) -> Result<(), HeapStop> {
        self.fits(payload.saturating_add(std::mem::size_of::<Slot>()))
    }

    pub fn alloc(&mut self, o: Object) -> Result<u64, HeapStop> {
        let n = match &o {
            Object::Str(s) => s.len(),
            Object::Vec(v) => v.len() * 8,
            Object::Map(_, m) => m.len() * 24,
            Object::Arena(a) => a.slots.len() * 16 + a.free.len() * 8,
        };
        self.charge(n + std::mem::size_of::<Slot>())?;
        let i = match self.free.pop() {
            Some(i) => {
                self.objects[i as usize].object = Some(o);
                i
            }
            None => {
                let i = u32::try_from(self.objects.len())
                    .ok()
                    .filter(|i| *i < u32::MAX)
                    .ok_or(HeapStop::Fault("heap limit"))?;
                self.objects.push(Slot {
                    // From 1: a small integer is then never a handle.
                    generation: 1,
                    object: Some(o),
                });
                i
            }
        };
        Ok((u64::from(self.objects[i as usize].generation) << 32) | (u64::from(i) + 1))
    }

    fn get(&self, h: u64) -> Result<&Object, HeapStop> {
        slot_of(h)
            .and_then(|i| self.objects.get(i))
            .filter(|s| u64::from(s.generation) == h >> 32)
            .and_then(|s| s.object.as_ref())
            .ok_or(HeapStop::Fault("invalid object handle"))
    }

    fn get_mut(&mut self, h: u64) -> Result<&mut Object, HeapStop> {
        slot_of(h)
            .and_then(|i| self.objects.get_mut(i))
            .filter(|s| u64::from(s.generation) == h >> 32)
            .and_then(|s| s.object.as_mut())
            .ok_or(HeapStop::Fault("invalid object handle"))
    }

    /// No collection is wanted until the next [`Heap::collect`]: for an
    /// engine that cannot name all its roots while code runs. The heap limit
    /// still applies.
    pub fn defer_collection(&mut self) {
        self.next_collect = usize::MAX;
    }

    /// Whether enough was allocated for a collection to be worth it.
    pub fn wants_collect(&self) -> bool {
        self.bytes > self.next_collect
    }

    /// Bytes charged to the run: the live objects at the last collection plus
    /// what was allocated since.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Objects not yet freed.
    pub fn live_objects(&self) -> usize {
        self.objects.len() - self.objects.iter().filter(|s| s.object.is_none()).count()
    }

    /// Free every object that no word of `roots`, directly or through other
    /// objects, names. Only call it between two heap operations: an object an
    /// operation is still building has no root.
    ///
    /// The scan is conservative: a root or element that merely looks like a
    /// live handle keeps that object. `roots` must yield every word of the
    /// engine that may hold a handle.
    pub fn collect(&mut self, roots: impl IntoIterator<Item = u64>) {
        let started = self.log.then(std::time::Instant::now);
        let mut marked = vec![false; self.objects.len()];
        let mut pending = Vec::new();
        for w in roots {
            self.mark(w, &mut marked, &mut pending);
        }
        while let Some(i) = pending.pop() {
            if let Some(o) = &self.objects[i].object {
                for w in o.words() {
                    self.mark(w, &mut marked, &mut pending);
                }
            }
        }
        let mut live = 0;
        for (i, (slot, marked)) in self.objects.iter_mut().zip(marked).enumerate() {
            let Some(o) = &slot.object else { continue };
            if marked {
                live += o.footprint();
                continue;
            }
            slot.object = None;
            // A slot at the last generation is retired, never reused.
            if slot.generation < u32::MAX {
                slot.generation += 1;
                self.free.push(i as u32);
            }
        }
        // The 128-bit key table does not keep its vectors alive.
        let mut keys = std::mem::take(&mut self.wide_keys);
        keys.retain(|_, h| self.get(*h).is_ok());
        self.wide_keys = keys;
        self.bytes = live;
        let headroom = (HEAP_LIMIT.saturating_sub(live) / 2).max(self.min_bytes);
        self.next_collect = live + live.max(self.min_bytes).min(headroom);
        if let Some(started) = started {
            eprintln!(
                "[ravum] gc: pause_us={} live_bytes={live} live_objects={} slots={}",
                started.elapsed().as_micros(),
                self.live_objects(),
                self.objects.len()
            );
        }
    }

    fn mark(&self, w: u64, marked: &mut [bool], pending: &mut Vec<usize>) {
        if self.get(w).is_ok() {
            if let Some(i) = slot_of(w) {
                if !std::mem::replace(&mut marked[i], true) {
                    pending.push(i);
                }
            }
        }
    }

    pub fn str(&self, h: u64) -> Result<&str, HeapStop> {
        match self.get(h)? {
            Object::Str(s) => Ok(s),
            _ => Err(HeapStop::Fault("not a string")),
        }
    }

    /// Snapshot a vector of scalar words for a typed host operation. The
    /// lowering supplies the element type; the heap checks the object kind.
    pub fn vec_i64(&self, h: u64) -> Result<Vec<i64>, HeapStop> {
        match self.get(h)? {
            Object::Vec(words) => {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(words.len())
                    .map_err(|_| HeapStop::Fault("host vector allocation failed"))?;
                values.extend(words.iter().map(|&word| word as i64));
                Ok(values)
            }
            _ => Err(HeapStop::Fault("not a vector")),
        }
    }

    /// Return the scalar's raw bits and a message handle (zero on success).
    /// Invalid handles and heap exhaustion are runtime faults, not parse errors.
    pub fn str_parse(&mut self, h: u64, ty: crate::ir::Ty) -> Result<(u64, u64), HeapStop> {
        use crate::ir::Ty;
        use ravum_lang_sema::number_parse::{rv_parse_f64, rv_parse_i64};

        let text = self.str(h)?;
        let parsed = match ty {
            Ty::I64 => rv_parse_i64(text).map(|n| n as u64),
            Ty::F64 => rv_parse_f64(text).map(f64::to_bits),
            _ => return Err(HeapStop::Fault("invalid string parse type")),
        };
        match parsed {
            Ok(value) => Ok((value, 0)),
            Err(message) => Ok((0, self.text(message)?)),
        }
    }

    fn str_mut(&mut self, h: u64) -> Result<&mut String, HeapStop> {
        match self.get_mut(h)? {
            Object::Str(s) => Ok(s),
            _ => Err(HeapStop::Fault("not a string")),
        }
    }

    fn vec(&self, h: u64) -> Result<&Vec<u64>, HeapStop> {
        match self.get(h)? {
            Object::Vec(v) => Ok(v),
            _ => Err(HeapStop::Fault("not a vector")),
        }
    }

    fn vec_mut(&mut self, h: u64) -> Result<&mut Vec<u64>, HeapStop> {
        match self.get_mut(h)? {
            Object::Vec(v) => Ok(v),
            _ => Err(HeapStop::Fault("not a vector")),
        }
    }

    /// One heap operation; `a`, `b` are raw 64-bit operands. Returns the raw
    /// result (0 when the operation has none).
    pub fn op(&mut self, op: crate::ir::HeapOp, a: u64, b: u64) -> Result<u64, HeapStop> {
        use crate::ir::HeapOp::*;
        Ok(match op {
            StrNew => self.alloc(Object::Str(String::new()))?,
            StrClone => {
                self.fits_object(self.str(a)?.len())?;
                let s = self.str(a)?.to_string();
                self.alloc(Object::Str(s))?
            }
            StrPush => {
                self.charge(self.str(b)?.len())?;
                let add = self.str(b)?.to_string();
                self.str_mut(a)?.push_str(&add);
                0
            }
            StrLen => self.str(a)?.len() as u64,
            StrEq => (self.str(a)? == self.str(b)?) as u64,
            VecNew => self.alloc(Object::Vec(Vec::new()))?,
            VecPush => {
                self.charge(8)?;
                self.vec_mut(a)?.push(b);
                0
            }
            VecLen => self.vec(a)?.len() as u64,
            VecGet => {
                let v = self.vec(a)?;
                *v.get(b as usize).ok_or(HeapStop::IndexOutOfBounds {
                    len: v.len() as u64,
                    index: b,
                })?
            }
            VecClone => {
                self.fits_object(self.vec(a)?.len() * 8)?;
                let v = self.vec(a)?.clone();
                self.alloc(Object::Vec(v))?
            }
            MapNew => {
                let kind = MapKind::from_code(a).ok_or(HeapStop::Fault("invalid map kind"))?;
                self.alloc(Object::Map(kind, Default::default()))?
            }
            ArenaNew => {
                let id = self.next_arena()?;
                self.alloc(Object::Arena(Arena {
                    id,
                    slots: Vec::new(),
                    free: Default::default(),
                    len: 0,
                }))?
            }
            ArenaInsert => {
                // STD-21.5: the smallest free slot, else a new one. Only a
                // new slot is allocated memory: reusing a freed slot is not
                // charged (a long run of insert/remove stays within the heap
                // limit, as on the rustc path).
                let reuse = self.arena(a)?.free.first().copied();
                if reuse.is_none() {
                    if self.arena(a)?.slots.len() as u64 > ARENA_SLOT_MAX {
                        return Err(HeapStop::Panic("arena is full"));
                    }
                    self.charge(16)?;
                }
                let ar = self.arena_mut(a)?;
                let slot = match reuse {
                    Some(s) => {
                        ar.free.remove(&s);
                        s
                    }
                    None => {
                        ar.slots.push((0, None));
                        ar.slots.len() as u64 - 1
                    }
                };
                ar.slots[slot as usize].1 = Some(b);
                ar.len += 1;
                pack_handle(ar.id, slot, ar.slots[slot as usize].0)
            }
            MapLen if self.is_arena(a) => self.arena(a)?.len as u64,
            MapKeys if self.is_arena(a) => {
                let v: Vec<u64> = self.arena(a)?.live_entries().map(|e| e.0).collect();
                self.alloc(Object::Vec(v))?
            }
            MapVals if self.is_arena(a) => {
                let v: Vec<u64> = self.arena(a)?.live_entries().map(|e| e.1).collect();
                self.alloc(Object::Vec(v))?
            }
            MapSetVals if self.is_arena(a) => {
                let v = self.vec(b)?.clone();
                let ar = self.arena_mut(a)?;
                if ar.len != v.len() {
                    return Err(HeapStop::Fault("arena values of a different length"));
                }
                for (slot, x) in ar.slots.iter_mut().filter_map(|s| s.1.as_mut()).zip(v) {
                    *slot = x;
                }
                0
            }
            MapClone if self.is_arena(a) => {
                // STD-21.8: same slots and generations, a new identifier.
                let mut copy = self.arena(a)?.clone();
                copy.id = self.next_arena()?;
                self.alloc(Object::Arena(copy))?
            }
            MapLen => self.map(a)?.1.len() as u64,
            MapKeys => {
                // A fresh vector of the keys in order; text keys are fresh
                // strings (the map keeps its own).
                let (kind, m) = self.map(a)?;
                let keys: Vec<MapKey> = m.keys().cloned().collect();
                let mut words = Vec::with_capacity(keys.len());
                for k in keys {
                    words.push(match (kind, k) {
                        (_, MapKey::Signed(x)) => x as u64,
                        (_, MapKey::Unsigned(x)) => x,
                        (_, MapKey::Text(t)) => self.text(&t)?,
                        (_, MapKey::Signed128(x)) => self.wide_key(x as u128)?,
                        (_, MapKey::Unsigned128(x)) => self.wide_key(x)?,
                    });
                }
                self.alloc(Object::Vec(words))?
            }
            MapVals => {
                let v: Vec<u64> = self.map(a)?.1.values().copied().collect();
                self.alloc(Object::Vec(v))?
            }
            MapSetVals => {
                // The values of map `a`, in key order, become those of vector
                // `b` (same length, checked).
                let v = self.vec(b)?.clone();
                let m = self.map_mut(a)?;
                if m.len() != v.len() {
                    return Err(HeapStop::Fault("map values of a different length"));
                }
                for (slot, x) in m.values_mut().zip(v) {
                    *slot = x;
                }
                0
            }
            MapClone => {
                let (kind, m) = self.map(a)?;
                let m = m.clone();
                self.alloc(Object::Map(kind, m))?
            }
            StrFind => {
                let (h, n) = (self.str(a)?, self.str(b)?);
                h.find(n).map_or(u64::MAX, |i| i as u64)
            }
            StrStartsWith => self.str(a)?.starts_with(self.str(b)?) as u64,
            StrEndsWith => self.str(a)?.ends_with(self.str(b)?) as u64,
            StrSplit => {
                let (h, sep) = (self.str(a)?, self.str(b)?);
                if sep.is_empty() {
                    return Err(HeapStop::Fault("empty separator"));
                }
                // Every part and the vector naming them, before the first.
                let (count, total) = h
                    .split(sep)
                    .fold((0usize, 0usize), |(n, len), t| (n + 1, len + t.len()));
                let per_part = std::mem::size_of::<Slot>() + 8;
                self.fits_object(total.saturating_add(count.saturating_mul(per_part)))?;
                let (h, sep) = (h.to_string(), sep.to_string());
                let mut words = Vec::with_capacity(count);
                for t in h.split(&sep) {
                    words.push(self.text(t)?);
                }
                self.alloc(Object::Vec(words))?
            }
            StrTail => {
                let t = self
                    .str(a)?
                    .get(b as usize..)
                    .ok_or(HeapStop::Fault("string index not on a char boundary"))?;
                self.fits_object(t.len())?;
                let t = t.to_string();
                self.text(&t)?
            }
            StrTruncate => {
                let h = self.str_mut(a)?;
                if b as usize > h.len() || !h.is_char_boundary(b as usize) {
                    return Err(HeapStop::Fault("string index not on a char boundary"));
                }
                h.truncate(b as usize);
                0
            }
            StrChars => {
                self.fits_object(self.str(a)?.chars().count().saturating_mul(8))?;
                let v: Vec<u64> = self.str(a)?.chars().map(|c| c as u64).collect();
                self.alloc(Object::Vec(v))?
            }
            StrIsCharBoundary => {
                let h = self.str(a)?;
                (usize::try_from(b).is_ok_and(|i| h.is_char_boundary(i))) as u64
            }
            StrPushChar => {
                let c = scalar(b)?;
                self.charge(c.len_utf8())?;
                self.str_mut(a)?.push(c);
                0
            }
            StrOfChar => {
                let c = scalar(a)?;
                self.text(c.encode_utf8(&mut [0; 4]))?
            }
            StrTrim => {
                self.fits_object(self.str(a)?.trim().len())?;
                let trimmed = self.str(a)?.trim().to_string();
                self.text(&trimmed)?
            }
            WideKey => self.wide_key((u128::from(b) << 64) | u128::from(a))?,
            VecSort => {
                use crate::ir::SortKey;
                let key = *SortKey::ALL
                    .get(b as usize)
                    .ok_or(HeapStop::Fault("unknown sort key"))?;
                let mut v = self.vec(a)?.clone();
                match key {
                    SortKey::Signed => v.sort_by_key(|w| *w as i64),
                    SortKey::Unsigned => v.sort(),
                    SortKey::F32 => v.sort_by(|x, y| {
                        float_order(f32::from_bits(*x as u32), f32::from_bits(*y as u32))
                    }),
                    SortKey::F64 => {
                        v.sort_by(|x, y| float_order(f64::from_bits(*x), f64::from_bits(*y)))
                    }
                    SortKey::Text => {
                        let mut keys = Vec::with_capacity(v.len());
                        for h in &v {
                            keys.push((self.str(*h)?, *h));
                        }
                        keys.sort_by_key(|k| k.0);
                        v = keys.into_iter().map(|k| k.1).collect();
                    }
                    SortKey::Signed128 | SortKey::Unsigned128 => {
                        let mut keys = Vec::with_capacity(v.len());
                        for h in &v {
                            keys.push((self.wide(*h)?, *h));
                        }
                        if key == SortKey::Signed128 {
                            keys.sort_by_key(|k| k.0 as i128);
                        } else {
                            keys.sort_by_key(|k| k.0);
                        }
                        v = keys.into_iter().map(|k| k.1).collect();
                    }
                }
                *self.vec_mut(a)? = v;
                0
            }
            VecInsertLast => {
                let v = self.vec_mut(a)?;
                let len = v.len().saturating_sub(1) as u64;
                if b > len {
                    return Err(HeapStop::IndexOutOfBounds { len, index: b });
                }
                v[b as usize..].rotate_right(1);
                0
            }
            VecRemove => {
                let v = self.vec_mut(a)?;
                if b >= v.len() as u64 {
                    return Err(HeapStop::IndexOutOfBounds {
                        len: v.len() as u64,
                        index: b,
                    });
                }
                v.remove(b as usize)
            }
            VecClear => {
                self.vec_mut(a)?.clear();
                0
            }
            StrToLower => {
                let chars = self.str(a)?.chars().flat_map(char::to_lowercase);
                self.fits_object(chars.map(char::len_utf8).sum())?;
                let lowered = self.str(a)?.to_lowercase();
                self.text(&lowered)?
            }
            StrToUpper => {
                let chars = self.str(a)?.chars().flat_map(char::to_uppercase);
                self.fits_object(chars.map(char::len_utf8).sum())?;
                let upper = self.str(a)?.to_uppercase();
                self.text(&upper)?
            }
            StrJoin => {
                let sep = self.str(b)?;
                let parts = self.vec(a)?;
                let mut len = sep.len().saturating_mul(parts.len().saturating_sub(1));
                for w in parts {
                    len = len.saturating_add(self.str(*w)?.len());
                }
                self.fits_object(len)?;
                let mut out = String::with_capacity(len);
                for (i, w) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(sep);
                    }
                    out.push_str(self.str(*w)?);
                }
                self.alloc(Object::Str(out))?
            }
            Replace => {
                // `b` was moved into the assignment: take its contents
                // (no new allocation, nothing charged) and leave it empty.
                let empty = match self.get(b)? {
                    Object::Str(_) => Object::Str(String::new()),
                    Object::Vec(_) => Object::Vec(Vec::new()),
                    Object::Map(k, _) => Object::Map(*k, Default::default()),
                    Object::Arena(_) => Object::Arena(Arena {
                        id: 0,
                        slots: Vec::new(),
                        free: Default::default(),
                        len: 0,
                    }),
                };
                if std::mem::discriminant(self.get(a)?) != std::mem::discriminant(&empty) {
                    return Err(HeapStop::Fault("replace between different kinds"));
                }
                let o = std::mem::replace(self.get_mut(b)?, empty);
                *self.get_mut(a)? = o;
                0
            }
        })
    }

    /// STD-9.8: replace all non-overlapping occurrences. Rust's `str::replace`
    /// also defines empty-pattern insertion between Unicode scalar values.
    pub fn str_replace(&mut self, h: u64, from: u64, to: u64) -> Result<u64, HeapStop> {
        let (text, from, to) = (self.str(h)?, self.str(from)?, self.str(to)?);
        let count = text.matches(from).count();
        let len = (text.len() - count * from.len()).saturating_add(count.saturating_mul(to.len()));
        self.fits_object(len)?;
        let out = text.replace(from, to);
        self.alloc(Object::Str(out))
    }

    /// `VecSet`: three operands.
    pub fn vec_set(&mut self, h: u64, i: u64, x: u64) -> Result<(), HeapStop> {
        let v = self.vec_mut(h)?;
        let len = v.len() as u64;
        let slot = v
            .get_mut(i as usize)
            .ok_or(HeapStop::IndexOutOfBounds { len, index: i })?;
        *slot = x;
        Ok(())
    }

    /// `VecPop` into an `Option`: `(present, value)`.
    pub fn vec_pop(&mut self, h: u64) -> Result<(bool, u64), HeapStop> {
        Ok(match self.vec_mut(h)?.pop() {
            Some(x) => (true, x),
            None => (false, 0),
        })
    }

    fn map(&self, h: u64) -> Result<(MapKind, &std::collections::BTreeMap<MapKey, u64>), HeapStop> {
        match self.get(h)? {
            Object::Map(k, m) => Ok((*k, m)),
            _ => Err(HeapStop::Fault("not a map")),
        }
    }

    fn map_mut(
        &mut self,
        h: u64,
    ) -> Result<&mut std::collections::BTreeMap<MapKey, u64>, HeapStop> {
        match self.get_mut(h)? {
            Object::Map(_, m) => Ok(m),
            _ => Err(HeapStop::Fault("not a map")),
        }
    }

    fn is_arena(&self, h: u64) -> bool {
        matches!(self.get(h), Ok(Object::Arena(_)))
    }

    fn arena(&self, h: u64) -> Result<&Arena, HeapStop> {
        match self.get(h)? {
            Object::Arena(a) => Ok(a),
            _ => Err(HeapStop::Fault("not an arena")),
        }
    }

    fn arena_mut(&mut self, h: u64) -> Result<&mut Arena, HeapStop> {
        match self.get_mut(h)? {
            Object::Arena(a) => Ok(a),
            _ => Err(HeapStop::Fault("not an arena")),
        }
    }

    /// STD-21.5 / STD-21.9: the next arena identifier of this run.
    fn next_arena(&mut self) -> Result<u64, HeapStop> {
        if self.arenas >= ARENA_ID_MAX {
            return Err(HeapStop::Panic("too many arenas in this run"));
        }
        self.arenas += 1;
        Ok(self.arenas)
    }

    /// The key of `map` that raw word `w` stands for.
    fn key(&self, map: u64, w: u64) -> Result<MapKey, HeapStop> {
        Ok(match self.map(map)?.0 {
            MapKind::Signed => MapKey::Signed(w as i64),
            MapKind::Unsigned => MapKey::Unsigned(w),
            MapKind::Text => MapKey::Text(self.str(w)?.to_string()),
            MapKind::Signed128 => MapKey::Signed128(self.wide(w)? as i128),
            MapKind::Unsigned128 => MapKey::Unsigned128(self.wide(w)?),
        })
    }

    /// `MapGet`: `(present, value)` (value 0 when absent).
    pub fn map_get(&self, h: u64, k: u64) -> Result<(bool, u64), HeapStop> {
        if self.is_arena(h) {
            // STD-21.3: a stale or foreign handle is absent.
            let ar = self.arena(h)?;
            return Ok(match ar.live(k) {
                Some(i) => (true, ar.slots[i].1.unwrap_or(0)),
                None => (false, 0),
            });
        }
        let key = self.key(h, k)?;
        Ok(match self.map(h)?.1.get(&key) {
            Some(v) => (true, *v),
            None => (false, 0),
        })
    }

    /// `MapInsert`: inserts or replaces; `(present, old value)`.
    pub fn map_insert(&mut self, h: u64, k: u64, v: u64) -> Result<(bool, u64), HeapStop> {
        if self.is_arena(h) {
            // On an arena: write back into a live slot (a `get_mut` view);
            // a stale handle changes nothing.
            let ar = self.arena_mut(h)?;
            return Ok(match ar.live(k) {
                Some(i) => (true, ar.slots[i].1.replace(v).unwrap_or(0)),
                None => (false, 0),
            });
        }
        let key = self.key(h, k)?;
        // Only a new entry allocates; replacing a value does not (as on the
        // rustc path, where a long run of replacements never grows memory).
        if !self.map(h)?.1.contains_key(&key) {
            let extra = match &key {
                MapKey::Text(t) => t.len(),
                MapKey::Signed128(_) | MapKey::Unsigned128(_) => 16,
                _ => 0,
            };
            self.charge(24 + extra)?;
        }
        Ok(match self.map_mut(h)?.insert(key, v) {
            Some(old) => (true, old),
            None => (false, 0),
        })
    }

    /// `MapRemove`: `(present, old value)`.
    pub fn map_remove(&mut self, h: u64, k: u64) -> Result<(bool, u64), HeapStop> {
        if self.is_arena(h) {
            // STD-21.4: the generation goes up; the last one retires the slot.
            let ar = self.arena_mut(h)?;
            let Some(i) = ar.live(k) else {
                return Ok((false, 0));
            };
            let old = ar.slots[i].1.take().unwrap_or(0);
            ar.len -= 1;
            ar.slots[i].0 += 1;
            if ar.slots[i].0 < ARENA_GEN_MAX {
                ar.free.insert(i as u64);
            }
            return Ok((true, old));
        }
        let key = self.key(h, k)?;
        Ok(match self.map_mut(h)?.remove(&key) {
            Some(old) => (true, old),
            None => (false, 0),
        })
    }

    /// The handle standing for the 128-bit key `x`: equal keys share it, so
    /// looking a key up again allocates nothing.
    pub fn wide_key(&mut self, x: u128) -> Result<u64, HeapStop> {
        let words = (x as u64, (x >> 64) as u64);
        if let Some(h) = self.wide_keys.get(&words) {
            return Ok(*h);
        }
        let h = self.alloc(Object::Vec(vec![words.0, words.1]))?;
        self.wide_keys.insert(words, h);
        Ok(h)
    }

    fn wide(&self, h: u64) -> Result<u128, HeapStop> {
        match self.vec(h)?[..] {
            [lo, hi] => Ok((u128::from(hi) << 64) | u128::from(lo)),
            _ => Err(HeapStop::Fault("not a 128-bit key")),
        }
    }

    /// A new string holding `text`.
    pub fn text(&mut self, text: &str) -> Result<u64, HeapStop> {
        self.fits_object(text.len())?;
        self.alloc(Object::Str(text.to_string()))
    }
}

/// STD-10.9: numbers ascending, `-0.0` equal to `0.0`, every NaN after them.
fn float_order<T: PartialOrd>(a: T, b: T) -> std::cmp::Ordering {
    // Only a NaN is not comparable with itself.
    let nan = |x: &T| x.partial_cmp(x).is_none();
    a.partial_cmp(&b).unwrap_or_else(|| nan(&a).cmp(&nan(&b)))
}

/// The `char` a word holds (IR v1.9). A word that is not a Unicode scalar
/// value is a fault: the checker and the lowering only produce scalars.
fn scalar(w: u64) -> Result<char, HeapStop> {
    u32::try_from(w)
        .ok()
        .and_then(char::from_u32)
        .ok_or(HeapStop::Fault("not a char"))
}
