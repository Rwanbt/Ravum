//! Usable 0.1, lot 9: `docs/guide/WRITE-A-SERVICE.md` shows the files of
//! `examples/task-tracker` as they are, and that service does what it says.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FILES: [&str; 3] = ["ravum.toml", "src/tasks.rv", "src/main.rv"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[test]
fn the_tutorial_shows_the_example_as_it_is() {
    let guide = read(&root().join("docs/guide/WRITE-A-SERVICE.md"));
    for file in FILES {
        let marker = format!("<!-- file: {file} -->\n");
        let after = guide.split_once(&marker).expect(file).1;
        let block = after.split_once('\n').unwrap().1;
        let block = block.split_once("\n```\n").unwrap().0;
        let source = read(&root().join("examples/task-tracker").join(file));
        assert_eq!(format!("{block}\n"), source, "{file} drifted");
    }
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rv-task-tracker-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("pkg/src")).unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    for file in FILES {
        let example = root().join("examples/task-tracker").join(file);
        fs::copy(example, dir.join("pkg").join(file)).unwrap();
    }
    dir
}

fn ravum(arguments: &[&str], package: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
        .args(arguments)
        .arg(package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{arguments:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Kills the service if an assertion leaves it running.
struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Service {
    fn start(binary: &Path, data: &Path) -> Self {
        let child = Command::new(binary)
            .arg(data)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self(child)
    }

    fn wait(&mut self, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(
                self.0.try_wait().unwrap().is_none() || done(),
                "ended early"
            );
            assert!(Instant::now() < deadline, "no answer from the service");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ask(&mut self, data: &Path, request: &str) -> String {
        let staged = data.join("request.tmp");
        fs::write(&staged, format!("{request}\n")).unwrap();
        fs::rename(staged, data.join("request")).unwrap();
        self.wait(|| !data.join("request").exists());
        read(&data.join("response"))
    }

    fn exit_code(mut self) -> Option<i32> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status.code();
            }
            assert!(Instant::now() < deadline, "the service did not stop");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn the_service_of_the_tutorial_saves_restarts_and_refuses_a_damaged_file() {
    let dir = scratch();
    let (package, data) = (dir.join("pkg"), dir.join("data"));
    ravum(&["test"], &package);
    ravum(&["build", "--release"], &package);
    let binary = package
        .join(".ravum/bin")
        .join(format!("task_tracker{}", std::env::consts::EXE_SUFFIX));
    let stop = || fs::write(data.join("stop"), "").unwrap();

    let mut service = Service::start(&binary, &data);
    assert_eq!(service.ask(&data, "add first"), "added 1\n");
    assert_eq!(service.ask(&data, "done 1"), "closed 1\n");
    assert_eq!(service.ask(&data, "done 9"), "error: no such task: 9\n");
    stop();
    assert_eq!(service.exit_code(), Some(0));
    assert_eq!(read(&data.join("tasks")), "done|first\n");
    assert_eq!(read(&data.join("tasks.backup")), "done|first\n");
    assert_eq!(read(&data.join("journal")).lines().count(), 3);

    let mut service = Service::start(&binary, &data);
    assert_eq!(service.ask(&data, "add second"), "added 2\n");
    assert_eq!(service.ask(&data, "list"), "done|first\nopen|second\n\n");
    stop();
    assert_eq!(service.exit_code(), Some(0));

    fs::write(data.join("tasks"), "junk\n").unwrap();
    assert_eq!(Service::start(&binary, &data).exit_code(), Some(1));
    assert_eq!(read(&data.join("tasks")), "junk\n");
    let _ = fs::remove_dir_all(dir);
}
