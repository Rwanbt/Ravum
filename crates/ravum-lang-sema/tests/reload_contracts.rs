//! HR-1.1: reload compatibility depends on structure, not declaration identity.
use ravum_lang_sema::reload::{
    dsp_contract, reload_contract, DspContract, ReloadContract, DSP_STATE_SCHEMA_V1_TEXT,
};
use ravum_lang_sema::syntax::{parser, source::SourceMap, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

fn contract(source: &str) -> Result<ReloadContract, Vec<String>> {
    reload_contract(&checked(source)).map_err(codes)
}

fn dsp(source: &str) -> Result<DspContract, Vec<String>> {
    dsp_contract(&checked(source)).map_err(codes)
}

fn codes(errors: Vec<ravum_lang_sema::syntax::diag::Diagnostic>) -> Vec<String> {
    errors.into_iter().map(|d| d.code).collect()
}

fn checked(source: &str) -> ravum_lang_sema::facts::CheckedProgram {
    let source = format!("{source}\nfn main() {{}}\n");
    let mut sources = SourceMap::new();
    let file = sources.add("src/main.rv", &source);
    let parsed = parser::parse_file(file, &source);
    assert!(parsed.diags.is_empty(), "{:?}", parsed.diags);
    let checked = check(
        &parsed.program,
        &sources,
        &CheckOptions {
            profile: Profile::Core,
            edition: LANGUAGE_EDITION.into(),
        },
    );
    checked
        .checked
        .unwrap_or_else(|| panic!("{:?}", checked.diags))
}

const ENTRY: &str = "
fn init() -> State { return State::Empty; }
fn step(state: State, line: String) -> State { return state; }
";

#[test]
fn nested_state_survives_renaming_but_not_a_field_reorder() {
    let source = format!("
        struct Row {{ id: u64, point: (i32, i32) }}
        enum State {{ Empty, Rows(Vec<Row>), Last {{ item: Option<Result<Row, String>> }} }}
        {ENTRY}
        enum Previous {{ Empty, Rows(Vec<Record>), Last {{ item: Option<Result<Record, String>> }} }}
        struct Record {{ id: u64, point: (i32, i32) }}
        fn migrate(old: Previous) -> State {{ return State::Empty; }}
    ");
    let c = contract(&source).unwrap();
    let old = &c.migrate.as_ref().unwrap().1;
    assert_eq!(c.state.digest, old.digest);
    assert_eq!(c.state.types.len(), 2);
    assert_eq!(c.serialized_types().len(), 4);
    let reordered = source.replace(
        "struct Row { id: u64, point: (i32, i32) }",
        "struct Row { point: (i32, i32), id: u64 }",
    );
    let changed = contract(&reordered).unwrap();
    assert_ne!(changed.state.digest, old.digest);
    assert_eq!(changed.migrate.unwrap().1.digest, old.digest);
}

#[test]
fn refuse_nested_resources_in_new_and_migrated_state() {
    for source in [
        format!("enum State {{ Empty, Live(Option<TcpStream>) }} {ENTRY}"),
        format!(
            "enum State {{ Empty }} {ENTRY}
            struct Previous {{ sockets: Vec<TcpListener> }}
            fn migrate(old: Previous) -> State {{ return State::Empty; }}"
        ),
    ] {
        assert_eq!(contract(&source).unwrap_err(), ["E-HR-STATE-RESOURCE"]);
    }
}

#[test]
fn refuse_missing_or_mistyped_entries_before_adoption() {
    assert_eq!(contract("").unwrap_err(), ["E-HR-ENTRY"]);
    let state = "enum State { Empty }";
    for entries in [
        "",
        "fn init(x: i64) -> State { return State::Empty; }
        fn step(state: State, line: i64) -> State { return state; }",
    ] {
        assert_eq!(
            contract(&format!("{state} {entries}")).unwrap_err(),
            ["E-HR-ENTRY", "E-HR-ENTRY"]
        );
    }
    for migration in [
        "fn migrate(old: State) -> State { return old; }",
        "fn migrate(old: i64) -> State { return State::Empty; }",
        "fn migrate() -> State { return State::Empty; }",
    ] {
        assert_eq!(
            contract(&format!("{state} {ENTRY} {migration}")).unwrap_err(),
            ["E-HR-ENTRY"]
        );
    }
}

#[test]
fn refuse_a_generic_wrapper_even_with_a_concrete_payload() {
    let source = format!(
        "struct Wrapper<T> {{ value: T }}
        enum State {{ Empty, Wrapped(Wrapper<i64>) }} {ENTRY}"
    );
    assert_eq!(contract(&source).unwrap_err(), ["E-HR-STATE-TYPE"]);
}

#[test]
fn a_type_shared_by_the_old_and_new_state_is_serialized_once() {
    let c = contract(&format!(
        "struct Row {{ id: u64 }}
        enum State {{ Empty, One(Row) }} {ENTRY}
        enum Previous {{ Empty, Two(Row, Row) }}
        fn migrate(old: Previous) -> State {{ return State::Empty; }}"
    ))
    .unwrap();
    // `State`, `Row` and `Previous`: `Row` has one (de)serializer.
    assert_eq!(c.serialized_types().len(), 3);
}

#[test]
fn the_schema_text_spells_every_supported_component() {
    let c = contract(
        "enum State {
            Empty,
            Scalars(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128, isize, usize),
            More { a: f32, b: f64, c: bool, d: char, e: (), f: String, g: [u8; 4] },
            Twice(Box, Box, Choice),
        }
        struct Box { n: (i64, Vec<bool>) }
        enum Choice { One }
        fn init() -> State { return State::Empty; }
        fn step(state: State, line: String) -> State { return state; }",
    )
    .unwrap();
    assert_eq!(
        c.state.text,
        "#0=enum{Empty;\
         Scalars(i8;i16;i32;i64;i128;u8;u16;u32;u64;u128;isize;usize;);\
         More{a:f32;b:f64;c:bool;d:char;e:();f:String;g:[u8;4];};\
         Twice(#1;#1;#2;);}\n\
         #1=struct{n:(i64;Vec<bool>;);}\n\
         #2=enum{One;}\n"
    );
}

#[test]
fn generic_and_unserializable_state_types_are_refused() {
    // A generic `State` cannot name its entries, so they are missing too.
    for source in [
        "enum State<T> { Empty, Full(T) }".to_string(),
        "struct State<T> { value: T }".to_string(),
        format!("enum State {{ Empty, Map(Map<i64, i64>) }} {ENTRY}"),
    ] {
        let errors = contract(&source).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|c| c == "E-HR-STATE-TYPE" || c == "E-HR-STATE-RESOURCE"),
            "{source}: {errors:?}"
        );
    }
}

/// A DSP block whose `State` holds `fields`, followed by `items`.
fn block(fields: &str, items: &str) -> String {
    format!(
        "struct State {{ {fields} }}
        {items}"
    )
}

const PROCESS: &str = "fn process_sample(state: &mut State, input: f32) -> f32 { return input; }";
const INIT: &str = "fn init() -> State { return State { gain: 1.0, history: [0.0; 4] }; }";
const FIELDS: &str = "gain: f32, history: [f32; 4]";

#[test]
fn the_two_dsp_abis_are_selected_by_the_state_and_initializer() {
    let fixed = dsp(&block("z1: f32, z2: f32", PROCESS)).unwrap();
    assert_eq!((fixed.abi, fixed.init, fixed.migrate), (2, None, None));
    assert_eq!(fixed.state.text, DSP_STATE_SCHEMA_V1_TEXT);
    let opaque = dsp(&block(
        FIELDS,
        &format!(
            "{PROCESS} {INIT}
            struct Old {{ gain: f32 }}
            fn migrate(old: Old) -> State {{ return State {{ gain: old.gain, history: [0.0; 4] }}; }}"
        ),
    ))
    .unwrap();
    assert_eq!(opaque.abi, 3);
    assert!(opaque.init.is_some());
    assert_eq!(opaque.migrate.unwrap().1.text, "#0=struct{gain:f32;}\n");
}

#[test]
fn a_dsp_block_is_refused_with_the_part_that_is_wrong() {
    let both = |items: &str| block(FIELDS, &format!("{PROCESS} {items}"));
    let cases = [
        ("fn main_only() {}".to_string(), "E-DSP-ENTRY"),
        (format!("enum State {{ Empty }} {PROCESS}"), "E-DSP-STATE-TYPE"),
        (block("v: Vec<f32>", PROCESS), "E-DSP-STATE-TYPE"),
        (block("s: TcpStream", PROCESS), "E-DSP-STATE-TYPE"),
        // Not the host layout, so `init` is required.
        (both(""), "E-DSP-ENTRY"),
        (both("fn init(x: f32) -> State { return State { gain: x, history: [0.0; 4] }; }"), "E-DSP-ENTRY"),
        (block(FIELDS, INIT), "E-DSP-ENTRY"),
        (block(FIELDS, &format!("{INIT} fn process_sample(state: &State, input: f32) -> f32 {{ return input; }}")), "E-DSP-ENTRY"),
        (both(&format!("{INIT} fn migrate(old: State) -> State {{ return old; }}")), "E-DSP-ENTRY"),
        (both(&format!("{INIT} fn migrate(old: f32) -> State {{ return init(); }}")), "E-DSP-ENTRY"),
        (both(&format!("{INIT} fn migrate() -> State {{ return init(); }}")), "E-DSP-ENTRY"),
        (both(&format!("{INIT} struct Old {{ v: Vec<f32> }} fn migrate(old: Old) -> State {{ return init(); }}")), "E-DSP-ENTRY"),
    ];
    for (source, code) in cases {
        assert_eq!(dsp(&source).unwrap_err(), [code], "{source}");
    }
}

/// DSP-1.8 (DEC-1225-5): `init` and `migrate` run on a host thread, where a
/// stack overflow ends the process.
#[test]
fn dsp_init_and_migrate_may_not_recurse_or_overflow_the_stack() {
    let module = |len: usize, init: &str, extra: &str| {
        block(
            &format!("gain: [f32; {len}]"),
            &format!(
                "{PROCESS} fn init() -> State {{ return State {{ gain: [{init}; {len}] }}; }} {extra}"
            ),
        )
    };
    let spin = "fn spin(x: f32) -> f32 { return spin(x); }";
    let migrate = |body: &str| {
        format!(
            "{spin} struct Old {{ g: f32 }}
            fn migrate(old: Old) -> State {{ return State {{ gain: [{body}; 4] }}; }}"
        )
    };
    let recursion = Err(vec!["E-RT-RECURSION".to_string()]);
    let stack = Err(vec!["E-RT-STACK".to_string()]);
    assert_eq!(dsp(&module(4, "spin(1.0)", spin)).map(|_| ()), recursion);
    assert_eq!(
        dsp(&module(4, "0.0", &migrate("spin(old.g)"))).map(|_| ()),
        recursion
    );
    // Result, literal and array value, each counted twice: 24 bytes per sample,
    // so three seconds at 48 kHz fit in 4 MiB (EFF-4.15) and more does not.
    assert!(dsp(&module(144_000, "0.0", "")).is_ok());
    assert_eq!(dsp(&module(175_000, "0.0", "")).map(|_| ()), stack);
    let held = format!(
        "{PROCESS} fn init() -> State {{ return huge(); }} fn huge() -> State {{ return huge2(); }}
        fn huge2() -> State {{ return State {{ gain: [0.0; 100000] }}; }}"
    );
    // Each frame of the chain holds the state.
    assert_eq!(dsp(&block("gain: [f32; 100000]", &held)).map(|_| ()), stack);
    // Only recursion and the stack: `migrate` may still allocate or panic.
    let free = "struct Old { g: f32 }
        fn migrate(old: Old) -> State {
            let mut v: Vec<f32> = Vec::new(); v.push(old.g); assert(true);
            return State { gain: [old.g; 4] };
        }";
    assert!(dsp(&module(4, "0.0", free)).is_ok());
}
