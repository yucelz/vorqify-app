//! Starts and stops the engine, which is a program of its own.
//!
//! Between it and us there is a small guard, which is this program again. If the
//! agent ends for any reason, even a crash, the guard's input closes and it stops the
//! engine. So the engine never keeps the owner's GPU busy by itself.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::process::{Child, ChildStdin, Command};
use tokio::time::{sleep, timeout};
use vorqify_network::http;
use vorqify_network::orders::Speed;

use crate::computer;
use crate::lock::{self, Allowed};

/// The program inside the packed engine.
pub const PROGRAM: &str = "skippy";
/// A part of 6 GB from a slow disk takes minutes.
const LOADING: Duration = Duration::from_secs(600);
/// How many seconds the other parts may take to read a question. vorqify-server waits as long.
const READING: &str = "180";
const STOPPING: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_millis(100);
const TEST_TIMEOUT: Duration = Duration::from_secs(180);
const TEST_CONTEXT: u32 = 2048;
const TEST_WORDS: u32 = 128;
const HERE: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// Which processor or card the engine computes on.
#[derive(Clone, Debug, PartialEq)]
pub enum Device {
    /// The name that NVIDIA's driver gives this card.
    Card(String),
    Processor,
}

impl Device {
    fn layers(&self) -> i32 {
        match self {
            Self::Card(_) => -1, // all
            Self::Processor => 0,
        }
    }

    /// The engine must use the libraries that come with it. Without this choice it could
    /// take others from an old folder, or download gigabytes by itself.
    fn choose(&self, command: &mut Command) {
        command.args(["--runtime-selection", self.runtime()]);
        command.args(["--startup-timeout-secs", &LOADING.as_secs().to_string()]);
        // Threads wait for each other by running in circles. With more of them than free
        // processor cores, an answer takes many times longer.
        let threads = self.threads().to_string();
        command.args(["--threads", &threads, "--threads-batch", &threads]);
    }

    fn runtime(&self) -> &'static str {
        match self {
            Self::Card(_) => "cuda",
            Self::Processor => "cpu",
        }
    }

    /// The card does the work, so a processor thread more would only be in the way.
    fn threads(&self) -> usize {
        match self {
            Self::Card(_) => 1,
            Self::Processor => {
                std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1))
            }
        }
    }
}

/// The places on this computer where the engine and the router meet.
#[derive(Clone, Copy, Debug)]
pub struct Ports {
    /// The engine takes messages here.
    pub engine: SocketAddr,
    /// The engine finds "the next part" here.
    pub out: SocketAddr,
    /// The engine of the first part answers questions here.
    pub answers: SocketAddr,
}

impl Ports {
    pub fn free() -> Result<Self> {
        // All three are open at the same time, so they differ.
        let ports = [(); 3].map(|()| TcpListener::bind(HERE));
        let [engine, out, answers] = ports;
        Ok(Self {
            engine: engine?.local_addr()?,
            out: out?.local_addr()?,
            answers: answers?.local_addr()?,
        })
    }
}

/// A running engine. It stops when this is dropped.
pub struct Engine {
    guard: Child,
    /// The guard stops the engine when this closes. Kept apart, because waiting for a
    /// child closes its input.
    leash: Option<ChildStdin>,
    /// What it does when it is ready.
    ready: Ready,
    device: Device,
    program: PathBuf,
}

#[derive(Clone, Copy)]
enum Ready {
    /// It answers requests from the web here.
    Web(SocketAddr),
    /// It greets new connections here.
    Greeting(SocketAddr),
}

impl Engine {
    /// Start one part of a split model. `settings` come from its description.
    pub fn start_part(
        program: &Path,
        model: &Path,
        settings: &Map<String, Value>,
        device: &Device,
        ports: Ports,
        folder: &Path,
    ) -> Result<Self> {
        let first = settings.get("stage_index") == Some(&json!(0));
        let lanes = settings.get("lane_count").and_then(Value::as_u64);
        let lanes = lanes.context("the description has no number of places")?;
        let mut settings = settings.clone();
        let mut set = |name: &str, value: Value| settings.insert(name.into(), value);
        set("model_path", json!(model));
        set("source_model_path", json!(model));
        set("n_gpu_layers", json!(device.layers()));
        set("bind_addr", json!(ports.engine));
        set("upstream", Value::Null);
        let out = json!(ports.out);
        if let Some(next) = settings.get_mut("downstream").filter(|d| d.is_object()) {
            next["endpoint"] = out;
        } else {
            // The last part brings the words back to the first one.
            let first = json!({"stage_id": "stage-0", "stage_index": 0, "endpoint": out,
                               "persistent_lane_marker": false});
            settings.insert("upstream".into(), first);
        }
        let file = folder.join("engine.json");
        std::fs::write(&file, serde_json::to_vec(&settings)?)?;

        let allowed = Allowed {
            read: vec![model.into(), file.clone()],
            ports: Some(lock::Ports {
                listen: vec![ports.engine.port(), ports.answers.port()],
                // Each engine asks itself whether it is ready. If it gets no answer, it works
                // at first, but ends when the time for loading is over.
                connect: vec![ports.out.port(), ports.answers.port(), ports.engine.port()],
            }),
            ..Allowed::default()
        };
        let mut command = guarded(program, device, folder, allowed)?;
        command.args([
            "serve",
            "--stage-transport",
            "binary",
            "--prefix-cache",
            "off",
        ]);
        command.arg("--config").arg(file);
        command.args(["--max-inflight", &lanes.to_string()]);
        device.choose(&mut command);
        let ready = if first {
            command.args(["--bind-addr", &ports.answers.to_string()]);
            command.args(["--generation-concurrency", &lanes.to_string()]);
            command.args(["--speculative-strategy", "disabled"]);
            Ready::Web(ports.answers)
        } else {
            command.arg("--worker-only");
            Ready::Greeting(ports.engine)
        };
        Self::start(command, ready, device, program)
    }

    /// Start a small model that is not split.
    fn start_whole(program: &Path, model: &Path, device: &Device, folder: &Path) -> Result<Self> {
        let at = Ports::free()?.answers;
        let allowed = Allowed {
            read: vec![model.into()],
            ports: Some(lock::Ports {
                listen: vec![at.port()],
                connect: vec![at.port()], // it asks itself whether it is ready
            }),
            ..Allowed::default()
        };
        let mut command = guarded(program, device, folder, allowed)?;
        command.args([
            "serve",
            "--prefix-cache",
            "off",
            "--speculative-strategy",
            "disabled",
        ]);
        command.arg("--model-path").arg(model);
        command.args(["--n-gpu-layers", &device.layers().to_string()]);
        device.choose(&mut command);
        command.args(["--ctx-size", &TEST_CONTEXT.to_string()]);
        command.args(["--bind-addr", &at.to_string()]);
        Self::start(command, Ready::Web(at), device, program)
    }

    fn start(mut command: Command, ready: Ready, device: &Device, program: &Path) -> Result<Self> {
        let mut guard = command.spawn().context("cannot start the engine")?;
        let leash = guard.stdin.take();
        Ok(Self {
            guard,
            leash,
            ready,
            device: device.clone(),
            program: program.into(),
        })
    }

    /// Wait until it has loaded.
    pub async fn loaded(&mut self) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < LOADING {
            if self.ready.check().await {
                // Without a working card it does not complain, and takes the processor.
                if let Device::Card(id) = &self.device
                    && !computer::is_on_card(id).await
                {
                    bail!("the engine cannot use the graphics card");
                }
                return Ok(());
            }
            if let Some(status) = self.guard.try_wait()? {
                let missing = missing_libraries(&self.program).await.unwrap_or_default();
                if !missing.is_empty() {
                    bail!("the engine needs {}", missing.join(", "));
                }
                bail!("the engine ended while it was loading ({status})");
            }
            sleep(LOOK_EVERY).await;
        }
        bail!("the engine takes too long to load")
    }

    /// Wait until it ends by itself, which it should not do.
    pub async fn ended(&mut self) -> Result<ExitStatus> {
        Ok(self.guard.wait().await?)
    }

    /// Returns when it has ended, and its memory is free.
    pub async fn stop(mut self) {
        drop(self.leash.take());
        let _ = timeout(STOPPING, self.guard.wait()).await;
    }
}

impl Ready {
    async fn check(self) -> bool {
        let check = async {
            match self {
                Self::Web(address) => {
                    let url: Url = format!("http://{address}/v1/models").parse()?;
                    let client = http::client(&url)?.build()?;
                    let answer = client.get(url).send().await?.bytes().await?;
                    let list: Value = serde_json::from_slice(&answer)?;
                    Ok(list["data"][0]["id"].is_string())
                }
                Self::Greeting(address) => {
                    let mut stream = TcpStream::connect(address).await?;
                    stream.read_exact(&mut [0; 4]).await?;
                    anyhow::Ok(true)
                }
            }
        };
        matches!(timeout(Duration::from_secs(2), check).await, Ok(Ok(true)))
    }
}

/// The start of a command that runs the engine under a guard, with access to nothing
/// but itself and what is `allowed`.
fn guarded(
    program: &Path,
    device: &Device,
    folder: &Path,
    mut allowed: Allowed,
) -> Result<Command> {
    let itself = program.parent().context("the engine has no folder")?;
    let home = folder.join("engine-home"); // in place of the owner's
    std::fs::create_dir_all(&home)?;
    allowed.read.push(itself.into());
    allowed.change.push(home.clone());
    let log = folder.join("engine.log");
    if log.exists() {
        std::fs::rename(&log, folder.join("engine.old.log"))?;
    }
    let log = File::create(log)?;
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("guard").args(allowed.to_words()).arg(program);
    #[cfg(unix)]
    command.process_group(0); // Ctrl+C is for us, and we stop the engine
    let threads = device.threads().to_string();
    forget_environment(&mut command);
    command
        .stdin(Stdio::piped())
        .stdout(log.try_clone()?)
        .stderr(log)
        .env("SKIPPY_ANALYTICS", "0")
        .env("LD_LIBRARY_PATH", itself)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("CUDA_CACHE_PATH", home.join("cuda"))
        .env("TMPDIR", &home)
        .env("SKIPPY_LAST_STAGE_DECODE_BATCH", "1")
        .env("RAYON_NUM_THREADS", &threads)
        .env("OMP_NUM_THREADS", &threads)
        // By default it gives up after 30 seconds, too soon for a long question over a slow
        // connection. The router notices much earlier when a computer is really gone.
        .env("SKIPPY_STAGE_REPLY_TIMEOUT_SECS", READING);
    if let Device::Card(name) = device {
        command.env("CUDA_VISIBLE_DEVICES", name);
    }
    Ok(command)
}

/// People keep passwords and keys for other services in the environment, and VS Code hands
/// it to us. The engine gets only what it may need.
fn forget_environment(command: &mut Command) {
    let needed = |name: &str| {
        matches!(name, "PATH" | "LANG" | "TZ")
            || ["LC_", "CUDA_", "NVIDIA_"]
                .iter()
                .any(|start| name.starts_with(start))
    };
    command.env_clear();
    command.envs(std::env::vars().filter(|(name, _)| needed(name)));
}

/// The guard itself: runs a program inside the lock until it ends, or until our input
/// closes.
pub fn guard(words: &[&str]) -> Result<()> {
    let mut engine = std::process::Command::new(std::env::current_exe()?);
    engine.args(["locked", &std::process::id().to_string()]);
    engine.args(words).stdin(Stdio::null());
    let mut engine = engine.spawn().context("cannot start the engine")?;
    let (closed, input) = channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        let _ = closed.send(());
    });
    loop {
        if let Some(status) = engine.try_wait()? {
            std::process::exit(status.code().unwrap_or(1));
        }
        if input.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
            engine.kill()?;
            engine.wait()?;
            return Ok(());
        }
    }
}

/// Between the guard and the engine: locks itself in, and then becomes the engine.
pub fn locked(guard: &str, words: &[&str]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        // The system stops the engine if somebody kills the guard.
        use rustix::process::{Signal, getppid, set_parent_process_death_signal};
        set_parent_process_death_signal(Some(Signal::KILL))?;
        let parent = getppid().map(|p| p.as_raw_nonzero().to_string());
        if parent.as_deref() != Some(guard) {
            bail!("the guard has already ended");
        }
    }
    let _ = guard;
    let (allowed, words) = Allowed::from_words(words)?;
    lock::lock(&allowed)?;
    lock::restrict_calls(&allowed)?;
    let [program, arguments @ ..] = words else {
        bail!("the guard needs a program");
    };
    let mut engine = std::process::Command::new(program);
    engine.args(arguments);
    #[cfg(unix)]
    let failed = std::os::unix::process::CommandExt::exec(&mut engine);
    #[cfg(not(unix))]
    let failed = match engine.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    };
    Err(failed).with_context(|| format!("cannot start {program}"))
}

/// Does it start on this computer at all? It runs inside the lock here, too.
pub async fn check(program: &Path) -> Result<()> {
    let itself = program.parent().context("the engine has no folder")?;
    let allowed = Allowed {
        read: vec![itself.into()],
        ..Allowed::default()
    };
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["locked", &std::process::id().to_string()]);
    command
        .args(allowed.to_words())
        .arg(program)
        .arg("--version");
    forget_environment(&mut command);
    command.env("LD_LIBRARY_PATH", itself);
    command.env("SKIPPY_ANALYTICS", "0");
    let output = command.stdin(Stdio::null()).output();
    let output = output.await.context("the engine cannot be started")?;
    if !output.status.success() {
        // The system ends a program that uses commands which the processor does not know.
        #[cfg(unix)]
        if std::os::unix::process::ExitStatusExt::signal(&output.status)
            == Some(rustix::process::Signal::ILL.as_raw())
        {
            bail!("the processor of this computer is too old for the engine");
        }
        let reason = String::from_utf8_lossy(&output.stderr);
        let reason = reason.lines().next().unwrap_or("no reason given");
        bail!("the engine does not work on this computer: {reason}");
    }
    Ok(())
}

/// The libraries of the system that the engine needs and this computer does not have,
/// for people. Asked only after it has failed, because it may not need all of them.
async fn missing_libraries(program: &Path) -> Result<Vec<String>> {
    let mut folders = vec![program.parent().context("no folder")?.to_path_buf()];
    let (mut own, mut files) = (BTreeSet::new(), Vec::new());
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                folders.push(path);
            } else if name.contains(".so") {
                own.insert(name.into_owned());
                files.push(path);
            }
        }
    }
    let output = Command::new("ldd").args(files).output().await?;
    let mut missing = not_found(&String::from_utf8_lossy(&output.stdout));
    missing.retain(|name| !own.contains(name));
    let explain = |name: String| match name.as_str() {
        "libgomp.so.1" => format!("{name}. On Ubuntu: sudo apt install libgomp1"),
        "libcuda.so.1" => format!("{name}, a part of NVIDIA's driver"),
        _ => name,
    };
    Ok(missing.into_iter().map(explain).collect())
}

/// Reads what `ldd` says, like `libgomp.so.1 => not found`.
fn not_found(list: &str) -> BTreeSet<String> {
    let name = |line: &str| line.trim().strip_suffix(" => not found").map(String::from);
    list.lines().filter_map(name).collect()
}

/// How fast is this computer with a small model?
pub async fn test_speed(
    program: &Path,
    model: &Path,
    device: &Device,
    folder: &Path,
) -> Result<Speed> {
    let mut engine = Engine::start_whole(program, model, device, folder)?;
    let test = async {
        engine.loaded().await?;
        let Ready::Web(at) = engine.ready else {
            bail!("the engine has no web address");
        };
        // The first question also warms up the card, so it does not count.
        ask(at, 10, 1).await?;
        let (_, short) = ask(at, 10, 1).await?;
        let (_, long) = ask(at, 10, 1 + TEST_WORDS).await?;
        let (tokens, reading) = ask(at, 150, 1).await?;
        let writing = long.saturating_sub(short).as_secs_f64().max(0.001);
        Ok(Speed {
            reading: tokens / reading.as_secs_f64().max(0.001),
            writing: f64::from(TEST_WORDS) / writing,
        })
    };
    let speed = timeout(LOADING, test).await;
    engine.stop().await;
    speed.context("the speed test takes too long")?
}

/// Returns the length of the question in tokens, and the time for the answer.
async fn ask(at: SocketAddr, sentences: usize, words: u32) -> Result<(f64, Duration)> {
    let url: Url = format!("http://{at}/v1/completions").parse()?;
    let client = http::client(&url)?.timeout(TEST_TIMEOUT).build()?;
    let question = json!({
        "model": model_name(at).await?,
        "prompt": "The old man walked along the road. ".repeat(sentences),
        "max_tokens": words, "temperature": 0, "ignore_eos": true,
    });
    let start = Instant::now();
    let answer = client.post(url).header("content-type", "application/json");
    let answer = answer.body(question.to_string()).send().await?;
    let status = answer.status();
    let answer = answer.bytes().await?;
    let took = start.elapsed();
    if !status.is_success() {
        bail!("the engine does not answer the test question ({status})");
    }
    let answer: Value = serde_json::from_slice(&answer)?;
    let tokens = answer["usage"]["prompt_tokens"].as_f64();
    Ok((tokens.context("the engine does not count its work")?, took))
}

pub async fn model_name(at: SocketAddr) -> Result<String> {
    let url: Url = format!("http://{at}/v1/models").parse()?;
    let answer = http::client(&url)?.build()?.get(url).send().await?;
    let list: Value = serde_json::from_slice(&answer.bytes().await?)?;
    let name = list["data"][0]["id"].as_str();
    Ok(name.context("the engine has no model")?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_engine_does_not_get_our_environment() {
        // This test runs in an environment full of CARGO_….
        let see = async |forget: bool| {
            let mut command = Command::new("/usr/bin/env");
            if forget {
                forget_environment(&mut command);
            }
            String::from_utf8(command.output().await.unwrap().stdout).unwrap()
        };
        assert!(see(false).await.contains("CARGO"));
        let left = see(true).await;
        assert!(left.contains("PATH=") && !left.contains("CARGO"), "{left}");
    }

    #[test]
    fn a_missing_library_is_found() {
        let list = "/engine/libggml-base.so:\n\
                    \tlinux-vdso.so.1 (0x00007ffd)\n\
                    \tlibgomp.so.1 => not found\n\
                    \tlibc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007f)\n\
                    /engine/libggml-cpu.so:\n\
                    \tlibgomp.so.1 => not found\n";
        assert_eq!(Vec::from_iter(not_found(list)), ["libgomp.so.1"]);
    }
}
