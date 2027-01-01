//! Shares this computer: does what the server orders, until the owner stops it.
//!
//! ```text
//!   check the computer -> speed test -> download -> load -> ready
//!                              ^                               |
//!                              +------- a new order -----------+
//! ```
//!
//! The router runs inside this program, the engine in one of its own. If something
//! goes wrong, it tells the server and the owner, and tries again after a while.

use std::fs::{File, TryLockError};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use vorqify_network::members::seconds;
use vorqify_network::orders::{
    Computer, Description, Holds, REPORT_EVERY, Report, Speed, State, Task,
};
use vorqify_network::{PublicKey, SecretKey, load_or_create_key};

use crate::control::{self, Holding, Progress, Shown, Wishes};
use crate::engine::{self, Device, Engine, Ports};
use crate::files::Files;
use crate::lock::{self, Allowed};
use crate::owner::{self, Choice, Mode, Pause};
use crate::questions;
use crate::router::{self, Options, ThisComputer};
use crate::server::{self, Server};
#[cfg(target_os = "linux")]
use crate::tray;

const FIRST_RETRY: Duration = Duration::from_secs(2);
const LAST_RETRY: Duration = Duration::from_secs(300);
/// Work that went well for this long was not a failure from the start.
const GOOD_RUN: Duration = Duration::from_secs(60);
/// The server hears about a change at least this much later than the last report.
const REPORT_PAUSE: Duration = Duration::from_millis(500);
/// While there is nothing to do, look again how much memory is free.
const CHECK_AGAIN: Duration = Duration::from_secs(60);
/// The extension touches this file while VS Code is open.
const MARK: &str = "sharing";
const MARK_EVERY: Duration = Duration::from_secs(60);
pub const FORGOTTEN_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Say goodbye to the server, but do not let the owner wait for it.
const GOODBYE: Duration = Duration::from_secs(1);
/// How long the server may take until it has put us on the list of members.
const LISTED: Duration = Duration::from_secs(45);
/// After a stop, this program ends at the latest after so long. The engine ends with it,
/// because its guard notices.
const END: Duration = Duration::from_secs(12);
/// Running answers that take longer go on with other copies.
const LEAVE_WITHIN: Duration = Duration::from_secs(60);

pub struct Sharing {
    /// The address of vorqify-server.
    pub server: Url,
    /// Orders and lists of members must be signed with this key.
    pub server_key: PublicKey,
    /// Models must be signed with this key.
    pub maker_key: PublicKey,
    /// Everything we keep is in here.
    pub folder: PathBuf,
    /// The file with the secret key of this computer, by default `key` in the folder.
    pub key: Option<PathBuf>,
    /// Where other members connect, by default any free port.
    pub listen: Option<SocketAddr>,
    pub public: Option<SocketAddr>,
    /// Compute on the processor, for tests on computers without a card.
    pub processor: bool,
    /// Change the choice of the owner. Without it, the last one counts.
    pub mode: Option<Mode>,
    /// How long nobody must have used the computer.
    pub idle_after: Duration,
    /// Stop after so long without a sign of the extension. See [`forgotten`].
    pub forgotten_after: Duration,
    /// Filled in by [`lock_in`].
    pub locked: bool,
    /// Write down what the router does, for tests.
    pub events: Option<PathBuf>,
}

/// The last speed test, and what it was for.
#[derive(Serialize, Deserialize)]
struct SpeedTest {
    model: String,
    system: String,
    gpu: Option<String>,
    speed: Speed,
}

/// Our part, with everything it needs.
struct Place {
    member: String,
    number: usize,
    /// The fingerprint of the model's description.
    model: String,
    settings: Map<String, Value>,
    program: PathBuf,
    file: PathBuf,
}

/// What has to be finished before we leave politely.
#[derive(Clone, Copy, Default, PartialEq)]
struct Working {
    /// Our part of a question, for the group.
    router: bool,
    /// Questions from the server.
    answers: bool,
}

/// What the parts of this program tell each other.
struct Agent {
    sharing: Sharing,
    files: Files,
    key: SecretKey,
    key_file: PathBuf,
    shown: watch::Sender<Shown>,
    pause: watch::Receiver<Option<Pause>>,
    choice: watch::Receiver<Choice>,
    /// Finish what is running, and then stop.
    leave: watch::Receiver<bool>,
    working: watch::Sender<Working>,
    /// The card we use, once we know it.
    card: watch::Sender<Option<String>>,
    addresses: watch::Sender<Vec<SocketAddr>>,
    orders: watch::Receiver<Option<Task>>,
}

/// Give up access to everything else. Must be called before anything runs in the
/// background, and before [`run`].
pub fn lock_in(sharing: &mut Sharing) -> Result<()> {
    sharing.folder = private_folder(&sharing.folder)?;
    // The key can be somewhere else, and is made now if it is missing.
    let key = sharing
        .key
        .get_or_insert_with(|| sharing.folder.join("key"));
    load_or_create_key(key)?;
    if !sharing.processor {
        lock::wake_card();
    }
    // Some networks need certificates of their own for secure connections.
    let certificates = ["SSL_CERT_FILE", "SSL_CERT_DIR"].map(std::env::var_os);
    let certificates = certificates.into_iter().flatten().map(PathBuf::from);
    if let Some(events) = &sharing.events {
        // It must exist, so that we can name only this file and not its folder.
        File::options().create(true).append(true).open(events)?;
    }
    let allowed = Allowed {
        read: [key.clone(), std::env::current_exe()?]
            .into_iter()
            .chain(certificates)
            .collect(),
        change: [sharing.folder.clone()]
            .into_iter()
            .chain(sharing.events.clone())
            .collect(),
        ..Allowed::default()
    };
    sharing.locked = lock::lock(&allowed)?;
    if !sharing.locked {
        eprintln!("This system cannot lock vorqify away from your files");
    }
    Ok(())
}

pub async fn run(sharing: Sharing) -> Result<()> {
    let folder = sharing.folder.clone();
    // Held until this program ends, however it ends.
    let lock = File::create(folder.join("agent.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => bail!("vorqify is already sharing this computer"),
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    let key_file = sharing.key.clone().unwrap_or_else(|| folder.join("key"));

    let (stop, mut stopped) = watch::channel(false);
    let (shown, watching) = watch::channel(Shown {
        version: env!("CARGO_PKG_VERSION"),
        locked: sharing.locked,
        ..Shown::default()
    });
    let mut choice = Choice::load(&sharing.folder);
    if let Some(mode) = sharing.mode {
        choice.mode = mode;
        choice.save(&sharing.folder)?;
    }
    let choice = watch::Sender::new(choice);
    let leave = watch::Sender::new(false);
    let wishes = Wishes {
        folder: sharing.folder.clone(),
        stop: stop.clone(),
        leave: leave.clone(),
        choice: choice.clone(),
    };
    control::serve(watching.clone(), wishes)?;
    // Before we know better, the owner is using it.
    let pause = watch::Sender::new(Some(Pause::InUse));
    let card = watch::Sender::new(None);
    tokio::spawn(owner::watch(
        choice.subscribe(),
        card.subscribe(),
        sharing.idle_after,
        pause.clone(),
    ));
    let signal = stop.clone();
    tokio::spawn(async move {
        router::stop_signal().await;
        signal.send_replace(true);
    });
    let mark = sharing.folder.join(MARK);
    // Test computers on the processor would show several icons.
    #[cfg(target_os = "linux")]
    if !sharing.processor {
        let buttons = tray::Buttons {
            stop: stop.clone(),
            choice: choice.clone(),
            mark: mark.clone(),
        };
        tokio::spawn(tray::show(watching.clone(), buttons));
    }
    tokio::spawn(print(watching));
    let forgotten_after = sharing.forgotten_after;

    let (orders_in, orders) = watch::channel(None);
    let agent = Agent {
        files: Files {
            folder: sharing.folder.clone(),
            maker: sharing.maker_key,
        },
        key: load_or_create_key(&key_file)?,
        key_file,
        sharing,
        shown,
        pause: pause.subscribe(),
        choice: choice.subscribe(),
        leave: leave.subscribe(),
        working: watch::Sender::default(),
        card,
        addresses: watch::Sender::new(Vec::new()),
        orders,
    };
    tokio::select! {
        () = agent.report(orders_in) => {}
        () = agent.work(stopped.clone()) => {}
        () = agent.show_mode() => {}
        // Never keep the owner waiting, whatever the reason.
        () = async { is_true(&mut stopped).await; sleep(END).await } => {
            eprintln!("Something did not end in time, so everything ends now");
        }
        () = agent.leave_politely(&stop) => {}
        () = async {
            forgotten(&mark, forgotten_after).await;
            println!("The extension was not used for a long time, so sharing stops");
            leave.send_replace(true);
            std::future::pending().await
        } => {}
    }
    agent.show(|s| {
        s.state = State::Off;
        s.model = None;
        s.message.clear();
    });
    let _ = timeout(GOODBYE, agent.send_report()).await;
    Ok(())
}

/// The folder, for nobody but the owner.
fn private_folder(folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder)
        .with_context(|| format!("cannot use the folder {}", folder.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(folder.canonicalize()?)
}

/// For people who start it by hand.
async fn print(mut shown: watch::Receiver<Shown>) {
    let mut last = String::new();
    loop {
        let line = {
            let now = shown.borrow_and_update();
            let mut line = format!("{:?}", now.state);
            if let Some(Holding { name, part, parts }) = &now.model {
                line += &format!(": part {part} of {parts} of {name}");
            }
            if let Some(Progress { done_mb, total_mb }) = now.download {
                let percent = done_mb * 100 / total_mb.max(1) / 10 * 10;
                line += &format!(", {percent}% of {total_mb} MB");
            }
            if !now.message.is_empty() {
                line += &format!(". {}", now.message);
            }
            line
        };
        if line != last {
            println!("{line}");
            last = line;
        }
        if shown.changed().await.is_err() {
            return;
        }
    }
}

/// Ends when the extension has not touched its mark for so long. VS Code does not tell us
/// when it is removed or switched off. The time while the computer sleeps does not count.
/// Without a mark, somebody has started us by hand, and we go on.
async fn forgotten(mark: &Path, after: Duration) {
    let touched = || std::fs::metadata(mark).and_then(|m| m.modified()).ok();
    let (mut last, mut since) = (touched(), Instant::now());
    loop {
        sleep(MARK_EVERY.min(after / 4)).await;
        let now = touched();
        if now != last || now.is_none() {
            (last, since) = (now, Instant::now());
        } else if since.elapsed() > after {
            return;
        }
    }
}

/// Waits until the owner stops sharing, or for ever.
async fn is_true(stopped: &mut watch::Receiver<bool>) {
    if stopped.wait_for(|stop| *stop).await.is_err() {
        std::future::pending().await
    }
}

impl Agent {
    fn show(&self, change: impl FnOnce(&mut Shown)) {
        self.shown.send_if_modified(|shown| {
            let before = shown.clone();
            change(shown);
            *shown != before
        });
    }

    fn show_state(&self, state: State, message: &str) {
        self.show(|s| {
            s.state = state;
            s.message = message.into();
            s.pause = None;
            s.download = None;
        });
    }

    fn show_pause(&self, pause: Pause) {
        self.show_state(State::Paused, pause.message());
        self.show(|s| {
            s.pause = Some(pause);
            (s.questions, s.connected, s.answers_at) = (0, 0, None);
            s.slowed = false;
        });
    }

    /// When the owner wants it, wait for the running answers, and then stop.
    async fn leave_politely(&self, stop: &watch::Sender<bool>) {
        let (mut leave, mut working) = (self.leave.clone(), self.working.subscribe());
        if leave.wait_for(|leave| *leave).await.is_ok() {
            let finished = working.wait_for(|working| *working == Working::default());
            let _ = timeout(LEAVE_WITHIN, finished).await;
            stop.send_replace(true);
        }
        std::future::pending().await
    }

    async fn show_mode(&self) {
        let mut choice = self.choice.clone();
        loop {
            let mode = choice.borrow_and_update().mode;
            self.show(|s| s.mode = mode);
            if choice.changed().await.is_err() {
                std::future::pending().await
            }
        }
    }

    /// Wait until there is no reason to pause, except those that `allowed` names.
    async fn may_go_on(&self, allowed: impl Fn(Pause) -> bool) {
        let mut pause = self.pause.clone();
        loop {
            match *pause.borrow_and_update() {
                Some(reason) if !allowed(reason) => self.show_pause(reason),
                _ => return,
            }
            if pause.changed().await.is_err() {
                std::future::pending().await
            }
        }
    }

    /// Wait until there is a reason to pause.
    async fn must_pause(&self, matters: impl Fn(Pause) -> bool) {
        let mut pause = self.pause.clone();
        if pause.wait_for(|p| p.is_some_and(&matters)).await.is_err() {
            std::future::pending().await
        }
    }

    async fn send_report(&self) -> Result<Task> {
        let report = {
            let shown = self.shown.borrow();
            Report {
                key: self.key.public(),
                time: seconds(SystemTime::now()),
                state: shown.state,
                version: shown.version.into(),
                computer: shown.computer.clone(),
                addresses: self.addresses.borrow().clone(),
                holds: match &*self.orders.borrow() {
                    Some(Task::Hold { part, model, .. }) => Some(Holds {
                        model: model.sha256.clone(),
                        part: *part,
                    }),
                    _ => None,
                },
            }
        };
        let server = &self.sharing.server;
        let order = server::report(server, &self.sharing.server_key, &self.key, &report);
        Ok(order.await?.task)
    }

    /// Tell the server how we are, and pass on its orders.
    async fn report(&self, orders: watch::Sender<Option<Task>>) {
        let (mut shown, mut addresses) = (self.shown.subscribe(), self.addresses.subscribe());
        let mut reported = String::new();
        loop {
            let sent = self.shown.borrow().state;
            let had_computer = self.shown.borrow().computer.clone();
            addresses.mark_unchanged();
            match self.send_report().await {
                Ok(task) => {
                    reported.clear();
                    orders.send_if_modified(|order| {
                        let new = Some(task);
                        let differs = *order != new;
                        *order = new;
                        differs
                    });
                }
                // The order that we have still counts. Without a new list of members,
                // the router stops by itself.
                Err(error) => {
                    let text = format!("{error:#}");
                    if text != reported {
                        eprintln!("Cannot reach vorqify-server: {text}");
                        reported = text;
                    }
                }
            }
            sleep(REPORT_PAUSE).await;
            let news = |s: &Shown| s.state != sent || s.computer != had_computer;
            tokio::select! {
                () = sleep(REPORT_EVERY) => {}
                _ = shown.wait_for(news) => {}
                _ = addresses.changed() => {}
            }
        }
    }

    /// Do what the server orders, until the owner stops us.
    async fn work(&self, mut stopped: watch::Receiver<bool>) {
        let mut orders = self.orders.clone();
        let mut retry = FIRST_RETRY;
        let mut device = None;
        loop {
            tokio::select! {
                () = self.may_go_on(|p| !p.stops_everything()) => {}
                () = is_true(&mut stopped) => return,
            }
            let order = orders.borrow_and_update().clone();
            let started = Instant::now();
            // Everything that is running stops cleanly when this becomes true.
            let (over, is_over) = watch::channel(false);
            let result = {
                let mut work = std::pin::pin!(self.follow(order, &mut device, is_over));
                let result = tokio::select! {
                    result = &mut work => Some(result),
                    () = is_true(&mut stopped) => None,
                    () = self.must_pause(Pause::stops_everything) => None,
                    Ok(()) = orders.changed() => None,
                };
                if result.is_none() {
                    over.send_replace(true);
                    let _ = work.await;
                }
                result
            };
            self.show(|s| (s.model, s.questions, s.connected, s.answers_at) = (None, 0, 0, None));
            self.show(|s| s.slowed = false);
            self.working.send_replace(Working::default());
            if *stopped.borrow() {
                return;
            }
            if let Some(Err(error)) = result {
                self.show_state(State::Problem, &format!("{error:#}"));
                device = None; // something may have changed
                if started.elapsed() > GOOD_RUN {
                    retry = FIRST_RETRY;
                }
                tokio::select! {
                    () = sleep(retry) => {}
                    () = is_true(&mut stopped) => return,
                }
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }

    /// Ends with an error if it does not work. When `over` becomes true, it ends soon.
    async fn follow(
        &self,
        order: Option<Task>,
        device: &mut Option<Device>,
        mut over: watch::Receiver<bool>,
    ) -> Result<()> {
        let computer = self.shown.borrow().computer.clone();
        let (Some(computer), Some(known)) = (&computer, device.as_ref()) else {
            if computer.is_none() {
                self.show_state(State::Checking, "");
            }
            let check = crate::computer::check(self.sharing.processor, &self.sharing.folder);
            let (mut found, its_device) = check.await?;
            found.speed = computer.and_then(|c| c.speed);
            self.card.send_replace(match &its_device {
                Device::Card(id) => Some(id.clone()),
                Device::Processor => None,
            });
            *device = Some(its_device);
            self.show(|s| s.computer = Some(found));
            return Ok(());
        };
        match order {
            None => is_true(&mut over).await,
            Some(Task::Wait { reason }) => {
                self.show_state(State::Waiting, &reason);
                tokio::select! {
                    () = sleep(CHECK_AGAIN) => *device = None,
                    () = is_true(&mut over) => {}
                }
            }
            Some(Task::Test { model }) => {
                if computer.speed.is_some() {
                    is_true(&mut over).await; // the server has not heard of it yet
                    return Ok(());
                }
                self.show_state(State::Testing, "");
                tokio::select! {
                    result = self.test(&model, computer, known) => result?,
                    () = is_true(&mut over) => {}
                }
            }
            Some(Task::Hold {
                member,
                part,
                model,
            }) => {
                self.hold(member, part.into(), &model, computer, known, over)
                    .await?;
            }
        }
        Ok(())
    }

    /// Test the speed, or take the result of the same test from last time.
    async fn test(&self, from: &Description, computer: &Computer, device: &Device) -> Result<()> {
        let file = self.sharing.folder.join("speed.json");
        let same = |t: &SpeedTest| {
            t.model == from.sha256 && t.system == computer.system && t.gpu == computer.gpu
        };
        let last = std::fs::read(&file).ok();
        let last = last.and_then(|data| serde_json::from_slice(&data).ok());
        let test = match last.filter(same) {
            Some(test) => test,
            None => {
                let test = SpeedTest {
                    model: from.sha256.clone(),
                    system: computer.system.clone(),
                    gpu: computer.gpu.clone(),
                    speed: self.test_now(from, computer, device).await?,
                };
                std::fs::write(file, serde_json::to_vec(&test)?)?;
                test
            }
        };
        self.show(|s| {
            if let Some(computer) = &mut s.computer {
                computer.speed = Some(test.speed);
            }
        });
        Ok(())
    }

    async fn test_now(
        &self,
        from: &Description,
        computer: &Computer,
        device: &Device,
    ) -> Result<Speed> {
        let model = self.files.model(from).await?;
        let (program, file) = self.get(from, &model, 0, computer, State::Testing).await?;
        self.show(|s| s.download = None);
        engine::test_speed(&program, &file, device, &self.sharing.folder).await
    }

    async fn get(
        &self,
        from: &Description,
        model: &vorqify_model::SplitModel,
        part: usize,
        computer: &Computer,
        state: State,
    ) -> Result<(PathBuf, PathBuf)> {
        self.show_state(state, "");
        let progress = |done, total| {
            self.show(|s| {
                s.download = Some(Progress {
                    done_mb: done / 1_000_000,
                    total_mb: total / 1_000_000,
                });
            });
        };
        self.files
            .get(from, model, part, &computer.system, progress)
            .await
    }

    /// Hold one part for the group.
    async fn hold(
        &self,
        member: String,
        number: usize,
        from: &Description,
        computer: &Computer,
        device: &Device,
        mut over: watch::Receiver<bool>,
    ) -> Result<()> {
        let prepare = async {
            let model = self.files.model(from).await?;
            let part = model.part(number)?;
            if computer.gpu.is_some() && computer.free_memory < part.memory {
                let gb = |bytes: u64| bytes as f64 / 1e9;
                bail!(
                    "the card has {:.1} GB of free memory, and this part needs {:.1} GB",
                    gb(computer.free_memory),
                    gb(part.memory)
                );
            }
            self.show(|s| {
                s.model = Some(Holding {
                    name: model.name.clone(),
                    part: number + 1,
                    parts: model.parts.len(),
                });
            });
            let files = self
                .get(from, &model, number, computer, State::Downloading)
                .await?;
            self.files.keep_only(from, &files.0)?;
            Ok((part.engine_settings.clone(), files))
        };
        let (settings, (program, file)) = tokio::select! {
            result = prepare => result?,
            () = is_true(&mut over) => return Ok(()),
        };

        let place = Place {
            member,
            number,
            model: from.sha256.clone(),
            settings,
            program,
            file,
        };
        loop {
            tokio::select! {
                () = self.may_go_on(|_| false) => {}
                () = is_true(&mut over) => return Ok(()),
            }
            let (stop, stopped) = watch::channel(false);
            let mut work = std::pin::pin!(self.serve(&place, device, stopped));
            let leave = tokio::select! {
                result = &mut work => return result,
                () = is_true(&mut over) => true,
                () = self.must_pause(|_| true) => false,
            };
            stop.send_replace(true);
            work.await?;
            self.working.send_replace(Working::default());
            if leave {
                return Ok(());
            }
        }
    }

    /// Run the engine and the router until `over`.
    async fn serve(
        &self,
        place: &Place,
        device: &Device,
        mut over: watch::Receiver<bool>,
    ) -> Result<()> {
        // The router comes first, because the engine of the first part looks for it.
        self.show_state(State::Loading, "");
        let ports = Ports::free()?;
        let status = watch::Sender::new(router::Status::default());
        let through = watch::Sender::new(None);
        let options = Options {
            group: None,
            config: ThisComputer {
                member: place.member.clone(),
                key: self.key_file.clone(),
                saved_data: self.sharing.folder.join("questions"),
                server: Some(Server {
                    url: self.sharing.server.join("members")?,
                    key: self.sharing.server_key,
                }),
                listen: self.sharing.listen,
                public: self.sharing.public,
                engine: ports.engine,
                engine_out: ports.out,
                status: None,
                model: Some(place.model.clone()),
                work_ms: None,
                upload_mbps: None,
                test_delay_ms: 0.0,
                test_mbps: 0.0,
            },
            events: self.sharing.events.clone(),
            status: status.clone(),
            through: through.subscribe(),
            leave: self.leave.clone(),
            owner_first: true,
        };
        let mut watched = status.subscribe();
        let mut router_over = over.clone();
        let router = router::run(options, async move { is_true(&mut router_over).await });
        let folder = &self.sharing.folder;
        let engine = async {
            // It must be there before the engine asks for it.
            let listed = timeout(LISTED, watched.wait_for(|s| s.list > 0));
            tokio::select! {
                result = listed => {
                    result.context("vorqify-server does not put this computer in the group")??;
                }
                () = is_true(&mut over) => return Ok(()),
            }
            let mut engine = Engine::start_part(
                &place.program,
                &place.file,
                &place.settings,
                device,
                ports,
                folder,
            )?;
            let work = async {
                engine.loaded().await?;
                self.show_state(State::Ready, "");
                if place.number == 0 {
                    self.show(|s| s.answers_at = Some(format!("http://{}", ports.answers)));
                }
                let questions = async {
                    if place.number == 0 {
                        let server = self.sharing.server.clone();
                        let (key, leave) = (self.key.clone(), self.leave.clone());
                        self.working.send_modify(|w| w.answers = true);
                        let status = status.subscribe();
                        let through = through.clone();
                        questions::serve(server, key, ports.answers, status, through, leave).await;
                        self.working.send_modify(|w| w.answers = false);
                    }
                    std::future::pending().await
                };
                tokio::select! {
                    status = engine.ended() => bail!("the engine ended ({})", status?),
                    () = questions => Ok(()),
                }
            };
            let result = tokio::select! {
                result = work => result,
                () = is_true(&mut over) => Ok(()),
            };
            engine.stop().await;
            result
        };
        let watch = async {
            let mut status = status.subscribe();
            while status.changed().await.is_ok() {
                self.pass_on(&status.borrow_and_update());
            }
            Ok(())
        };
        tokio::select! {
            result = async { tokio::try_join!(router, engine) } => result.map(|_| ()),
            result = watch => result,
        }
    }

    fn pass_on(&self, status: &router::Status) {
        self.addresses.send_if_modified(|addresses| {
            let differs = *addresses != status.addresses;
            if differs {
                addresses.clone_from(&status.addresses);
            }
            differs
        });
        self.working.send_modify(|w| w.router = !status.idle);
        let is_connected = |r: &&vorqify_network::Route| **r != vorqify_network::Route::None;
        let connected = status.routes.values().filter(is_connected).count();
        self.show(|s| {
            (s.questions, s.connected) = (status.questions.len(), connected);
            s.slowed = status.slowed;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sharing_ends_when_the_extension_is_gone() {
        let mark = std::env::temp_dir().join(format!("vorqify-mark-{}", std::process::id()));
        let after = Duration::from_millis(400);
        // Without a mark it goes on.
        assert!(timeout(after * 3, forgotten(&mark, after)).await.is_err());
        // The extension is there.
        let touch = async {
            for number in 0..12 {
                std::fs::write(&mark, number.to_string()).unwrap();
                sleep(after / 4).await;
            }
        };
        tokio::select! {
            () = touch => {}
            () = forgotten(&mark, after) => panic!("too early"),
        }
        let ended = timeout(after * 4, forgotten(&mark, after)).await;
        std::fs::remove_file(&mark).unwrap();
        ended.unwrap();
    }
}
