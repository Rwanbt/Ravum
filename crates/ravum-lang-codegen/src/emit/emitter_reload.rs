//! Reloadable module entry point (RFC-E11-HOT-RELOAD).
//!
//! Emits one `crate::RvCanon` impl per user type of the state schema and a
//! `main` that hands `init`, `step` and the optional `migrate` to
//! `crate::rv_reload_main` (reload runtime, `prelude::RELOAD_PRELUDE`). The
//! field order of every impl is the schema order of `ravum_lang_sema::reload`,
//! so the canonical text and the digest describe the same layout.

use super::{Buf, Emitter};
use crate::CodegenError;
use ravum_lang_sema::facts::VariantKind;
use ravum_lang_sema::reload::ReloadContract;
use ravum_lang_sema::types::Type;
use ravum_lang_syntax::ast::{Module, NodeId};

impl Emitter<'_> {
    /// Crate `main`: delegate to the entry emitted inside the root module,
    /// where the private root items are visible.
    pub(super) fn emit_reload_main(
        &self,
        buf: &mut Buf,
        _contract: &ReloadContract,
    ) -> Result<(), CodegenError> {
        let root = &self.index.modules[&self.checked.program.root.id];
        buf.line("fn main() -> std::process::ExitCode {");
        buf.indent += 1;
        buf.line(&format!("crate::{}::rv_reload_entry()", root.rust_name));
        buf.indent -= 1;
        buf.line("}");
        Ok(())
    }

    /// Inside `module`: the canonical impls of the state types it defines
    /// (their private fields are visible here) and, in the root module, the
    /// reload entry point.
    pub(super) fn emit_reload_items(
        &self,
        buf: &mut Buf,
        module: &Module,
        contract: &ReloadContract,
    ) -> Result<(), CodegenError> {
        let types = contract.serialized_types();
        for item in &module.items {
            if types.contains(&item.id) {
                buf.blank();
                self.emit_canon_impl(buf, item.id)?;
            }
        }
        if module.id != self.checked.program.root.id {
            return Ok(());
        }
        self.emit_wide_tuple_canon(buf, &types);
        buf.blank();
        let state = self.type_path(contract.state.def)?;
        let (old, old_schema, migrate) = match &contract.migrate {
            Some((id, schema)) => (
                self.type_path(schema.def)?,
                format!("Some(\"{}\")", schema.digest),
                format!("Some({})", self.item_path(*id)?),
            ),
            None => ("()".to_string(), "None".to_string(), "None".to_string()),
        };
        buf.line("pub(crate) fn rv_reload_entry() -> std::process::ExitCode {");
        buf.indent += 1;
        buf.line(&format!(
            "crate::rv_reload_main::<{state}, {old}>(\"{}\", {old_schema}, {}, {}, {migrate})",
            contract.state.digest,
            self.item_path(contract.init)?,
            self.item_path(contract.step)?,
        ));
        buf.indent -= 1;
        buf.line("}");
        Ok(())
    }

    /// The prelude implements `RvCanon` for tuples up to arity 6; wider ones
    /// that the schema holds are implemented here, once per arity.
    fn emit_wide_tuple_canon(&self, buf: &mut Buf, defs: &[NodeId]) {
        let mut pending: Vec<&Type> = defs.iter().flat_map(|d| self.member_types(*d)).collect();
        let mut arities = std::collections::BTreeSet::new();
        while let Some(ty) = pending.pop() {
            match ty {
                Type::Tuple(items) => {
                    if items.len() > 6 {
                        arities.insert(items.len());
                    }
                    pending.extend(items);
                }
                Type::Array { elem, .. } | Type::Vec(elem) | Type::Option(elem) => {
                    pending.push(elem)
                }
                Type::Result(a, b) => pending.extend([&**a, &**b]),
                Type::Nominal { args, .. } => pending.extend(args),
                _ => {}
            }
        }
        for arity in arities {
            let names: Vec<String> = (0..arity).map(|i| format!("T{i}")).collect();
            let bounds: Vec<String> = names
                .iter()
                .map(|n| format!("{n}: crate::RvCanon"))
                .collect();
            let tuple = format!("({})", names.join(", "));
            buf.blank();
            buf.line(&format!(
                "impl<{}> crate::RvCanon for {tuple} {{",
                bounds.join(", ")
            ));
            buf.line("fn rv_put(&self, out: &mut String) {");
            let values: Vec<String> = (0..arity).map(|i| format!("v{i}")).collect();
            buf.line(&format!("let ({}) = self;", values.join(", ")));
            buf.line("out.push('(');");
            for value in &values {
                buf.line(&format!(
                    "crate::RvCanon::rv_put({value}, out); out.push(';');"
                ));
            }
            buf.line("out.push(')');");
            buf.line("}");
            buf.line("fn rv_get(input: &mut crate::RvReader) -> Result<Self, String> {");
            buf.line("input.expect('(')?;");
            for (value, name) in values.iter().zip(&names) {
                buf.line(&format!(
                    "let {value} = <{name} as crate::RvCanon>::rv_get(input)?; input.expect(';')?;"
                ));
            }
            buf.line("input.expect(')')?;");
            buf.line(&format!("Ok(({}))", values.join(", ")));
            buf.line("}");
            buf.line("}");
        }
    }

    fn type_path(&self, def: NodeId) -> Result<String, CodegenError> {
        let facts = &self.checked.facts;
        let name = facts
            .structs
            .get(&def)
            .map(|s| s.name.clone())
            .or_else(|| facts.enums.get(&def).map(|e| e.name.clone()))
            .unwrap_or_default();
        self.nominal_path(def, &name)
    }

    fn get_expr(&self, ty: &Type) -> Result<String, CodegenError> {
        Ok(format!(
            "{{ let rv_item = <{} as crate::RvCanon>::rv_get(input)?; input.expect(';')?; rv_item }}",
            self.fmt_type(ty)?
        ))
    }

    fn emit_canon_impl(&self, buf: &mut Buf, def: NodeId) -> Result<(), CodegenError> {
        let path = self.type_path(def)?;
        let facts = &self.checked.facts;
        buf.line(&format!("impl crate::RvCanon for {path} {{"));
        buf.indent += 1;
        if let Some(info) = facts.structs.get(&def) {
            buf.line("fn rv_put(&self, out: &mut String) {");
            buf.indent += 1;
            buf.line("out.push('{');");
            for field in &info.fields {
                buf.line(&format!(
                    "crate::RvCanon::rv_put(&self.{}, out); out.push(';');",
                    field.rust_name
                ));
            }
            buf.line("out.push('}');");
            buf.indent -= 1;
            buf.line("}");
            buf.line("fn rv_get(input: &mut crate::RvReader) -> Result<Self, String> {");
            buf.indent += 1;
            buf.line("input.expect('{')?;");
            buf.line(&format!("let rv_value = {path} {{"));
            buf.indent += 1;
            for field in &info.fields {
                buf.line(&format!(
                    "{}: {},",
                    field.rust_name,
                    self.get_expr(&field.ty)?
                ));
            }
            buf.indent -= 1;
            buf.line("};");
            buf.line("input.expect('}')?;");
            buf.line("Ok(rv_value)");
            buf.indent -= 1;
            buf.line("}");
        } else if let Some(info) = facts.enums.get(&def) {
            buf.line("fn rv_put(&self, out: &mut String) {");
            buf.indent += 1;
            buf.line("match self {");
            buf.indent += 1;
            for variant in &info.variants {
                let (pattern, puts) = match variant.kind {
                    VariantKind::Unit => (String::new(), Vec::new()),
                    VariantKind::Tuple => {
                        let names: Vec<String> = (0..variant.tuple_types.len())
                            .map(|i| format!("rv_f{i}"))
                            .collect();
                        (format!("({})", names.join(", ")), names)
                    }
                    VariantKind::Struct => {
                        let names: Vec<String> =
                            variant.fields.iter().map(|f| f.rust_name.clone()).collect();
                        (format!(" {{ {} }}", names.join(", ")), names)
                    }
                };
                buf.line(&format!("{path}::{}{pattern} => {{", variant.rust_name));
                buf.indent += 1;
                buf.line(&format!("out.push_str(\"{}(\");", variant.index));
                for name in puts {
                    buf.line(&format!(
                        "crate::RvCanon::rv_put({name}, out); out.push(';');"
                    ));
                }
                buf.line("out.push(')');");
                buf.indent -= 1;
                buf.line("}");
            }
            buf.indent -= 1;
            buf.line("}");
            buf.indent -= 1;
            buf.line("}");
            buf.line("fn rv_get(input: &mut crate::RvReader) -> Result<Self, String> {");
            buf.indent += 1;
            buf.line("let rv_value = match crate::rv_get_tag(input)? {");
            buf.indent += 1;
            for variant in &info.variants {
                let built = match variant.kind {
                    VariantKind::Unit => format!("{path}::{}", variant.rust_name),
                    VariantKind::Tuple => {
                        let items = variant
                            .tuple_types
                            .iter()
                            .map(|ty| self.get_expr(ty))
                            .collect::<Result<Vec<_>, _>>()?;
                        format!("{path}::{}({})", variant.rust_name, items.join(", "))
                    }
                    VariantKind::Struct => {
                        let items = variant
                            .fields
                            .iter()
                            .map(|f| Ok(format!("{}: {}", f.rust_name, self.get_expr(&f.ty)?)))
                            .collect::<Result<Vec<_>, CodegenError>>()?;
                        format!("{path}::{} {{ {} }}", variant.rust_name, items.join(", "))
                    }
                };
                buf.line(&format!("{} => {built},", variant.index));
            }
            buf.line("other => return Err(format!(\"invalid variant tag {}\", other)),");
            buf.indent -= 1;
            buf.line("};");
            buf.line("input.expect(')')?;");
            buf.line("Ok(rv_value)");
            buf.indent -= 1;
            buf.line("}");
        }
        buf.indent -= 1;
        buf.line("}");
        Ok(())
    }
}

impl Emitter<'_> {
    /// The DSP block ABI (`ravum-protocol/src/dsp.rs`, DSP_ABI_VERSION 2) around
    /// the user's `process_sample`, emitted inside the root module.
    ///
    /// This is the only `unsafe` of a DSP block (DSP-1.3): one module, written by
    /// the generator, never by the user. It turns the host's raw block pointers
    /// into slices, copies the host state into the Ravum `State` (same schema,
    /// checked by `dsp_contract` and by the host), runs one call per sample and
    /// writes the state back. It allocates nothing.
    pub(super) fn emit_dsp_wrapper(
        &self,
        buf: &mut Buf,
        contract: &ravum_lang_sema::reload::DspContract,
    ) -> Result<(), CodegenError> {
        if let Some(init) = contract.init {
            return self.emit_opaque_dsp_wrapper(buf, contract, init);
        }
        let state = self.type_path(contract.state.def)?;
        let process = self.item_path(contract.process)?;
        let fields: Vec<String> = self.checked.facts.structs[&contract.state.def]
            .fields
            .iter()
            .map(|f| f.rust_name.clone())
            .collect();
        let manifest = format!(
            "{{\\\"schema_version\\\":1,\\\"patch_id\\\":\\\"{}\\\",\\\"export\\\":\\\"ravum_process_block\\\",\\\"signature\\\":\\\"block:f32->f32+state:v1\\\",\\\"author\\\":\\\"ravum-lang\\\"}}",
            self.options.crate_name
        );
        let lines = [
            String::new(),
            "#[allow(unsafe_code)]".to_string(),
            "pub mod rv_dsp_abi {".to_string(),
            "    #[repr(C)]".to_string(),
            "    pub struct RvHostState {".to_string(),
            "        pub z1: f32,".to_string(),
            "        pub z2: f32,".to_string(),
            "    }".to_string(),
            format!("    const MANIFEST: &[u8] = b\"{manifest}\\0\";"),
            format!("    const STATE_SCHEMA: &[u8] = b\"{}\\0\";", contract.state.digest),
            "    #[no_mangle]".to_string(),
            "    pub extern \"C\" fn ravum_abi_version() -> u32 {".to_string(),
            "        2".to_string(),
            "    }".to_string(),
            "    #[no_mangle]".to_string(),
            "    pub extern \"C\" fn ravum_manifest_v1() -> *const std::os::raw::c_char {".to_string(),
            "        MANIFEST.as_ptr() as *const std::os::raw::c_char".to_string(),
            "    }".to_string(),
            "    #[no_mangle]".to_string(),
            "    pub extern \"C\" fn ravum_state_schema() -> *const std::os::raw::c_char {".to_string(),
            "        STATE_SCHEMA.as_ptr() as *const std::os::raw::c_char".to_string(),
            "    }".to_string(),
            "    /// # Safety".to_string(),
            "    /// `input` and `output` hold `frames` samples, `state` is a valid".to_string(),
            "    /// host state; none is retained after the call.".to_string(),
            "    #[no_mangle]".to_string(),
            "    pub unsafe extern \"C\" fn ravum_process_block(input: *const f32, output: *mut f32, frames: u32, state: *mut RvHostState) {".to_string(),
            "        if input.is_null() || output.is_null() || state.is_null() || frames == 0 {".to_string(),
            "            return;".to_string(),
            "        }".to_string(),
            "        let n = frames as usize;".to_string(),
            "        // SAFETY: the host passes valid, non-overlapping buffers of `n` samples.".to_string(),
            "        let input = unsafe { std::slice::from_raw_parts(input, n) };".to_string(),
            "        let output = unsafe { std::slice::from_raw_parts_mut(output, n) };".to_string(),
            "        // SAFETY: the host owns the state and passes it for this call only.".to_string(),
            "        let host = unsafe { &mut *state };".to_string(),
            format!(
                "        let mut rv_state = {state} {{ {} }};",
                fields.iter().map(|f| format!("{f}: host.{f}")).collect::<Vec<_>>().join(", ")
            ),
            "        for (x, y) in input.iter().zip(output.iter_mut()) {".to_string(),
            format!("            *y = {process}(&mut rv_state, *x);"),
            "        }".to_string(),
            format!(
                "        {}",
                fields.iter().map(|f| format!("host.{f} = rv_state.{f};")).collect::<Vec<_>>().join(" ")
            ),
            "    }".to_string(),
            "}".to_string(),
        ];
        for line in lines {
            buf.line(&line);
        }
        Ok(())
    }

    fn emit_opaque_dsp_wrapper(
        &self,
        buf: &mut Buf,
        contract: &ravum_lang_sema::reload::DspContract,
        init: ravum_lang_syntax::ast::NodeId,
    ) -> Result<(), CodegenError> {
        let state = self.type_path(contract.state.def)?;
        let process = self.item_path(contract.process)?;
        let init = self.item_path(init)?;
        let digest = &contract.state.digest;
        let patch = &self.options.crate_name;
        let migration = match &contract.migrate {
            Some((item, old)) => self.opaque_dsp_migration(*item, old, &state)?,
            None => String::new(),
        };
        buf.line("#[allow(unsafe_code)]");
        let wrapper = format!(
            r#"
pub mod rv_dsp_abi {{
    #[repr(C)]
    pub struct RvStateLayout {{ pub size: u32, pub align: u32 }}
    const _: () = assert!(core::mem::size_of::<{state}>() <= u32::MAX as usize);
    const MANIFEST: &[u8] = b"{{\"schema_version\":1,\"patch_id\":\"{patch}\",\"export\":\"ravum_process_block\",\"signature\":\"block:f32->f32+state:opaque:v3\",\"author\":\"ravum-lang\"}}\0";
    const STATE_SCHEMA: &[u8] = b"{digest}\0";

    #[no_mangle]
    pub extern "C" fn ravum_abi_version() -> u32 {{ 3 }}
    #[no_mangle]
    pub extern "C" fn ravum_manifest_v1() -> *const std::os::raw::c_char {{ MANIFEST.as_ptr().cast() }}
    #[no_mangle]
    pub extern "C" fn ravum_state_schema() -> *const std::os::raw::c_char {{ STATE_SCHEMA.as_ptr().cast() }}
    #[no_mangle]
    pub extern "C" fn ravum_state_layout() -> RvStateLayout {{
        RvStateLayout {{ size: core::mem::size_of::<{state}>() as u32, align: core::mem::align_of::<{state}>() as u32 }}
    }}
    #[no_mangle]
    pub unsafe extern "C" fn ravum_state_init(state: *mut u8) {{
        // SAFETY: the host allocates a fresh, validated layout for State.
        unsafe {{ state.cast::<{state}>().write({init}()); }}
    }}
    #[no_mangle]
    pub unsafe extern "C" fn ravum_process_block(state: *mut u8, input: *const f32, output: *mut f32, frames: u32) {{
        if frames == 0 {{ return; }}
        // SAFETY: validated ABI 3 host provides initialized State and separate buffers.
        let (state, input, output) = unsafe {{ (
            &mut *state.cast::<{state}>(),
            core::slice::from_raw_parts(input, frames as usize),
            core::slice::from_raw_parts_mut(output, frames as usize),
        ) }};
        for (input, output) in input.iter().zip(output) {{ *output = {process}(state, *input); }}
    }}
{migration}
}}
"#
        );
        for line in wrapper.lines() {
            buf.line(line);
        }
        Ok(())
    }

    fn opaque_dsp_migration(
        &self,
        item: ravum_lang_syntax::ast::NodeId,
        old: &ravum_lang_sema::reload::StateSchema,
        state: &str,
    ) -> Result<String, CodegenError> {
        let old_type = self.type_path(old.def)?;
        let migrate = self.item_path(item)?;
        let digest = &old.digest;
        Ok(format!(
            r#"
    // The C migration entry returns void, so status is read on the same editor thread.
    thread_local! {{ static MIGRATED: core::cell::Cell<bool> = const {{ core::cell::Cell::new(false) }}; }}
    #[no_mangle]
    pub extern "C" fn ravum_state_migrate_from() -> *const std::os::raw::c_char {{ b"{digest}\0".as_ptr().cast() }}
    #[no_mangle]
    pub extern "C" fn ravum_state_migrate_status() -> u32 {{ MIGRATED.with(|status| u32::from(status.get())) }}
    #[no_mangle]
    pub unsafe extern "C" fn ravum_state_migrate(old: *const u8, new: *mut u8) {{
        MIGRATED.with(|status| status.set(false));
        // Written in place: a `State` passed through `catch_unwind` would need
        // further copies of it on the stack (EFF-4.15).
        // SAFETY: the host checked the origin digest and supplies two separate aligned
        // allocations, the new one with the validated layout for State.
        let in_place = || unsafe {{ new.cast::<{state}>().write({migrate}(old.cast::<{old_type}>().read())) }};
        if std::panic::catch_unwind(in_place).is_ok() {{
            MIGRATED.with(|status| status.set(true));
        }}
    }}
"#
        ))
    }
}
