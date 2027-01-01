//! ABI DSP 3 (RFC-DSP-ABI-2): a block whose state is declared by the module.
//!
//! The host owns the state as an **opaque buffer** of the size and alignment
//! the module reports (`ravum_state_layout`), allocated and initialised
//! (`ravum_state_init`) when the module is loaded — off the audio thread
//! (DSP3-3, DSP3-6). A replacement with the same schema digest keeps the buffer
//! (DSP3-4); a different digest is refused (`StateSchemaChanged`) unless the
//! new module migrates from the current one (DSP3-5, on the caller's thread). ABI 2 and ABI 3 modules never load as each
//! other (`AbiMismatch`, DSP3-7).
//!
//! [`Block3Host`] supports crossfade at a caller-controlled safe point.
//! [`crate::OpaqueEditor`] and [`crate::OpaqueRunner`] use the same module
//! loader and state layout for lock-free publication across threads.

use crate::host::{validate_loaded, ExpectedAbi};
use crate::reclaimer::DeferredLibrary;
use ravum_protocol::{
    ArtifactId, PatchManifest, RejectReason, DSP3_ABI_VERSION, DSP3_SIGNATURE, DSP_EXPORT,
};
use std::alloc::Layout;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;

pub use ravum_protocol::dsp::DspStateLayout as StateLayout;

/// Entry points of an ABI 3 module.
///
/// # Safety
/// `state` is a buffer of the module's layout, initialised by its
/// `ravum_state_init`; `input`/`output` hold `frames` samples; nothing is
/// retained after the call.
pub type Block3Fn =
    unsafe extern "C" fn(state: *mut u8, input: *const f32, output: *mut f32, frames: u32);
type InitFn = unsafe extern "C" fn(state: *mut u8);
type LayoutFn = unsafe extern "C" fn() -> StateLayout;
type SchemaFn = unsafe extern "C" fn() -> *const std::os::raw::c_char;
type MigrateFn = unsafe extern "C" fn(old: *const u8, new: *mut u8);

impl ExpectedAbi {
    /// Contract of an ABI 3 block module.
    pub fn dsp3() -> Self {
        Self {
            abi_version: DSP3_ABI_VERSION,
            export: DSP_EXPORT.to_owned(),
            signature: DSP3_SIGNATURE.to_owned(),
            state_schema: None,
        }
    }
}

/// Run `init` or `migrate` with the stack DSP-1.8 promises them: the caller's
/// thread may have less (Rust threads get 2 MiB by default). Twice the promise
/// leaves room for this crate's own frames. `false` when no thread starts.
fn with_setup_stack(call: impl FnOnce() + Send) -> bool {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("ravum-dsp-setup".to_string())
            .stack_size(2 * ravum_protocol::dsp::DSP_SETUP_STACK_BYTES)
            .spawn_scoped(scope, call)
            .is_ok_and(|thread| thread.join().is_ok())
    })
}

/// One loaded ABI 3 module.
pub struct Block3Module {
    process: Block3Fn,
    init: InitFn,
    pub layout: StateLayout,
    pub schema: String,
    /// DSP3-5: the schema digest this module migrates from.
    pub migrate_from: Option<String>,
    migrate: Option<MigrateFn>,
    migration_status: Option<unsafe extern "C" fn() -> u32>,
    pub manifest: PatchManifest,
    pub artifact_id: ArtifactId,
    _lib: DeferredLibrary,
}

/// Load and validate an ABI 3 block module. Never activates.
pub fn prepare_block3(path: &Path) -> Result<Arc<Block3Module>, RejectReason> {
    let lib = DeferredLibrary::open(path).map_err(|detail| RejectReason::LoadFailed { detail })?;
    let validated = validate_loaded(lib, path, &ExpectedAbi::dsp3())?;
    let missing = |symbol: &str| RejectReason::MissingExport {
        symbol: symbol.to_owned(),
    };
    // SAFETY: symbol types follow the ABI 3 contract, whose version and
    // manifest signature were checked by `validate_loaded` just above.
    let schema_fn: SchemaFn = unsafe { validated.lib.symbol(b"ravum_state_schema\0") }
        .map_err(|_| missing("ravum_state_schema"))?;
    let layout_fn: LayoutFn = unsafe { validated.lib.symbol(b"ravum_state_layout\0") }
        .map_err(|_| missing("ravum_state_layout"))?;
    let init: InitFn = unsafe { validated.lib.symbol(b"ravum_state_init\0") }
        .map_err(|_| missing("ravum_state_init"))?;
    let process: Block3Fn = unsafe { validated.lib.symbol(b"ravum_process_block\0") }
        .map_err(|_| missing(DSP_EXPORT))?;
    // SAFETY: both take no argument and return plain data (a C string, copied
    // at once; a `repr(C)` pair of `u32`).
    let raw = unsafe { schema_fn() };
    let schema = if raw.is_null() {
        String::new()
    } else {
        // SAFETY: non-null, NUL-terminated by the module contract.
        unsafe { std::ffi::CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned()
    };
    let layout = unsafe { layout_fn() };
    // Optional migration (DSP3-5): both symbols or neither.
    // SAFETY: same contract as above; the digest is copied at once.
    let from_fn: Option<SchemaFn> =
        unsafe { validated.lib.symbol(b"ravum_state_migrate_from\0") }.ok();
    let migrate: Option<MigrateFn> = unsafe { validated.lib.symbol(b"ravum_state_migrate\0") }.ok();
    let migrate_from = match (from_fn, migrate) {
        (Some(from_fn), Some(_)) => {
            let raw = unsafe { from_fn() };
            if raw.is_null() {
                return Err(missing("ravum_state_migrate_from"));
            }
            Some(
                unsafe { std::ffi::CStr::from_ptr(raw) }
                    .to_string_lossy()
                    .into_owned(),
            )
        }
        (None, None) => None,
        (None, Some(_)) => return Err(missing("ravum_state_migrate_from")),
        (Some(_), None) => return Err(missing("ravum_state_migrate")),
    };
    if !layout.is_valid() {
        return Err(layout_refusal(layout));
    }
    for digest in std::iter::once(schema.as_str()).chain(migrate_from.as_deref()) {
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(RejectReason::ManifestInvalid {
                detail: "invalid DSP state schema digest".into(),
            });
        }
    }
    // SAFETY: ABI 3 uses this optional result export to report migration traps.
    let migration_status = unsafe { validated.lib.symbol(b"ravum_state_migrate_status\0") }.ok();
    Ok(Arc::new(Block3Module {
        process,
        init,
        layout,
        schema,
        migrate_from,
        migrate,
        migration_status,
        manifest: validated.manifest,
        artifact_id: validated.artifact_id,
        _lib: validated.lib,
    }))
}

/// The host-owned state buffer: allocated once, with the module's layout.
pub(crate) struct StateBuffer {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl StateBuffer {
    pub(crate) fn allocate(state: StateLayout) -> Result<Self, RejectReason> {
        let bad = || RejectReason::StateLayout {
            size: state.size,
            align: state.align,
        };
        let layout = Layout::from_size_align(state.size as usize, state.align as usize)
            .map_err(|_| bad())?;
        if layout.size() == 0 {
            // A zero-sized state needs no memory: an aligned dangling pointer.
            let ptr = NonNull::new(layout.align() as *mut u8).ok_or_else(bad)?;
            return Ok(Self { ptr, layout });
        }
        // SAFETY: non-zero size, valid alignment (checked by `Layout`).
        let raw = unsafe { std::alloc::alloc_zeroed(layout) };
        let ptr = NonNull::new(raw).ok_or_else(bad)?;
        Ok(Self { ptr, layout })
    }
}

// SAFETY: this buffer uniquely owns plain DSP state, with no Rust borrows.
unsafe impl Send for StateBuffer {}

impl StateBuffer {
    pub(crate) fn copy_from(&mut self, source: &Self) {
        assert_eq!(self.layout, source.layout);
        // SAFETY: equal layouts, distinct owned buffers, raw copy preserves padding.
        unsafe {
            std::ptr::copy_nonoverlapping(
                source.ptr.as_ptr(),
                self.ptr.as_ptr(),
                self.layout.size(),
            )
        };
    }
}

pub(crate) fn layout_refusal(layout: StateLayout) -> RejectReason {
    RejectReason::StateLayout {
        size: layout.size,
        align: layout.align,
    }
}

impl Block3Module {
    pub fn layout(&self) -> StateLayout {
        self.layout
    }
    pub fn schema(&self) -> &str {
        &self.schema
    }

    pub(crate) fn initialize(&self) -> Result<StateBuffer, RejectReason> {
        let state = StateBuffer::allocate(self.layout)?;
        let (init, target) = (self.init, state.ptr.as_ptr() as usize);
        // SAFETY: the fresh buffer matches the validated module layout, and
        // outlives the joined thread.
        if !with_setup_stack(move || unsafe { init(target as *mut u8) }) {
            return Err(RejectReason::LoadFailed {
                detail: "cannot run `ravum_state_init` on its own thread".into(),
            });
        }
        Ok(state)
    }

    pub(crate) fn migrate_state(
        &self,
        current: &Self,
        previous: &StateBuffer,
    ) -> Result<StateBuffer, RejectReason> {
        let Some(migrate) = self
            .migrate
            .filter(|_| self.migrate_from.as_deref() == Some(&current.schema))
        else {
            return Err(RejectReason::StateSchemaChanged {
                expected: current.schema.clone(),
                found: self.schema.clone(),
            });
        };
        let status = self
            .migration_status
            .ok_or_else(|| RejectReason::MissingExport {
                symbol: ravum_protocol::dsp::DSP_STATE_MIGRATE_STATUS_EXPORT.into(),
            })?;
        let next = StateBuffer::allocate(self.layout)?;
        let (old, new) = (previous.ptr.as_ptr() as usize, next.ptr.as_ptr() as usize);
        let mut migrated = false;
        // SAFETY: source schema was matched, buffers do not overlap and outlive
        // the joined thread, and the status is read on the thread that migrated.
        let ran = with_setup_stack(|| unsafe {
            migrate(old as *const u8, new as *mut u8);
            migrated = status() == 1;
        });
        if !(ran && migrated) {
            return Err(RejectReason::StateMigrationFailed);
        }
        Ok(next)
    }

    pub(crate) fn render(
        &self,
        state: &mut StateBuffer,
        input: &[f32],
        output: &mut [f32],
    ) -> usize {
        let frames = input.len().min(output.len()).min(u32::MAX as usize);
        if frames != 0 {
            // SAFETY: initialized state from this schema and valid, distinct slices.
            unsafe {
                (self.process)(
                    state.ptr.as_ptr(),
                    input.as_ptr(),
                    output.as_mut_ptr(),
                    frames as u32,
                )
            };
        }
        frames
    }
}

impl Drop for StateBuffer {
    fn drop(&mut self) {
        if self.layout.size() != 0 {
            // SAFETY: allocated by `alloc_zeroed` with this exact layout.
            unsafe { std::alloc::dealloc(self.ptr.as_ptr(), self.layout) };
        }
    }
}

/// A crossfade in progress: the replaced module keeps running on its own copy
/// of the state (taken at `replace_with_fade`, off the audio thread) while the
/// output ramps from it to the new module.
struct Fade3 {
    old: Arc<Block3Module>,
    state: StateBuffer,
    total: u32,
    done: u32,
}

/// One ABI 3 block and its state.
pub struct Block3Host {
    current: Arc<Block3Module>,
    state: StateBuffer,
    fade: Option<Fade3>,
}

impl Block3Host {
    /// Allocate the state with the module's layout and let the module write
    /// its initial value. Off the audio thread.
    pub fn new(module: Arc<Block3Module>) -> Result<Self, RejectReason> {
        let state = module.initialize()?;
        Ok(Self {
            current: module,
            state,
            fade: None,
        })
    }

    /// Process one block. No allocation, no free, no lock (audio thread):
    /// a finished crossfade is only marked done; its module and state copy
    /// are released by [`Self::collect`] on the caller's thread.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> usize {
        let frames = input.len().min(output.len());
        if frames == 0 {
            return 0;
        }
        if let Some(fade) = self.fade.as_mut().filter(|f| f.done < f.total) {
            let mut start = 0;
            while start < frames {
                let n = (frames - start).min(crate::MAX_FADE_FRAMES);
                let mut old_out = [0.0f32; crate::MAX_FADE_FRAMES];
                let (i, o) = (&input[start..start + n], &mut output[start..start + n]);
                fade.old.render(&mut fade.state, i, &mut old_out[..n]);
                self.current.render(&mut self.state, i, o);
                for (k, y) in o.iter_mut().enumerate() {
                    if fade.done < fade.total {
                        fade.done += 1;
                        let w = fade.done as f32 / fade.total as f32;
                        *y = old_out[k] * (1.0 - w) + *y * w;
                    }
                }
                start += n;
            }
            return frames;
        }
        self.current.render(&mut self.state, input, output)
    }

    /// Replace the module, keeping the state (same schema digest), or refuse
    /// and keep the running one. Returns the previous module, to be dropped
    /// off the audio thread by the caller.
    ///
    /// A different schema is accepted only when the new module migrates from
    /// the current one (`ravum_state_migrate_from` = current digest, DSP3-5):
    /// the editor migrates a copy and activates the new state only on success.
    pub fn replace(
        &mut self,
        module: Arc<Block3Module>,
    ) -> Result<Arc<Block3Module>, RejectReason> {
        if module.artifact_id == self.current.artifact_id {
            return Err(RejectReason::AlreadyActive {
                artifact_id: module.artifact_id.clone(),
            });
        }
        if module.schema == self.current.schema {
            if module.layout != self.current.layout {
                return Err(layout_refusal(module.layout));
            }
        } else {
            let mut captured = StateBuffer::allocate(self.current.layout)?;
            captured.copy_from(&self.state);
            self.state = module.migrate_state(&self.current, &captured)?;
        }
        Ok(std::mem::replace(&mut self.current, module))
    }

    /// Like [`Self::replace`], with a crossfade of `frames` frames: the state
    /// is copied for the old module here, on the caller's thread. A fade
    /// still in progress is refused (`AlreadyActive` of the fading module):
    /// call [`Self::collect`] once it has finished.
    pub fn replace_with_fade(
        &mut self,
        module: Arc<Block3Module>,
        frames: u32,
    ) -> Result<(), RejectReason> {
        if let Some(fade) = &self.fade {
            if fade.done < fade.total {
                return Err(RejectReason::AlreadyActive {
                    artifact_id: self.current.artifact_id.clone(),
                });
            }
        }
        // The copy for the old module is taken before `replace`, which may
        // migrate the host state to another schema.
        let copy = StateBuffer::allocate(self.current.layout)?;
        // SAFETY: both buffers have the current module's layout; distinct.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.state.ptr.as_ptr(),
                copy.ptr.as_ptr(),
                self.state.layout.size(),
            )
        };
        let old = self.replace(module)?;
        if frames == 0 {
            drop(old);
            return Ok(());
        }
        self.fade = Some(Fade3 {
            old,
            state: copy,
            total: frames,
            done: 0,
        });
        Ok(())
    }

    /// Frames of crossfade still to render (0 when none).
    pub fn fade_remaining(&self) -> u32 {
        self.fade.as_ref().map(|f| f.total - f.done).unwrap_or(0)
    }

    /// Release a finished crossfade (module and state copy) on the caller's
    /// thread. Returns `true` if something was released.
    pub fn collect(&mut self) -> bool {
        if self.fade.as_ref().is_some_and(|f| f.done >= f.total) {
            self.fade = None;
            return true;
        }
        false
    }

    pub fn active(&self) -> &Arc<Block3Module> {
        &self.current
    }
}
