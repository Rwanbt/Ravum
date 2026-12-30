//! Shared by the seeded oracles `random_net`, `random_timeout` and
//! `random_hot_swap`: the generator's RNG, the publication (`ravum-lang run`,
//! built by rustc) and the two in-process engines, compared on exit status,
//! stdout and panic message.

#![allow(dead_code)] // each test target uses its own subset

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ravum_lang_ir::interp::{run_with_host_seeded, Output, RunOutcome, StdHost, DEFAULT_STEPS};
use ravum_lang_ir::Module;

/// SplitMix64.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len() as u64) as usize]
    }
}

/// `(first seed, count)` of a long campaign.
pub fn campaign_range(prefix: &str, count: u64) -> (u64, u64) {
    let env = |k: String, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    (
        env(format!("{prefix}_SEED"), 0),
        env(format!("{prefix}_COUNT"), count),
    )
}

/// One package directory, rewritten for each program.
pub struct Package(PathBuf);

impl Package {
    pub fn new(tag: &str) -> Self {
        // Two tests of one binary may use the same tag at the same time.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rv-{tag}-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("ravum.toml"),
            "[package]\nname = \"gen\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
        )
        .unwrap();
        Package(dir)
    }

    /// `ravum-lang run` of `source`: (exit status, stdout, stderr). A run that
    /// does not end is killed: the generator promises that every wait ends.
    pub fn publication(&self, source: &str, options: &[&str]) -> (i32, String, String) {
        std::fs::write(self.0.join("src/main.rv"), source).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_ravum-lang"))
            .arg("run")
            .args(options)
            .arg(&self.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let drain = |mut r: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut s = Vec::new();
                r.read_to_end(&mut s).unwrap();
                String::from_utf8_lossy(&s).into_owned()
            })
        };
        let out = drain(Box::new(child.stdout.take().unwrap()));
        let err = drain(Box::new(child.stderr.take().unwrap()));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > Duration::from_secs(180) {
                child.kill().unwrap();
                panic!("the publication did not end:\n{source}");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let code = status.code().unwrap_or(-1);
        (code, out.join().unwrap(), err.join().unwrap())
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn host() -> StdHost {
    StdHost::new(vec!["gen".into()])
}

/// The interpreter and a fresh JIT build of `ir`.
pub fn in_process(ir: &Module, seed: u64) -> [(&'static str, RunOutcome, Output); 2] {
    let jit = ravum_lang_jit::compile(ir).expect("JIT");
    let (r, out) = run_with_host_seeded(ir, "main", DEFAULT_STEPS, &mut host(), seed);
    let (rj, outj) = jit.run_with_host_seeded("main", DEFAULT_STEPS, &mut host(), seed);
    [("interp", r, out), ("jit", rj, outj)]
}

/// `None` when an engine's run is the publication's.
pub fn differs(
    name: &str,
    outcome: &RunOutcome,
    output: &Output,
    publication: &(i32, String, String),
) -> Option<String> {
    let (code, expected, stderr) = publication;
    let stdout = output.stdout.as_str();
    let (engine_code, message) = match outcome {
        RunOutcome::Value(_) => (0, None),
        RunOutcome::Exit(c) => (*c & 0xff, None),
        RunOutcome::Panic(_) => (
            1,
            Some(format!(
                "{}\n",
                output
                    .render_stop(outcome)
                    .replace("src/lib.rv", "src/main.rv")
            )),
        ),
        _ => (-1, None),
    };
    let same =
        engine_code == *code && stdout == expected && message.is_none_or(|m| stderr.contains(&m));
    (!same).then(|| {
        format!(
            "{name}: {} stdout {stdout:?}\nrustc code {code} stdout {expected:?}\nstderr {stderr}",
            output.render_stop(outcome)
        )
    })
}
