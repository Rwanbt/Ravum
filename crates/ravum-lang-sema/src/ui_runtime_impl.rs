// This file is included by `ravum_lang_sema::ui_runtime` and embedded verbatim
// in generated Rust programs. Keep it self-contained and free of inner attributes.

pub const RV_UI_ARENA_ID: u64 = 1;
pub const RV_UI_SLOT_MAX: u32 = (1 << 20) - 1;
pub const RV_UI_GENERATION_MAX: u32 = (1 << 24) - 1;
pub const RV_UI_MAX_EVENTS: usize = 1_000_000;
pub const RV_UI_MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;
/// Debug escaping can expand text sixfold; cap the canonical snapshot well
/// below the IR run-heap limit so publication, interpreter and JIT agree.
pub const RV_UI_MAX_SNAPSHOT_BYTES: usize = 128 * 1024 * 1024;
/// Cumulative accounting budget for snapshots returned during one queue
/// transaction. Each call reserves its payload plus heap/container overhead;
/// together with the 64 MiB text budget this stays below the IR run-heap limit.
pub const RV_UI_MAX_TOTAL_SNAPSHOT_BYTES: usize = 128 * 1024 * 1024;
/// One `Object::Str` (32 B), one map entry (24 B), one map object (32 B), and
/// rounding headroom. This is charged per returned snapshot, not per payload.
pub const RV_UI_SNAPSHOT_HEAP_OVERHEAD: usize = 96;
/// A transaction is a view/update boundary, not a bulk serialization stream.
/// The count bound also stops tiny snapshots from creating unbounded objects.
pub const RV_UI_MAX_SNAPSHOTS: usize = 1024;

const RV_UI_ARENA_SHIFT: u32 = 44;
const RV_UI_SLOT_SHIFT: u32 = 24;
const RV_UI_SLOT_MASK: u64 = (1 << 20) - 1;
const RV_UI_GENERATION_MASK: u64 = (1 << 24) - 1;

/// Fixed, backend-independent UI failures. Codes are part of the IR/JIT fault
/// contract; messages are exactly the text reported after the `panic: ` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiError {
    InvalidHandle,
    StaleHandle,
    ArenaFull,
    GenerationExhausted,
    EventLimit,
    TextLimit,
    NoCurrentNode,
    NotCurrentNode,
    RootAlreadyActive,
    NodeAlreadyOpen,
    UnbalancedStack,
    InvalidDirection,
    InvalidLengthProperty,
    InvalidLengthKind,
    InvalidStyleProperty,
    InvalidNumericValue,
    SnapshotLimit,
}

impl UiError {
    pub const fn code(self) -> u32 {
        match self {
            Self::InvalidHandle => 1,
            Self::StaleHandle => 2,
            Self::ArenaFull => 3,
            Self::GenerationExhausted => 4,
            Self::EventLimit => 5,
            Self::TextLimit => 6,
            Self::NoCurrentNode => 7,
            Self::NotCurrentNode => 8,
            Self::RootAlreadyActive => 9,
            Self::NodeAlreadyOpen => 10,
            Self::UnbalancedStack => 11,
            Self::InvalidDirection => 12,
            Self::InvalidLengthProperty => 13,
            Self::InvalidLengthKind => 14,
            Self::InvalidStyleProperty => 15,
            Self::InvalidNumericValue => 16,
            Self::SnapshotLimit => 17,
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidHandle => "ui: invalid node handle",
            Self::StaleHandle => "ui: stale node handle",
            Self::ArenaFull => "ui: node arena is full",
            Self::GenerationExhausted => "ui: node generation is exhausted",
            Self::EventLimit => "ui: event limit exceeded",
            Self::TextLimit => "ui: text limit exceeded",
            Self::NoCurrentNode => "ui: no current node",
            Self::NotCurrentNode => "ui: event target is not the current node",
            Self::RootAlreadyActive => "ui: a root node is already active",
            Self::NodeAlreadyOpen => "ui: node is already open",
            Self::UnbalancedStack => "ui: unbalanced UI event stack",
            Self::InvalidDirection => "ui: invalid UI direction",
            Self::InvalidLengthProperty => "ui: invalid UI length property",
            Self::InvalidLengthKind => "ui: invalid UI length kind",
            Self::InvalidStyleProperty => "ui: invalid UI style property",
            Self::InvalidNumericValue => "ui: invalid UI numeric value",
            Self::SnapshotLimit => "ui: snapshot limit exceeded",
        }
    }

    pub const fn from_code(code: u32) -> Option<&'static str> {
        Some(match code {
            1 => "ui: invalid node handle",
            2 => "ui: stale node handle",
            3 => "ui: node arena is full",
            4 => "ui: node generation is exhausted",
            5 => "ui: event limit exceeded",
            6 => "ui: text limit exceeded",
            7 => "ui: no current node",
            8 => "ui: event target is not the current node",
            9 => "ui: a root node is already active",
            10 => "ui: node is already open",
            11 => "ui: unbalanced UI event stack",
            12 => "ui: invalid UI direction",
            13 => "ui: invalid UI length property",
            14 => "ui: invalid UI length kind",
            15 => "ui: invalid UI style property",
            16 => "ui: invalid UI numeric value",
            17 => "ui: snapshot limit exceeded",
            _ => return None,
        })
    }
}

impl std::fmt::Display for UiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for UiError {}

/// Owned UI event stream. Floating-point values are stored as bits so event
/// equality is total and deterministic, including NaN and signed zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEvent {
    Begin { key: u64 },
    Dir { key: u64, dir: u32 },
    Len {
        key: u64,
        prop: u32,
        kind: u32,
        value_bits: u32,
    },
    Style {
        key: u64,
        prop: u32,
        value_bits: u32,
    },
    Text { key: u64, text: String },
    End { key: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UiSlot {
    generation: u32,
    key: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UiFrame {
    handle: u64,
    key: u64,
}

/// Bounded deterministic UI queue shared by publication, interpreter and JIT.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiQueue {
    slots: Vec<UiSlot>,
    live: std::collections::BTreeMap<u64, u64>,
    free: std::collections::BTreeSet<u32>,
    events: Vec<UiEvent>,
    stack: Vec<UiFrame>,
    open: std::collections::BTreeMap<u64, u64>,
    root_active: bool,
    text_bytes: usize,
    snapshot_bytes: usize,
    snapshot_count: usize,
}

impl UiQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn events(&self) -> &[UiEvent] {
        &self.events
    }

    pub fn take_events(&mut self) -> Vec<UiEvent> {
        self.text_bytes = 0;
        std::mem::take(&mut self.events)
    }

    /// Clear all logical state while retaining the allocated vector capacity.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.live.clear();
        self.free.clear();
        self.events.clear();
        self.stack.clear();
        self.open.clear();
        self.root_active = false;
        self.text_bytes = 0;
        self.snapshot_bytes = 0;
        self.snapshot_count = 0;
    }

    pub fn reset(&mut self) {
        self.clear();
    }

    fn pack(slot: u32, generation: u32) -> u64 {
        (RV_UI_ARENA_ID << RV_UI_ARENA_SHIFT)
            | ((slot as u64) << RV_UI_SLOT_SHIFT)
            | generation as u64
    }

    fn unpack(handle: u64) -> Result<(u32, u32), UiError> {
        if handle >> RV_UI_ARENA_SHIFT != RV_UI_ARENA_ID {
            return Err(UiError::InvalidHandle);
        }
        let slot = ((handle >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK) as u32;
        let generation = (handle & RV_UI_GENERATION_MASK) as u32;
        Ok((slot, generation))
    }

    fn live_index(&self, handle: u64) -> Result<usize, UiError> {
        let (slot, generation) = Self::unpack(handle)?;
        let index = slot as usize;
        if index >= self.slots.len() {
            return Err(UiError::StaleHandle);
        }
        let entry = &self.slots[index];
        if entry.generation != generation || entry.key.is_none() {
            return Err(UiError::StaleHandle);
        }
        Ok(index)
    }

    fn live_key(&self, handle: u64) -> Result<u64, UiError> {
        let index = self.live_index(handle)?;
        Ok(self.slots[index].key.expect("a live slot has a key"))
    }

    /// Allocate a stable key, or return its existing live handle unchanged.
    pub fn node(&mut self, key: u64) -> Result<u64, UiError> {
        if let Some(handle) = self.live.get(&key) {
            return Ok(*handle);
        }
        let mut reusable = None;
        while let Some(&slot) = self.free.first() {
            self.free.pop_first();
            if self.slots[slot as usize].generation < RV_UI_GENERATION_MAX {
                reusable = Some(slot);
                break;
            }
            // Permanently retired slots are not reusable, but they must not
            // hide another free slot or remaining arena capacity.
        }
        let slot = if let Some(slot) = reusable {
            self.slots[slot as usize].key = Some(key);
            slot
        } else {
            if self.slots.len() as u64 > RV_UI_SLOT_MAX as u64 {
                return Err(UiError::ArenaFull);
            }
            let slot = self.slots.len() as u32;
            self.slots.push(UiSlot {
                generation: 0,
                key: Some(key),
            });
            slot
        };
        let handle = Self::pack(slot, self.slots[slot as usize].generation);
        self.live.insert(key, handle);
        Ok(handle)
    }

    /// Retire a live node. Stale and foreign handles return `false`; a slot at
    /// the maximum generation is permanently retired instead of being reused.
    pub fn retire(&mut self, handle: u64) -> Result<bool, UiError> {
        let index = match self.live_index(handle) {
            Ok(index) => index,
            Err(UiError::InvalidHandle | UiError::StaleHandle) => return Ok(false),
            Err(error) => return Err(error),
        };
        let slot = ((handle >> RV_UI_SLOT_SHIFT) & RV_UI_SLOT_MASK) as u32;
        let key = self.slots[index].key.take().expect("a live slot has a key");
        self.live.remove(&key);
        if self.slots[index].generation < RV_UI_GENERATION_MAX {
            self.slots[index].generation += 1;
            self.free.insert(slot);
        }
        Ok(true)
    }

    fn ensure_event_capacity(&self) -> Result<(), UiError> {
        if self.events.len() >= RV_UI_MAX_EVENTS {
            Err(UiError::EventLimit)
        } else {
            Ok(())
        }
    }

    fn current_key(&self, handle: u64) -> Result<u64, UiError> {
        let key = self.live_key(handle)?;
        match self.stack.last() {
            Some(frame) if frame.handle == handle && frame.key == key => Ok(key),
            Some(_) => Err(UiError::NotCurrentNode),
            None => Err(UiError::NoCurrentNode),
        }
    }

    pub fn begin(&mut self, handle: u64) -> Result<(), UiError> {
        let key = self.live_key(handle)?;
        if self.open.contains_key(&key) {
            return Err(UiError::NodeAlreadyOpen);
        }
        if self.stack.is_empty() && self.root_active {
            return Err(UiError::RootAlreadyActive);
        }
        self.ensure_event_capacity()?;
        let is_root = self.stack.is_empty();
        self.events.push(UiEvent::Begin { key });
        self.stack.push(UiFrame { handle, key });
        self.open.insert(key, handle);
        if is_root {
            self.root_active = true;
        }
        Ok(())
    }

    pub fn dir(&mut self, handle: u64, dir: u32) -> Result<(), UiError> {
        let key = self.current_key(handle)?;
        if dir > 1 {
            return Err(UiError::InvalidDirection);
        }
        self.ensure_event_capacity()?;
        self.events.push(UiEvent::Dir { key, dir });
        Ok(())
    }

    pub fn len(
        &mut self,
        handle: u64,
        prop: u32,
        kind: u32,
        value: f32,
    ) -> Result<(), UiError> {
        let key = self.current_key(handle)?;
        if prop > 1 {
            return Err(UiError::InvalidLengthProperty);
        }
        if kind > 2 {
            return Err(UiError::InvalidLengthKind);
        }
        if !value.is_finite() || value < 0.0 {
            return Err(UiError::InvalidNumericValue);
        }
        self.ensure_event_capacity()?;
        self.events.push(UiEvent::Len {
            key,
            prop,
            kind,
            value_bits: value.to_bits(),
        });
        Ok(())
    }

    pub fn style(&mut self, handle: u64, prop: u32, value: f32) -> Result<(), UiError> {
        let key = self.current_key(handle)?;
        let valid = match prop {
            0 | 1 => value.is_finite() && value >= 0.0,
            2 | 3 => value.is_finite(),
            4 | 5 => {
                let bits = value.to_bits();
                bits == 0 || bits == 1.0f32.to_bits()
            }
            _ => return Err(UiError::InvalidStyleProperty),
        };
        if !valid {
            return Err(UiError::InvalidNumericValue);
        }
        self.ensure_event_capacity()?;
        self.events.push(UiEvent::Style {
            key,
            prop,
            value_bits: value.to_bits(),
        });
        Ok(())
    }

    pub fn text(&mut self, handle: u64, text: &str) -> Result<(), UiError> {
        let key = self.current_key(handle)?;
        self.ensure_event_capacity()?;
        let total = self
            .text_bytes
            .checked_add(text.len())
            .filter(|total| *total <= RV_UI_MAX_TEXT_BYTES)
            .ok_or(UiError::TextLimit)?;
        let owned = text.to_string();
        self.text_bytes = total;
        self.events.push(UiEvent::Text { key, text: owned });
        Ok(())
    }

    pub fn end(&mut self, handle: u64) -> Result<(), UiError> {
        let key = self.current_key(handle)?;
        self.ensure_event_capacity()?;
        self.events.push(UiEvent::End { key });
        self.stack.pop();
        self.open.remove(&key);
        Ok(())
    }

    /// Validate that every opened node was closed. An unused queue is valid.
    pub fn finish(&self) -> Result<(), UiError> {
        if self.stack.is_empty() {
            Ok(())
        } else {
            Err(UiError::UnbalancedStack)
        }
    }

    fn decimal_len(mut value: u64) -> usize {
        let mut len = 1;
        while value >= 10 {
            value /= 10;
            len += 1;
        }
        len
    }

    /// Byte length of Rust's `str::Debug` payload, without allocating an
    /// escaped copy. `char::escape_debug` differs from `str::Debug` only for
    /// the apostrophe, which string debugging leaves literal.
    fn debug_text_len(text: &str) -> usize {
        2 + text
            .chars()
            .map(|c| {
                if c == '\'' {
                    1
                } else {
                    c.escape_debug().map(char::len_utf8).sum::<usize>()
                }
            })
            .sum::<usize>()
    }

    fn snapshot_add(total: usize, extra: usize, limit: usize) -> Result<usize, UiError> {
        total
            .checked_add(extra)
            .filter(|total| *total <= limit)
            .ok_or(UiError::SnapshotLimit)
    }

    fn snapshot_len(&self, limit: usize) -> Result<usize, UiError> {
        let mut total = "ui-events-v1\n".len();
        for event in &self.events {
            match event {
                UiEvent::Begin { key } => {
                    total = Self::snapshot_add(total, "begin ".len() + Self::decimal_len(*key) + 1, limit)?;
                }
                UiEvent::Dir { key, dir } => {
                    total = Self::snapshot_add(total, "dir ".len() + Self::decimal_len(*key) + 1 + Self::decimal_len(u64::from(*dir)) + 1, limit)?;
                }
                UiEvent::Len { key, prop, kind, .. } => {
                    total = Self::snapshot_add(total, "len ".len() + Self::decimal_len(*key) + 1 + Self::decimal_len(u64::from(*prop)) + 1 + Self::decimal_len(u64::from(*kind)) + 1 + 8 + 1, limit)?;
                }
                UiEvent::Style { key, prop, .. } => {
                    total = Self::snapshot_add(total, "style ".len() + Self::decimal_len(*key) + 1 + Self::decimal_len(u64::from(*prop)) + 1 + 8 + 1, limit)?;
                }
                UiEvent::Text { key, text } => {
                    total = Self::snapshot_add(total, "text ".len() + Self::decimal_len(*key) + 1 + Self::decimal_len(text.len() as u64) + 1 + Self::debug_text_len(text) + 1, limit)?;
                }
                UiEvent::End { key } => {
                    total = Self::snapshot_add(total, "end ".len() + Self::decimal_len(*key) + 1, limit)?;
                }
            }
        }
        Ok(total)
    }

    /// Render the canonical, deterministic event snapshot.
    pub fn snapshot(&mut self) -> Result<String, UiError> {
        self.snapshot_with_limit(RV_UI_MAX_SNAPSHOT_BYTES)
    }

    fn snapshot_with_limit(&mut self, limit: usize) -> Result<String, UiError> {
        self.finish()?;
        if self.snapshot_count >= RV_UI_MAX_SNAPSHOTS {
            return Err(UiError::SnapshotLimit);
        }
        let len = self.snapshot_len(limit)?;
        let charge = len
            .checked_add(RV_UI_SNAPSHOT_HEAP_OVERHEAD)
            .ok_or(UiError::SnapshotLimit)?;
        let total = self
            .snapshot_bytes
            .checked_add(charge)
            .filter(|total| *total <= RV_UI_MAX_TOTAL_SNAPSHOT_BYTES)
            .ok_or(UiError::SnapshotLimit)?;
        let mut out = String::new();
        out.try_reserve_exact(len)
            .map_err(|_| UiError::SnapshotLimit)?;
        out.push_str("ui-events-v1\n");
        for event in &self.events {
            match event {
                UiEvent::Begin { key } => {
                    out.push_str("begin ");
                    out.push_str(&key.to_string());
                    out.push('\n');
                }
                UiEvent::Dir { key, dir } => {
                    out.push_str("dir ");
                    out.push_str(&key.to_string());
                    out.push(' ');
                    out.push_str(&dir.to_string());
                    out.push('\n');
                }
                UiEvent::Len { key, prop, kind, value_bits } => {
                    out.push_str("len ");
                    out.push_str(&key.to_string());
                    out.push(' ');
                    out.push_str(&prop.to_string());
                    out.push(' ');
                    out.push_str(&kind.to_string());
                    out.push(' ');
                    out.push_str(&format!("{value_bits:08x}"));
                    out.push('\n');
                }
                UiEvent::Style { key, prop, value_bits } => {
                    out.push_str("style ");
                    out.push_str(&key.to_string());
                    out.push(' ');
                    out.push_str(&prop.to_string());
                    out.push(' ');
                    out.push_str(&format!("{value_bits:08x}"));
                    out.push('\n');
                }
                UiEvent::Text { key, text } => {
                    out.push_str("text ");
                    out.push_str(&key.to_string());
                    out.push(' ');
                    out.push_str(&text.len().to_string());
                    out.push(' ');
                    out.push('"');
                    for c in text.chars() {
                        if c == '\'' {
                            out.push(c);
                        } else {
                            out.extend(c.escape_debug());
                        }
                    }
                    out.push('"');
                    out.push('\n');
                }
                UiEvent::End { key } => {
                    out.push_str("end ");
                    out.push_str(&key.to_string());
                    out.push('\n');
                }
            }
        }
        debug_assert_eq!(out.len(), len);
        self.snapshot_bytes = total;
        self.snapshot_count += 1;
        Ok(out)
    }
}
