//! `publishDiagnostics` must follow the analysed snapshot, at protocol level
//! (in-process `Server::handle`, so there is nothing to wait for).

use std::path::PathBuf;

use ravum_lang_lsp::paths::path_to_uri;
use ravum_lang_lsp::Server;
use serde_json::{json, Value};

const BROKEN_UTIL: &str = "pub fn value() -> i64 effects() {\n    return true;\n}\n";
const FIXED_UTIL: &str = "pub fn value() -> i64 effects() {\n    return 1;\n}\n";
const MAIN: &str =
    "mod util;\n\nfn main() -> () effects() {\n    let x: i64 = util::value();\n    drop(x);\n}\n";

struct Session {
    root: PathBuf,
    server: Server,
}

impl Session {
    fn new(tag: &str, main: &str, util: &str) -> Self {
        let root = std::env::temp_dir().join(format!("rv-lsp-stale-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("ravum.toml"),
            "[package]\nname = \"lspstale\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        std::fs::write(root.join("src/main.rv"), main).unwrap();
        std::fs::write(root.join("src/util.rv"), util).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        let mut server = Server::new();
        server.handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"rootUri":path_to_uri(&root),"capabilities":{}}}));
        Self { root, server }
    }

    fn uri(&self, file: &str) -> String {
        path_to_uri(&self.root.join("src").join(file))
    }

    fn notify(&mut self, method: &str, params: Value) -> Vec<Value> {
        let out = self
            .server
            .handle(&json!({"jsonrpc":"2.0","method":method,"params":params}));
        self.server.idle();
        out
    }

    fn open_main(&mut self, text: &str) -> Vec<Value> {
        let uri = self.uri("main.rv");
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"ravum","version":1,"text":text}}),
        )
    }

    fn watched(&mut self) -> Vec<Value> {
        self.notify("workspace/didChangeWatchedFiles", json!({"changes":[]}))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn published<'a>(out: &'a [Value], uri: &str) -> Option<&'a Value> {
    out.iter()
        .map(|message| &message["params"])
        .find(|params| params["uri"] == uri)
}

fn count(params: &Value) -> usize {
    params["diagnostics"].as_array().unwrap().len()
}

#[test]
fn closed_file_fixed_on_disk_is_cleared() {
    let mut session = Session::new("fixed", MAIN, BROKEN_UTIL);
    let util = session.uri("util.rv");
    let first = session.open_main(MAIN);
    assert!(count(published(&first, &util).expect("util diagnosed")) > 0);

    // Still broken on disk: nothing is cleared, nothing is re-sent.
    assert!(published(&session.watched(), &util).is_none());

    std::fs::write(session.root.join("src/util.rv"), FIXED_UTIL).unwrap();
    let out = session.watched();
    assert_eq!(count(published(&out, &util).expect("util cleared")), 0);
    // Cleared once, not on every following analysis.
    assert!(published(&session.watched(), &util).is_none());
}

#[test]
fn file_leaving_the_package_is_cleared() {
    let mut session = Session::new("removed", MAIN, BROKEN_UTIL);
    let util = session.uri("util.rv");
    let main = session.uri("main.rv");
    session.open_main(MAIN);
    std::fs::remove_file(session.root.join("src/util.rv")).unwrap();
    let out = session.notify(
        "textDocument/didChange",
        json!({"textDocument":{"uri":main,"version":2},
            "contentChanges":[{"text":"fn main() -> () effects() {}\n"}]}),
    );
    assert_eq!(count(published(&out, &util).expect("util cleared")), 0);
}

#[test]
fn publication_carries_the_document_version() {
    let mut session = Session::new("version", MAIN, BROKEN_UTIL);
    let util = session.uri("util.rv");
    let main = session.uri("main.rv");
    let first = session.open_main(MAIN);
    assert_eq!(published(&first, &main).unwrap()["version"], 1);
    assert!(published(&first, &util).unwrap().get("version").is_none());

    // Same diagnostic set, new version: the client must learn it was analysed.
    let out = session.notify(
        "textDocument/didChange",
        json!({"textDocument":{"uri":main,"version":2},
            "contentChanges":[{"text":format!("{MAIN}// edit\n")}]}),
    );
    assert_eq!(published(&out, &main).expect("v2 published")["version"], 2);
}

#[test]
fn secondary_locations_are_related_information() {
    let main = "fn take(s: String) -> () effects() {\n    drop(s);\n}\n\nfn main() -> () effects() {\n    let s: String = String::from(\"a\");\n    take(s);\n    take(s);\n}\n";
    let mut session = Session::new("related", main, FIXED_UTIL);
    let uri = session.uri("main.rv");
    let out = session.open_main(main);
    let diagnostics = published(&out, &uri).unwrap()["diagnostics"]
        .as_array()
        .unwrap()
        .clone();
    let related = diagnostics
        .iter()
        .find_map(|d| d["relatedInformation"].as_array())
        .unwrap_or_else(|| panic!("no relatedInformation in {diagnostics:?}"));
    assert_eq!(related[0]["location"]["uri"], uri.as_str());
    assert_eq!(related[0]["location"]["range"]["start"]["line"], 6);
    assert!(!related[0]["message"].as_str().unwrap().is_empty());
}

#[test]
fn certain_panic_is_published_as_a_warning() {
    let main = "mod util;\n\nfn main() -> () effects() {\n    let _x = 1 / 0;\n}\n";
    let mut session = Session::new("certain", main, FIXED_UTIL);
    let uri = session.uri("main.rv");
    let out = session.open_main(main);
    let diagnostics = &published(&out, &uri).expect("main diagnosed")["diagnostics"];
    assert_eq!(diagnostics[0]["code"], "W-TYP-CERTAIN-PANIC");
    assert_eq!(diagnostics[0]["severity"], 2);
}
