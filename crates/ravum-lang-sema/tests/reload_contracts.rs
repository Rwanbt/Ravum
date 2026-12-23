//! HR-1.1: reload compatibility depends on structure, not declaration identity.
use ravum_lang_sema::reload::{reload_contract, ReloadContract};
use ravum_lang_sema::syntax::{parser, source::SourceMap, LANGUAGE_EDITION};
use ravum_lang_sema::{check, CheckOptions, Profile};

fn contract(source: &str) -> Result<ReloadContract, Vec<String>> {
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
    let program = checked
        .checked
        .unwrap_or_else(|| panic!("{:?}", checked.diags));
    reload_contract(&program).map_err(|errors| errors.into_iter().map(|d| d.code).collect())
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
