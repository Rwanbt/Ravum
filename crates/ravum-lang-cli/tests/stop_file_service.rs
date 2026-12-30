//! DEC-1230-2: `examples/stop-file` stops on its stop file. The request in
//! progress is saved first, and a stop file left before the start is obeyed.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-stop-file-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("pkg/src")).unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stop-file");
    for file in ["ravum.toml", "src/main.rv"] {
        fs::copy(example.join(file), dir.join("pkg").join(file)).unwrap();
    }
    dir
}

fn start(binary: &Path, data: &Path) -> Child {
    Command::new(binary)
        .arg(data)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The rest of the output, once the service has exited with success. A service
/// that ignores its stop file is killed rather than left running.
fn finish(mut child: Child, output: &mut impl Read) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the service did not stop");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    rest
}

#[test]
fn the_service_saves_the_request_in_progress_then_obeys_a_leftover_stop() {
    let dir = scratch();
    let data = dir.join("data");
    let built = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .arg("build")
        .arg(dir.join("pkg"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let binary = dir
        .join("pkg/.ravum/bin")
        .join(format!("stop_file{}", std::env::consts::EXE_SUFFIX));

    // Stop asked while a request is running.
    fs::write(data.join("request"), "first\n").unwrap();
    let mut child = start(&binary, &data);
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while line != "working\n" {
        line.clear();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "ended early");
    }
    fs::write(data.join("stop"), "").unwrap();
    assert_eq!(finish(child, &mut output), "saved\nstopped\n");
    assert_eq!(fs::read_to_string(data.join("store")).unwrap(), "first\n");
    assert!(!data.join("request").exists() && !data.join("stop").exists());

    // Stop file already there: nothing is taken, and it is consumed.
    fs::write(data.join("request"), "second\n").unwrap();
    fs::write(data.join("stop"), "").unwrap();
    let mut child = start(&binary, &data);
    let mut output = child.stdout.take().unwrap();
    assert_eq!(finish(child, &mut output), "ready\nstopped\n");
    assert_eq!(fs::read_to_string(data.join("store")).unwrap(), "first\n");
    assert!(data.join("request").exists() && !data.join("stop").exists());
    let _ = fs::remove_dir_all(dir);
}
