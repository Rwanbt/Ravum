use ravum_lang_ir::compile_source;
use ravum_lang_ir::interp::{run_with_output, DEFAULT_STEPS};
use ravum_lang_jit::{compile, DEFAULT_FUEL};
use std::process::Command;

const SOURCE: &str = r#"use std::io;
use std::string;
fn main() -> () effects(alloc, io, panic) {
    io::println(&string::parse_i64("+42").unwrap().to_string());
    io::println(&string::parse_i64(" 42 ").is_err().to_string());
    io::println(&"9223372036854775808".parse_i64().is_err().to_string());
    io::println(&String::from("-9223372036854775808").parse_i64().unwrap().to_string());
    io::println(&string::parse_f64("1.").is_err().to_string());
    io::println(&".5".parse_f64().is_err().to_string());
    io::println(&"-1e309".parse_f64().is_err().to_string());
    io::println(&String::from("-1e-400").parse_f64().unwrap().to_string());
    io::println(&string::parse_f64("+InFiNiTy").unwrap().to_string());
    io::println(&string::parse_f64("1.25e2").unwrap().to_string());
    match string::parse_f64("1e309") {
        Ok(_) => io::println("unexpected success"),
        Err(e) => io::println(&e.message),
    }
}
"#;

#[test]
fn strict_parsing_matches_all_three_engines() {
    let dir = std::env::temp_dir().join(format!("rv-jit-parse-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ravum.toml"),
        "[package]\nname = \"jitparse\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.rv"), SOURCE).unwrap();
    let reference = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("run")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        reference.status.success(),
        "{}",
        String::from_utf8_lossy(&reference.stderr)
    );
    assert_eq!(
        reference.stdout,
        b"42\ntrue\ntrue\n-9223372036854775808\ntrue\ntrue\ntrue\n-0\ninf\n125\nfloat overflow\n"
    );
    let ir = compile_source(SOURCE).unwrap();
    let (interpreted, iout) = run_with_output(&ir, "main", DEFAULT_STEPS);
    let (native, nout) = compile(&ir).unwrap().run_with_output("main", DEFAULT_FUEL);
    assert_eq!(interpreted.render(), "value () ()");
    assert_eq!(native.render(), interpreted.render());
    assert_eq!(iout, nout);
    assert_eq!(nout.stdout.as_bytes(), reference.stdout);
    std::fs::remove_dir_all(dir).unwrap();
}
