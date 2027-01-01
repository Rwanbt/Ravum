//! Command-line parsing (manual, dependency-free, deterministic).

use ravum_lang_sema::Profile;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::pipeline::BuildTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheAction {
    Status,
    Clean,
}

/// I/O journal of a `det` run (RFC-DETERMINISTIC-PROFILE-1 §2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Journal {
    Record(PathBuf),
    Replay(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Init {
        dir: PathBuf,
        lib: bool,
        force: bool,
    },
    Check {
        path: PathBuf,
        json: bool,
        profile: Profile,
        locked: bool,
        timings: bool,
        /// `--rt-entry <chemin::de::fonction>`: the `rt` entry point (T6).
        rt_entry: Option<String>,
        /// `--reload`: also check the reloadable-program contract.
        reload: bool,
        /// `--dsp-block`: check the DSP block contract and the `rt` profile.
        dsp_block: bool,
        /// `--sarif`: SARIF 2.1.0 on stdout instead of the human report (T19).
        sarif: bool,
        /// `--facts`: add the structured form of the `W-TYP-CERTAIN-PANIC`
        /// warnings to the `--json` report.
        facts: bool,
    },
    Build {
        path: PathBuf,
        release: bool,
        emit_rust: Option<PathBuf>,
        emit_ir: bool,
        target: BuildTarget,
        timings: bool,
        /// `--rt-entry <chemin::de::fonction>`: check the build with the `rt`
        /// rules applied to the functions reachable from this entry (T6).
        rt_entry: Option<String>,
        /// `--emit dsp-block`: build a DSP block `cdylib` (RFC-E11-DSP-BLOCK).
        dsp_block: bool,
        json: bool,
    },
    Run {
        path: PathBuf,
        args: Vec<OsString>,
        target: BuildTarget,
        json: bool,
        /// `--profile det [--seed N]` (RFC-DETERMINISTIC-PROFILE-1 DET-3).
        det_seed: Option<u64>,
        /// `--record FILE` / `--replay FILE` (DET-9, DET-10), with `--profile det`.
        journal: Option<Journal>,
    },
    Watch {
        path: PathBuf,
        run: bool,
        release: bool,
        /// Internal test hook: stop after N change-triggered rebuilds.
        max_rebuilds: Option<u64>,
        /// `--reload`: hot reload with state preservation (RFC-E11-HOT-RELOAD).
        reload: bool,
        /// `--backend jit`: native development backend with per-function hot
        /// swap (T15/T16) instead of `rustc`.
        jit: bool,
        /// `--entry NAME` (jit backend only): the function run after each
        /// accepted change.
        entry: Option<String>,
    },
    Test {
        path: PathBuf,
        filter: Option<String>,
        json: bool,
        /// `--profile det [--seeds N]`: run every test for seeds `0..N` (DET-5).
        det_seeds: Option<u64>,
        /// `--all`: execute every test, even those passed on identical inputs.
        all: bool,
    },
    Fmt {
        path: PathBuf,
        check: bool,
    },
    Lint {
        path: PathBuf,
        deny: Vec<String>,
        json: bool,
    },
    Doc {
        path: PathBuf,
        out: Option<PathBuf>,
    },
    Cache {
        action: CacheAction,
        path: PathBuf,
        /// `--user`: the per-user incremental cache instead of `.ravum/`.
        user: bool,
    },
    Doctor {
        json: bool,
    },
    Lsp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Help(Option<String>),
    Version,
    Command(Command),
}

/// [`parse`] on the operating system's arguments. Those of the program, after
/// `--`, are forwarded as they are (STD-4.2 is the program's to enforce); the
/// others must be UTF-8.
pub fn parse_os(raw: Vec<OsString>) -> Result<Invocation, String> {
    let split = raw.iter().position(|a| a == "--").unwrap_or(raw.len());
    let mut text = Vec::with_capacity(raw.len());
    for arg in &raw[..split] {
        let arg = arg
            .to_str()
            .ok_or_else(|| format!("argument is not valid UTF-8: {arg:?}"))?;
        text.push(arg.to_string());
    }
    text.extend(
        raw[split..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned()),
    );
    let mut invocation = parse(&text)?;
    if let Invocation::Command(Command::Run { args, .. }) = &mut invocation {
        if split < raw.len() {
            *args = raw[split + 1..].to_vec();
        }
    }
    Ok(invocation)
}

pub fn parse(raw: &[String]) -> Result<Invocation, String> {
    let Some(first) = raw.first() else {
        return Ok(Invocation::Help(None));
    };
    match first.as_str() {
        "--version" | "-V" | "version" => {
            if raw.len() > 1 {
                return Err("`--version` does not take arguments".to_string());
            }
            Ok(Invocation::Version)
        }
        "--help" | "-h" | "help" => {
            let topic = raw.get(1).cloned();
            if raw.len() > 2 {
                return Err("`help` takes at most one command name".to_string());
            }
            if let Some(unknown) = topic.as_deref().filter(|t| help_for(t).is_none()) {
                return Err(format!("unknown help topic `{unknown}`"));
            }
            Ok(Invocation::Help(topic))
        }
        command => parse_command(command, &raw[1..]).map(Invocation::Command),
    }
}

fn parse_command(name: &str, rest: &[String]) -> Result<Command, String> {
    match name {
        "init" => parse_init(rest),
        "check" => parse_check(rest),
        "build" => parse_build(rest),
        "run" => parse_run(rest),
        "watch" | "dev" => parse_watch(rest),
        "test" => parse_test(rest),
        "fmt" => parse_fmt(rest),
        "lint" => parse_lint(rest),
        "doc" => parse_doc(rest),
        "cache" => parse_cache(rest),
        "doctor" => parse_doctor(rest),
        "lsp" => parse_lsp(rest),
        other => Err(format!(
            "unknown command `{other}`; run `ravum-lang --help` for the supported commands"
        )),
    }
}

fn option_value(rest: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    rest.get(*index)
        .cloned()
        .ok_or_else(|| format!("`{flag}` requires a value"))
}

fn default_path() -> PathBuf {
    PathBuf::from(".")
}

fn parse_path_argument(arg: &str, path: &mut Option<PathBuf>) -> Result<(), String> {
    if path.is_some() {
        return Err(format!(
            "unexpected argument `{arg}` (only one PATH is accepted)"
        ));
    }
    *path = Some(PathBuf::from(arg));
    Ok(())
}

fn parse_init(rest: &[String]) -> Result<Command, String> {
    let mut dir: Option<PathBuf> = None;
    let mut lib = false;
    let mut force = false;
    for arg in rest {
        match arg.as_str() {
            "--lib" => lib = true,
            "--force" => force = true,
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `init`"))
            }
            other => parse_path_argument(other, &mut dir)?,
        }
    }
    let dir = dir.ok_or_else(|| "`init` requires a target directory".to_string())?;
    Ok(Command::Init { dir, lib, force })
}

fn parse_check(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut json = false;
    let mut profile = Profile::Core;
    let mut locked = false;
    let mut timings = false;
    let mut rt_entry: Option<String> = None;
    let mut reload = false;
    let mut dsp_block = false;
    let mut sarif = false;
    let mut facts = false;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--json" => json = true,
            "--sarif" => sarif = true,
            "--facts" => facts = true,
            "--reload" => reload = true,
            "--dsp-block" => dsp_block = true,
            "--locked" => locked = true,
            "--timings" => timings = true,
            "--profile" => {
                let value = option_value(rest, &mut i, "--profile")?;
                profile = parse_profile(&value)?;
            }
            "--rt-entry" => {
                rt_entry = Some(option_value(rest, &mut i, "--rt-entry")?);
            }
            other if other.starts_with("--profile=") => {
                let value = other.trim_start_matches("--profile=");
                profile = parse_profile(value)?;
            }
            other if other.starts_with("--rt-entry=") => {
                rt_entry = Some(other.trim_start_matches("--rt-entry=").to_string());
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `check`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    if rt_entry.is_some() && profile != Profile::Rt {
        return Err("`--rt-entry` requires `--profile rt`".to_string());
    }
    if sarif && json {
        return Err("`--sarif` and `--json` are exclusive".to_string());
    }
    if sarif && facts {
        return Err("`--sarif` and `--facts` are exclusive".to_string());
    }
    Ok(Command::Check {
        path: path.unwrap_or_else(default_path),
        json,
        profile,
        locked,
        timings,
        rt_entry,
        reload,
        dsp_block,
        sarif,
        facts,
    })
}

fn parse_profile(value: &str) -> Result<Profile, String> {
    Profile::parse(value)
        .ok_or_else(|| format!("invalid profile `{value}`; expected `core`, `pure`, `rt` or `det`"))
}

fn parse_target(value: &str, command: &str) -> Result<BuildTarget, String> {
    BuildTarget::parse(value).ok_or_else(|| {
        format!(
            "unknown target `{value}` for `{command}`; supported target: `wasm32-wasip1` \
             (native is the default)"
        )
    })
}

fn parse_build(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut release = false;
    let mut emit_rust: Option<PathBuf> = None;
    let mut emit_ir = false;
    let mut target = BuildTarget::Native;
    let mut timings = false;
    let mut rt_entry: Option<String> = None;
    let mut dsp_block = false;
    let mut json = false;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--json" => json = true,
            "--release" => release = true,
            "--emit" => match option_value(rest, &mut i, "--emit")?.as_str() {
                "dsp-block" => dsp_block = true,
                other => {
                    return Err(format!(
                        "unknown `--emit` value `{other}`; expected `dsp-block`"
                    ))
                }
            },
            "--emit=dsp-block" => dsp_block = true,
            "--emit-ir" => emit_ir = true,
            "--timings" => timings = true,
            "--emit-rust" => {
                let value = option_value(rest, &mut i, "--emit-rust")?;
                emit_rust = Some(PathBuf::from(value));
            }
            "--target" => {
                let value = option_value(rest, &mut i, "--target")?;
                target = parse_target(&value, "build")?;
            }
            "--rt-entry" => {
                rt_entry = Some(option_value(rest, &mut i, "--rt-entry")?);
            }
            other if other.starts_with("--emit-rust=") => {
                let value = other.trim_start_matches("--emit-rust=");
                emit_rust = Some(PathBuf::from(value));
            }
            other if other.starts_with("--target=") => {
                target = parse_target(other.trim_start_matches("--target="), "build")?;
            }
            other if other.starts_with("--rt-entry=") => {
                rt_entry = Some(other.trim_start_matches("--rt-entry=").to_string());
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `build`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    if dsp_block && (rt_entry.is_some() || target.is_wasm()) {
        return Err(
            "`--emit dsp-block` fixes the `rt` entry (`process_sample`) and the host target; \
             it takes neither `--rt-entry` nor `--target`"
                .to_string(),
        );
    }
    Ok(Command::Build {
        path: path.unwrap_or_else(default_path),
        release,
        emit_rust,
        emit_ir,
        target,
        timings,
        rt_entry,
        dsp_block,
        json,
    })
}

fn parse_run(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut child: Vec<OsString> = Vec::new();
    let mut target = BuildTarget::Native;
    let mut json = false;
    let mut det = false;
    let mut seed: Option<u64> = None;
    let mut journal: Option<Journal> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--" => {
                child.extend(rest[i + 1..].iter().map(OsString::from));
                break;
            }
            "--record" | "--replay" => {
                let value = option_value(rest, &mut i, arg)?;
                if journal.is_some() {
                    return Err("`--record` and `--replay` are exclusive".to_string());
                }
                journal = Some(if arg == "--record" {
                    Journal::Record(PathBuf::from(value))
                } else {
                    Journal::Replay(PathBuf::from(value))
                });
            }
            "--json" => json = true,
            "--profile" => {
                let value = option_value(rest, &mut i, "--profile")?;
                if parse_profile(&value)? != Profile::Det {
                    return Err(format!(
                        "`run --profile {value}`: only `det` changes how a program runs; \
                         check other profiles with `ravum-lang check --profile {value}`"
                    ));
                }
                det = true;
            }
            "--seed" => {
                let value = option_value(rest, &mut i, "--seed")?;
                seed = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| format!("invalid seed `{value}`; expected a u64"))?,
                );
            }
            "--target" => {
                let value = option_value(rest, &mut i, "--target")?;
                target = parse_target(&value, "run")?;
            }
            other if other.starts_with("--target=") => {
                target = parse_target(other.trim_start_matches("--target="), "run")?;
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!(
                    "unknown option `{other}` for `run`; child arguments go after `--`"
                ));
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    if seed.is_some() && !det {
        return Err("`--seed` requires `--profile det`".to_string());
    }
    if det && target.is_wasm() {
        return Err("`--profile det` runs native programs only".to_string());
    }
    if journal.is_some() && !det {
        return Err("`--record`/`--replay` require `--profile det`".to_string());
    }
    if matches!(journal, Some(Journal::Replay(_))) && seed.is_some() {
        return Err("`--replay` reads the seed from the journal; do not pass `--seed`".to_string());
    }
    Ok(Command::Run {
        path: path.unwrap_or_else(default_path),
        args: child,
        target,
        json,
        det_seed: det.then(|| seed.unwrap_or(0)),
        journal,
    })
}

fn parse_watch(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut run = false;
    let mut release = false;
    let mut max_rebuilds: Option<u64> = None;
    let mut reload = false;
    let mut jit = false;
    let mut entry: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--run" => run = true,
            "--reload" => reload = true,
            "--backend" => {
                let value = option_value(rest, &mut i, "--backend")?;
                jit = parse_backend(&value)?;
            }
            other if other.starts_with("--backend=") => {
                jit = parse_backend(other.trim_start_matches("--backend="))?;
            }
            "--entry" => entry = Some(option_value(rest, &mut i, "--entry")?),
            other if other.starts_with("--entry=") => {
                entry = Some(other.trim_start_matches("--entry=").to_string());
            }
            "--release" => release = true,
            "--max-rebuilds" => {
                let value = option_value(rest, &mut i, "--max-rebuilds")?;
                max_rebuilds = Some(parse_max_rebuilds(&value)?);
            }
            other if other.starts_with("--max-rebuilds=") => {
                max_rebuilds = Some(parse_max_rebuilds(
                    other.trim_start_matches("--max-rebuilds="),
                )?);
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `watch`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    if reload && (run || max_rebuilds.is_some()) {
        return Err(
            "`--reload` runs the module itself; it takes neither `--run` nor `--max-rebuilds`"
                .to_string(),
        );
    }
    if jit && (run || reload || release) {
        return Err(
            "`--backend jit` runs the program in process; it takes neither `--run`, `--reload` nor `--release`"
                .to_string(),
        );
    }
    if entry.is_some() && !jit {
        return Err("`--entry` requires `--backend jit`".to_string());
    }
    Ok(Command::Watch {
        path: path.unwrap_or_else(default_path),
        run,
        release,
        max_rebuilds,
        reload,
        jit,
        entry,
    })
}

fn parse_backend(value: &str) -> Result<bool, String> {
    match value {
        "jit" => Ok(true),
        "rustc" => Ok(false),
        other => Err(format!(
            "unknown backend `{other}` (expected `rustc` or `jit`)"
        )),
    }
}

fn parse_max_rebuilds(value: &str) -> Result<u64, String> {
    value.parse::<u64>().map_err(|_| {
        format!("invalid `--max-rebuilds` value `{value}`; expected a non-negative integer")
    })
}

fn parse_test(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut filter: Option<String> = None;
    let mut json = false;
    let mut det = false;
    let mut all = false;
    let mut seeds: Option<u64> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--json" => json = true,
            "--all" => all = true,
            "--profile" => {
                let value = option_value(rest, &mut i, "--profile")?;
                if parse_profile(&value)? != Profile::Det {
                    return Err(format!(
                        "`test --profile {value}`: only `det` changes how tests run; \
                         check other profiles with `ravum-lang check --profile {value}`"
                    ));
                }
                det = true;
            }
            "--seeds" => {
                let value = option_value(rest, &mut i, "--seeds")?;
                seeds = Some(
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=10_000).contains(n))
                        .ok_or_else(|| format!("invalid `--seeds {value}`; expected 1..=10000"))?,
                );
            }
            "--filter" => filter = Some(option_value(rest, &mut i, "--filter")?),
            other if other.starts_with("--filter=") => {
                filter = Some(other.trim_start_matches("--filter=").to_string());
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `test`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    if seeds.is_some() && !det {
        return Err("`--seeds` requires `--profile det`".to_string());
    }
    Ok(Command::Test {
        path: path.unwrap_or_else(default_path),
        filter,
        json,
        det_seeds: det.then(|| seeds.unwrap_or(1)),
        all,
    })
}

fn parse_fmt(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut check = false;
    for arg in rest {
        match arg.as_str() {
            "--check" => check = true,
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `fmt`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
    }
    Ok(Command::Fmt {
        path: path.unwrap_or_else(default_path),
        check,
    })
}

fn parse_lint(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut deny: Vec<String> = Vec::new();
    let mut json = false;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--json" => json = true,
            "--deny" => deny.push(option_value(rest, &mut i, "--deny")?),
            other if other.starts_with("--deny=") => {
                deny.push(other.trim_start_matches("--deny=").to_string());
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `lint`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    Ok(Command::Lint {
        path: path.unwrap_or_else(default_path),
        deny,
        json,
    })
}

fn parse_doc(rest: &[String]) -> Result<Command, String> {
    let mut path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--out" => out = Some(PathBuf::from(option_value(rest, &mut i, "--out")?)),
            other if other.starts_with("--out=") => {
                out = Some(PathBuf::from(other.trim_start_matches("--out=")));
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `doc`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
        i += 1;
    }
    Ok(Command::Doc {
        path: path.unwrap_or_else(default_path),
        out,
    })
}

fn parse_cache(rest: &[String]) -> Result<Command, String> {
    let mut action: Option<CacheAction> = None;
    let mut path: Option<PathBuf> = None;
    let mut user = false;
    for arg in rest {
        match arg.as_str() {
            "--user" => user = true,
            "status" if action.is_none() => action = Some(CacheAction::Status),
            "clean" if action.is_none() => action = Some(CacheAction::Clean),
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option `{other}` for `cache`"))
            }
            other => parse_path_argument(other, &mut path)?,
        }
    }
    let action = action.ok_or_else(|| {
        "`cache` requires an action: `ravum-lang cache status` or `ravum-lang cache clean`"
            .to_string()
    })?;
    if user && path.is_some() {
        return Err("`cache --user` takes no path".to_string());
    }
    Ok(Command::Cache {
        user,
        action,
        path: path.unwrap_or_else(default_path),
    })
}

fn parse_doctor(rest: &[String]) -> Result<Command, String> {
    let mut json = false;
    for arg in rest {
        match arg.as_str() {
            "--json" => json = true,
            other => return Err(format!("unknown option `{other}` for `doctor`")),
        }
    }
    Ok(Command::Doctor { json })
}

fn parse_lsp(rest: &[String]) -> Result<Command, String> {
    if let Some(other) = rest.first() {
        return Err(format!(
            "`lsp` takes no arguments (it speaks LSP on stdin/stdout); got `{other}`"
        ));
    }
    Ok(Command::Lsp)
}

// ---------------------------------------------------------------------------
// Help text
// ---------------------------------------------------------------------------

pub fn help_text() -> String {
    format!(
        "ravum-lang {} — Ravum Core 1.0 toolchain

USAGE:
    ravum-lang <COMMAND> [OPTIONS]

COMMANDS:
    init <dir> [--lib] [--force]        Create a package (`ravum.toml` + `src/`)
    check [PATH] [--json|--sarif] [--profile core|pure|rt|det] [--rt-entry FN] [--locked] [--timings] [--facts]
                                        Load, resolve and check a package or a `.rv` file
    build [PATH] [--release] [--target TRIPLE] [--emit-rust FILE] [--emit-ir] [--rt-entry FN] [--timings] [--json]
                                        Check, generate Rust and compile it with `rustc`
    run [PATH] [--json] [--target TRIPLE] [--profile det [--seed N] [--record|--replay FILE]] [-- ARGS...]
                                        Build, then run the binary (args/stdin/stdout/stderr forwarded)
    watch [PATH] [--run|--reload] [--release]  Poll sources and rebuild on change (alias: `dev`)
    watch [PATH] --backend jit [--entry NAME]  Native in-process backend, per-function hot swap
    test [PATH] [--filter TEXT] [--all] [--json] [--profile det [--seeds N]]
                                        Build the test runner, run it, parse `test ... ok/FAILED`
    fmt [PATH] [--check]                Format every `.rv` file, or verify with `--check`
    lint [PATH] [--deny CODE]... [--json]  Report checker warnings; `--deny` turns one into an error
    doc [PATH] [--out DIR]              Generate Markdown API documentation for public items
    cache status|clean [PATH]           Inspect or remove the package `.ravum/` cache
    lsp                                 Start the language server on stdin/stdout (LSP 3.17)
    doctor [--json]                     Diagnose rustc, paths, cache and frontend stages
    help [COMMAND]                      Show this help or one command
    --version, -V                       Print the toolchain and language edition

NOT IMPLEMENTED (explicit, never a fake success):
    (none)                              Every documented command runs the real pipeline.
                                        Unsupported *language* features are rejected by the
                                        checker with a stable `E-UNSUPPORTED-*` code.

PATHS:
    PATH defaults to the current directory. A directory must contain `ravum.toml`;
    a single `.rv` file is loaded as a standalone program (no manifest, no lockfile).

TARGETS (build/run):
    native (default)        host executable
    wasm32-wasip1           `.wasm` via `rustc --target`, run through Node.js WASI

EXIT CODES:
    0  success
    1  compilation/diagnostic/test failure or a safe operational refusal
    2  invalid command line
    3  external tool missing (`rustc`)

JSON (`check`, `build`, `test`, `lint`, `doctor` with --json), schema_version 1, stdout only:
    {{schema_version, command, success, diagnostics, summary}}
    diagnostics: [{{code, severity, message, file, line, column, end_line,
                   end_column, notes}}], package-relative paths where possible.

NOTE:
    check/build/run/test/fmt/lint/doc run the real pipeline. When a frontend
    stage is still a stub in this build, the command reports that internal
    diagnostic and exits 1; it never reports a false success.
",
        env!("CARGO_PKG_VERSION")
    )
}

pub fn help_for(topic: &str) -> Option<String> {
    let body = match topic {
        "init" => "USAGE: ravum-lang init <dir> [--lib] [--force]\n\n\
                   Creates `ravum.toml`, `src/main.rv` (or `src/lib.rv` with --lib) and a\n\
                   `.gitignore` that ignores `.ravum/`. Refuses a non-empty directory\n\
                   unless --force is given; --force overwrites only the generated files.\n",
        "check" => "USAGE: ravum-lang check [PATH] [--json|--sarif] [--profile core|pure|rt|det] \
                    [--rt-entry FN] [--locked] [--timings]\n\n\
                    Loads the package (manifest, dependency graph, modules), validates the\n\
                    lockfile and runs the checker. Exit 0 when there is no error; warnings do\n\
                    not fail unless a later lint --deny turns them into errors.\n\
                    Parsing and ownership checks use up to 8 threads; RAVUM_JOBS=1 (any\n\
                    command) starts none, as does a memory limit (`ulimit -v` or `-d`, Linux).\n\
                    `--rt-entry <module::function>` (with `--profile rt`) applies the `rt`\n\
                    rules (forbidden effects and traps) only to the functions reachable from\n\
                    that entry (T6, RFC-RT-TRAPS-1, PENDING_HUMAN_APPROVAL); without it the\n\
                    whole package keeps the historical `rt` check.\n",
        "build" => "USAGE: ravum-lang build [PATH] [--release] [--target TRIPLE] \
                    [--emit-rust FILE] [--emit-ir] [--rt-entry FN] [--timings] [--json]\n\n\
                    Checks the package, generates safe Rust and compiles it with\n\
                    `rustc --edition 2021 -C overflow-checks=on -C debuginfo=2`.\n\
                    `--rt-entry <module::function>` checks the build with the `rt` profile\n\
                    applied to the functions reachable from that entry (T6).\n\
                    Artifacts: `<package>/.ravum/gen/main.rs`, `<package>/.ravum/bin/<name>`\n\
                    (library packages: `.ravum/lib/<name>.rlib`).\n\
                    `--target wasm32-wasip1` writes `.ravum/bin/<name>.wasm`; it requires the\n\
                    `wasm32-wasip1` rustc target. --emit-ir dumps the checked facts; it is not\n\
                    a stable IR. --json writes one JSON object on stdout and moves the other\n\
                    output to stderr.\n",
        "run" => "USAGE: ravum-lang run [PATH] [--json] [--target TRIPLE] [-- ARGS...]\n\n\
                  Builds the binary crate, then executes it from the package root with stdin,\n\
                  stdout, stderr and the exit code forwarded. Child arguments must follow `--`.\n\
                  `--target wasm32-wasip1` runs the `.wasm` artifact through Node.js WASI\n\
                  (Node.js 22+; `RAVUM_NODE` overrides the executable). --json writes one\n\
                  JSON object on stdout and forwards the program's stdout to stderr.\n",
        "watch" | "dev" => "USAGE: ravum-lang watch [PATH] [--run|--reload] [--release]   (alias: dev)\n\
                    \x20      ravum-lang watch [PATH] --backend jit [--entry NAME]\n\n\
                    Default mode (rustc backend):\n\
                    Polls `.rv`, `ravum.toml` and `ravum.lock` (250 ms, no external dependency),\n\
                    ignoring `.ravum/`, `target/` and `*.ravum-tmp`. Rebuild + restart with\n\
                    continuity of service: the previous version keeps running until a new build\n\
                    is ready and valid, then it is stopped and replaced. This is NOT hot code\n\
                    replacement and no state is preserved. A failed build is reported, the old\n\
                    version keeps running and polling continues. Ctrl+C stops cleanly and reaps\n\
                    the child. --run also starts the program after each build. Internal test\n\
                    hook: `--max-rebuilds N` stops after N rebuild events (`N = 0`: after the\n\
                    initial build).\n\n\
                    --reload (not with --run): for a program with a reload contract\n\
                    (`State`, `init`, `step`, optional `migrate`), swaps the new code into the\n\
                    running process and keeps its state; an incompatible state schema is\n\
                    refused and the running module is kept.\n\n\
                    --backend jit (not with --run/--reload/--release): development backend\n\
                    in the watching process, recompiles only the changed functions and runs\n\
                    the entry after each accepted version. --entry NAME picks a function\n\
                    without parameters (default `main`; `process_sample` for a DSP block).\n\
                    What the backend does not cover is refused by name.\n",
        "test" => "USAGE: ravum-lang test [PATH] [--filter TEXT] [--all] [--json]\n\n\
                   Builds the generated test runner and executes it (`test <name> ... ok/FAILED`),\n\
                   then validates the reported counts and verdicts against the tests declared by\n\
                   the checked program. Exit 1 if a test fails, the run is partial, the summary\n\
                   and the exit code disagree, or the runner exits non-zero. --filter is\n\
                   forwarded to the runner (substring match on the test name); the CLI checks\n\
                   the reported filter accounting (`test result: ... K filtered out`) and fails\n\
                   closed with an explicit message when the runner does not report it.\n\
                   When every test is pure (no effect but alloc and panic; no unsafe,\n\
                   extern or native code) and nothing at all changed since they all passed,\n\
                   nothing is built or run: each is listed as `cached (not executed)`\n\
                   (Unix, never in CI). --all runs them anyway; RAVUM_TEST_CACHE=0 disables\n\
                   it; `cache clean --user` empties it.\n",
        "fmt" => "USAGE: ravum-lang fmt [PATH] [--check]\n\n\
                  Formats every `.rv` file under `src/` (or the given file) with the Ravum\n\
                  formatter. --check writes nothing and exits 1 if a file would change.\n",
        "lint" => "USAGE: ravum-lang lint [PATH] [--deny CODE]... [--json]\n\n\
                   Runs the checker and reports its warnings (W-*). --deny CODE turns a matching\n\
                   warning into a failure; --deny all denies every warning. Only documented\n\
                   checker warnings are reported; no extra heuristic rules are invented.\n\
                   --json writes one JSON object on stdout.\n",
        "doc" => "USAGE: ravum-lang doc [PATH] [--out DIR]\n\n\
                  Generates `index.md` documenting public functions, types, constants, modules\n\
                  and effects from the AST. Default output: `<package>/.ravum/doc/`. No HTML.\n",
        "cache" => "USAGE: ravum-lang cache status|clean [PATH | --user]\n\n\
                    status: size, entries and GC policy of `<package>/.ravum/`.\n\
                    Only `watch` evicts: old build directories of its own session.\n\
                    clean: safely removes only `<package>/.ravum/` (never a symlink).\n\
                    --user: the per-user rustc incremental cache of debug builds\n\
                    (Unix; RAVUM_CACHE_DIR, RAVUM_INCREMENTAL=0, RAVUM_INCREMENTAL_MAX_MB).\n",
        "doctor" => "USAGE: ravum-lang doctor [--json]\n\n\
                     Reports rustc presence/version, edition, paths, cache and whether the\n\
                     parser/checker/codegen stages are ready or still stubs. Exit 3 if rustc\n\
                     is missing.\n",
        "lsp" => "USAGE: ravum-lang lsp\n\n\
                  Starts the Ravum language server on stdin/stdout (JSON-RPC 2.0, LSP 3.17\n\
                  base protocol, `Content-Length` framing). Nothing but protocol bytes is\n\
                  written to stdout; diagnostics and errors go to stderr.\n\n\
                  Implemented: initialize/shutdown/exit, incremental document sync\n\
                  (`didOpen`/`didChange`/`didSave`/`didClose`, unsaved buffers analysed from\n\
                  memory), publishDiagnostics (syntax + semantic, same codes as `check`),\n\
                  hover, go to definition, find references, rename, completion, document\n\
                  symbols, workspace symbols, and whole-document formatting.\n\n\
                  Not implemented (the server answers with a JSON-RPC error, never a fake\n\
                  success): code actions, semantic tokens, inlay hints, signature help,\n\
                  workspace file edits. See docs/qualification/LSP.md.\n",
        _ => return None,
    };
    Some(format!(
        "ravum-lang {}\n\n{body}",
        env!("CARGO_PKG_VERSION")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_arguments_prints_help() {
        assert_eq!(parse(&[]).unwrap(), Invocation::Help(None));
    }

    #[test]
    fn help_watch_lists_every_mode() {
        let text = help_for("watch").unwrap();
        for mode in ["--run", "--reload", "--backend jit", "--entry NAME"] {
            assert!(text.contains(mode), "{mode}: {text}");
        }
    }

    #[test]
    fn version_is_recognized() {
        assert_eq!(parse(&args(&["--version"])).unwrap(), Invocation::Version);
    }

    #[test]
    fn unknown_command_is_usage_error() {
        assert!(parse(&args(&["nope"])).is_err());
    }

    #[test]
    fn check_defaults_to_current_directory() {
        let parsed = parse(&args(&["check", "--json"])).unwrap();
        match parsed {
            Invocation::Command(Command::Check {
                path, json, locked, ..
            }) => {
                assert_eq!(path, PathBuf::from("."));
                assert!(json);
                assert!(!locked);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn invalid_profile_is_usage_error() {
        assert!(parse(&args(&["check", "--profile", "fast"])).is_err());
    }

    #[test]
    fn rt_entry_is_parsed_and_requires_the_rt_profile() {
        assert!(
            parse(&args(&["check", "--rt-entry", "process"])).is_err(),
            "`--rt-entry` without `--profile rt` is a usage error"
        );
        assert!(
            parse(&args(&[
                "check",
                "--profile",
                "pure",
                "--rt-entry",
                "process"
            ]))
            .is_err(),
            "only the `rt` profile takes an entry point"
        );
        match parse(&args(&[
            "check",
            "--profile",
            "rt",
            "--rt-entry",
            "dsp::process",
        ]))
        .unwrap()
        {
            Invocation::Command(Command::Check {
                profile, rt_entry, ..
            }) => {
                assert_eq!(profile, Profile::Rt);
                assert_eq!(rt_entry.as_deref(), Some("dsp::process"));
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse(&args(&["build", "pkg", "--rt-entry=process"])).unwrap() {
            Invocation::Command(Command::Build { rt_entry, .. }) => {
                assert_eq!(rt_entry.as_deref(), Some("process"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn run_accepts_json_before_the_child_arguments() {
        match parse(&args(&["run", "--json", "pkg", "--", "--json"])).unwrap() {
            Invocation::Command(Command::Run {
                path, args, json, ..
            }) => {
                assert_eq!(path, PathBuf::from("pkg"));
                assert!(json);
                assert_eq!(args, vec![OsString::from("--json")]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn run_separates_child_arguments() {
        let parsed = parse(&args(&["run", "pkg", "--", "--flag", "x"])).unwrap();
        match parsed {
            Invocation::Command(Command::Run { path, args, .. }) => {
                assert_eq!(path, PathBuf::from("pkg"));
                assert_eq!(args, vec![OsString::from("--flag"), OsString::from("x")]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn watch_and_dev_parse_flags() {
        for command in ["watch", "dev"] {
            let parsed = parse(&args(&[
                command,
                "pkg",
                "--run",
                "--release",
                "--max-rebuilds",
                "2",
            ]))
            .unwrap();
            match parsed {
                Invocation::Command(Command::Watch {
                    path,
                    run,
                    release,
                    max_rebuilds,
                    reload,
                    jit,
                    entry,
                }) => {
                    assert_eq!(path, PathBuf::from("pkg"));
                    assert!(run);
                    assert!(release);
                    assert_eq!(max_rebuilds, Some(2));
                    assert!(!reload);
                    assert!(!jit, "the default backend stays rustc");
                    assert_eq!(entry, None);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn watch_backend_jit_parses_and_excludes_rustc_only_flags() {
        match parse(&args(&[
            "watch",
            "--backend",
            "jit",
            "--entry",
            "check",
            "pkg",
        ]))
        .unwrap()
        {
            Invocation::Command(Command::Watch { jit, entry, .. }) => {
                assert!(jit);
                assert_eq!(entry.as_deref(), Some("check"));
            }
            other => panic!("{other:?}"),
        }
        assert!(parse(&args(&["watch", "--backend=jit", "--run"])).is_err());
        assert!(parse(&args(&["watch", "--backend", "jit", "--reload"])).is_err());
        assert!(parse(&args(&["watch", "--backend", "gcc"])).is_err());
        assert!(parse(&args(&["watch", "--entry", "main"])).is_err());
    }

    #[test]
    fn watch_reload_parses_and_excludes_run() {
        match parse(&args(&["watch", "--reload", "pkg"])).unwrap() {
            Invocation::Command(Command::Watch { reload, run, .. }) => {
                assert!(reload);
                assert!(!run);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(parse(&args(&["watch", "--reload", "--run"])).is_err());
        assert!(parse(&args(&["watch", "--reload", "--max-rebuilds", "1"])).is_err());
        match parse(&args(&["check", "--reload", "pkg"])).unwrap() {
            Invocation::Command(Command::Check { reload, .. }) => assert!(reload),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn build_emit_dsp_block_parses_and_fixes_the_entry() {
        match parse(&args(&["build", "--emit", "dsp-block", "pkg"])).unwrap() {
            Invocation::Command(Command::Build { dsp_block, .. }) => assert!(dsp_block),
            other => panic!("unexpected {other:?}"),
        }
        assert!(parse(&args(&["build", "--emit=dsp-block"])).is_ok());
        assert!(parse(&args(&["build", "--emit", "wat"])).is_err());
        assert!(parse(&args(&["build", "--emit", "dsp-block", "--rt-entry", "f"])).is_err());
        assert!(parse(&args(&[
            "build",
            "--emit",
            "dsp-block",
            "--target",
            "wasm32-wasip1"
        ]))
        .is_err());
        match parse(&args(&["check", "--dsp-block"])).unwrap() {
            Invocation::Command(Command::Check { dsp_block, .. }) => assert!(dsp_block),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn watch_rejects_invalid_max_rebuilds() {
        assert!(parse(&args(&["watch", "--max-rebuilds", "nope"])).is_err());
        assert!(parse(&args(&["watch", "--max-rebuilds"])).is_err());
    }

    #[test]
    fn build_and_run_parse_wasm_target() {
        match parse(&args(&["build", "pkg", "--target", "wasm32-wasip1"])).unwrap() {
            Invocation::Command(Command::Build { target, path, .. }) => {
                assert_eq!(target, BuildTarget::Wasm32WasiP1);
                assert_eq!(path, PathBuf::from("pkg"));
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse(&args(&["run", "--target=wasm32-wasip1", "pkg", "--", "a"])).unwrap() {
            Invocation::Command(Command::Run {
                target, args, path, ..
            }) => {
                assert_eq!(target, BuildTarget::Wasm32WasiP1);
                assert_eq!(path, PathBuf::from("pkg"));
                assert_eq!(args, vec![OsString::from("a")]);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(parse(&args(&["build", "--target", "x86_64-unknown-none"])).is_err());
        assert!(parse(&args(&["run", "--target", "wasm32-wasi"])).is_err());
    }

    #[test]
    fn cache_requires_action() {
        assert!(parse(&args(&["cache"])).is_err());
        assert!(parse(&args(&["cache", "status"])).is_ok());
        assert!(parse(&args(&["cache", "clean"])).is_ok());
    }

    #[test]
    fn lsp_is_advertised_and_takes_no_options() {
        let text = help_text();
        assert!(text.contains("lsp"));
        assert!(text.contains("language server"));
        assert!(text.contains("NOT IMPLEMENTED"));
        assert_eq!(
            parse(&args(&["lsp"])).unwrap(),
            Invocation::Command(Command::Lsp)
        );
        assert!(parse(&args(&["lsp", "--json"])).is_err());
    }
}
