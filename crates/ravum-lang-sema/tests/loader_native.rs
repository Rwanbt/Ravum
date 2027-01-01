//! `[native]` manifest section (RFC-E11-SQLITE NAT-1 to NAT-3): every refusal
//! with its code and message, and the resolved libraries of an accepted
//! package graph. The library files are plain bytes: the loader only reads and
//! digests them.

use ravum_lang_sema::loader::{load_package, sha256_hex, LoadedPackage};
use std::fs;
use std::path::PathBuf;

const BYTES: &[u8] = b"not a real archive";

struct Package(PathBuf);

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Package {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("ravum-loader-native-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn file(&self, rel: &str, content: impl AsRef<[u8]>) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

fn manifest(name: &str, sections: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n{sections}")
}

fn file_name(kind: &str, lib: &str) -> String {
    match (kind, std::env::consts::OS) {
        (_, "windows") => format!("{lib}.lib"),
        ("static", _) => format!("lib{lib}.a"),
        (_, "macos") => format!("lib{lib}.dylib"),
        _ => format!("lib{lib}.so"),
    }
}

fn errors(loaded: &LoadedPackage) -> Vec<(&str, &str)> {
    loaded
        .diags
        .iter()
        .map(|d| (d.code.as_str(), d.message.as_str()))
        .collect()
}

#[test]
fn a_malformed_native_entry_is_refused_with_its_reason() {
    let package = Package::new("entries");
    package.file("src/main.rv", "fn main() {}\n");
    let hex = "0".repeat(64);
    let full = format!("kind = \"static\", path = \"native\", lib = \"demo\", sha256 = \"{hex}\"");
    let cases = [
        (
            format!("Demo = {{ {full} }}"),
            "E-MOD-NATIVE",
            "invalid native library name `Demo`",
        ),
        (
            "demo = \"native\"".into(),
            "E-MOD-NATIVE",
            "must be `demo = {",
        ),
        (
            "demo = { kind = \"shared\", path = \"native\", lib = \"demo\" }".into(),
            "E-MOD-NATIVE",
            "kind `shared` is neither `static` nor `dylib`",
        ),
        (
            format!("demo = {{ {full}, url = \"x\" }}"),
            "E-MOD-NATIVE",
            "unknown key `url`",
        ),
        (
            "demo = { kind = \"static\", path = \"native\" }".into(),
            "E-MOD-NATIVE",
            "needs `kind`, `path` and `lib`",
        ),
        (
            "demo = { kind = \"static\", path = \"native\", lib = \"demo\" }".into(),
            "E-MOD-NATIVE",
            "needs a `sha256` digest",
        ),
        (
            full.replace(&hex, &"A".repeat(64))
                .replace("kind", "demo = { kind")
                + " }",
            "E-MOD-NATIVE",
            "is not 64 lowercase hexadecimal digits",
        ),
        (
            format!(
                "demo = {{ {} }}",
                full.replace("lib = \"demo\"", "lib = \"de/mo\"")
            ),
            "E-MOD-NATIVE",
            "invalid `lib` name `de/mo`",
        ),
        (
            format!("demo = {{ {} }}", full.replace("\"native\"", "\"a/../..\"")),
            "E-MOD-NATIVE-PATH",
            "must stay inside the package",
        ),
        (
            format!("demo = {{ {} }}", full.replace("\"native\"", "\"\"")),
            "E-MOD-NATIVE-PATH",
            "must stay inside the package",
        ),
    ];
    for (entry, code, needle) in cases {
        package.file(
            "ravum.toml",
            manifest("app", &format!("[native]\n{entry}\n")),
        );
        let loaded = load_package(&package.0);
        let found = errors(&loaded);
        assert!(
            found.iter().any(|(c, m)| *c == code && m.contains(needle)),
            "{entry}: expected {code} {needle:?}, got {found:?}"
        );
        assert!(loaded.program.is_none(), "{entry}");
    }
}

#[test]
fn libraries_resolve_per_package_and_change_the_dependency_digest() {
    let package = Package::new("graph");
    let digest = sha256_hex(BYTES);
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    package.file(
        "app/ravum.toml",
        manifest(
            "app",
            &format!(
                "[dependencies]\nutil = {{ path = \"../util\" }}\n[native]\n\
                 zed = {{ kind = \"dylib\", path = \"native/{{os}}-{{arch}}\", lib = \"zed\", sha256-{platform} = \"{digest}\" }}\n"
            ),
        ),
    );
    package.file(
        &format!("app/native/{platform}/{}", file_name("dylib", "zed")),
        BYTES,
    );
    // Two blocks name the same library, one of them in a nested module.
    package.file(
        "app/src/main.rv",
        "extern \"C\" from \"zed\" { fn z_one() -> i32; }\n\
         mod inner { extern \"C\" from \"zed\" { fn z_two() -> i32; } }\n\
         fn main() {}\n",
    );
    package.file(
        "util/ravum.toml",
        manifest(
            "util",
            &format!("[native]\nabc = {{ kind = \"static\", path = \"lib\", lib = \"abc\", sha256 = \"{digest}\" }}\n"),
        ),
    );
    package.file(&format!("util/lib/{}", file_name("static", "abc")), BYTES);
    package.file(
        "util/src/lib.rv",
        "extern \"C\" from \"abc\" { fn a_one() -> i32; }\n",
    );
    let loaded = load_package(&package.0.join("app"));
    assert_eq!(errors(&loaded), []);
    let natives: Vec<_> = loaded
        .natives
        .iter()
        .map(|n| {
            (
                n.name.as_str(),
                n.package.as_str(),
                n.kind.name(),
                n.digest.clone(),
            )
        })
        .collect();
    let pinned = format!("sha256:{digest}");
    assert_eq!(
        natives,
        [
            ("abc", "util", "static", pinned.clone()),
            ("zed", "app", "dylib", pinned),
        ]
    );
    // A changed library with an updated pin changes the build identity.
    let before = loaded.dependencies_digest;
    let changed = b"another archive";
    package.file(&format!("util/lib/{}", file_name("static", "abc")), changed);
    package.file(
        "util/ravum.toml",
        manifest(
            "util",
            &format!(
                "[native]\nabc = {{ kind = \"static\", path = \"lib\", lib = \"abc\", sha256 = \"{}\" }}\n",
                sha256_hex(changed)
            ),
        ),
    );
    fs::remove_file(package.0.join("app/ravum.lock")).ok();
    let after = load_package(&package.0.join("app"));
    assert_eq!(errors(&after), []);
    assert_ne!(after.dependencies_digest, before);
}

#[test]
fn one_library_name_cannot_come_from_two_packages() {
    let package = Package::new("twice");
    let digest = sha256_hex(BYTES);
    let native = format!(
        "[native]\nzed = {{ kind = \"static\", path = \"native\", lib = \"zed\", sha256 = \"{digest}\" }}\n"
    );
    package.file(
        "app/ravum.toml",
        manifest(
            "app",
            &format!("[dependencies]\nutil = {{ path = \"../util\" }}\n{native}"),
        ),
    );
    package.file("util/ravum.toml", manifest("util", &native));
    for dir in ["app", "util"] {
        package.file(
            &format!("{dir}/native/{}", file_name("static", "zed")),
            BYTES,
        );
    }
    package.file(
        "app/src/main.rv",
        "extern \"C\" from \"zed\" { fn z_one() -> i32; }\nfn main() {}\n",
    );
    package.file(
        "util/src/lib.rv",
        "extern \"C\" from \"zed\" { fn z_two() -> i32; }\n",
    );
    let loaded = load_package(&package.0.join("app"));
    let found = errors(&loaded);
    assert!(
        matches!(found[..], [("E-MOD-NATIVE", message)]
            if message.contains("declared by two packages (`app` and `util`)")),
        "{found:?}"
    );
}

#[test]
fn a_library_without_a_digest_for_this_platform_is_missing() {
    let package = Package::new("platform");
    package.file(
        "ravum.toml",
        manifest(
            "app",
            &format!(
                "[native]\nzed = {{ kind = \"static\", path = \"native\", lib = \"zed\", sha256-plan9-mips = \"{}\" }}\n",
                sha256_hex(BYTES)
            ),
        ),
    );
    package.file(&format!("native/{}", file_name("static", "zed")), BYTES);
    package.file(
        "src/main.rv",
        "extern \"C\" from \"zed\" { fn z_one() -> i32; }\nfn main() {}\n",
    );
    let loaded = load_package(&package.0);
    let found = errors(&loaded);
    assert!(
        matches!(found[..], [("E-MOD-NATIVE-MISSING", message)]
            if message.contains("digest for platform")),
        "{found:?}"
    );
}
