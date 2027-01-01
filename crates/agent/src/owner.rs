//! The owner comes first: decides when this computer may share.
//!
//! It looks twice a second whether the owner uses the computer, and once a second
//! whether another program works on the card. After any of that, the computer must be
//! left alone for a few minutes before it shares again. A hot card has to cool down.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

/// Share after this long without keyboard, mouse, or other programs on the card.
pub const IDLE_AFTER: Duration = Duration::from_secs(300);
const LOOK_EVERY: Duration = Duration::from_millis(500);
const DESKTOP_ANSWERS: Duration = Duration::from_secs(2);
/// Another program that uses more of the card than this, in percent, needs it. Counted
/// at full speed: a card with little to do slows down, and then even an empty desktop
/// uses a third of its time.
const BUSY: f64 = 25.0;
/// For so many seconds. A short peak, like opening a window, does not count.
const BUSY_SECONDS: u32 = 2;
/// They draw the desktop itself, and do not need all of the card.
const DESKTOPS: [&str; 4] = ["Xorg", "Xwayland", "gnome-shell", "kwin_wayland"];
/// In degrees Celsius. Most cards slow down by themselves a little above this.
const HOT: f64 = 85.0;
/// For so many looks. The fans need a moment.
const HOT_LOOKS: u32 = 10;
const COOL: f64 = 70.0;
const SILENT: &str = "the NVIDIA driver does not tell us any more";
const POWER: &str = "/sys/class/power_supply";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Share when nobody uses the computer.
    #[default]
    Idle,
    Always,
}

/// Why this computer does not share now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pause {
    /// The owner pressed *Pause*.
    Asked,
    /// A game, or another program that works on the card.
    CardInUse,
    /// The card is too hot.
    Hot,
    Battery,
    /// The owner uses the computer.
    InUse,
    /// This desktop does not tell us whether somebody uses it.
    Unknown,
}

impl Pause {
    /// While the owner only uses the computer, we can still download, and test the
    /// speed for a minute after they have pressed *Share my GPU*.
    pub fn stops_everything(self) -> bool {
        !matches!(self, Self::InUse | Self::Unknown)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Asked => "paused by you",
            Self::CardInUse => "another program is using the card",
            Self::Hot => "the graphics card is too hot and has to cool down",
            Self::Battery => "the computer runs on battery",
            Self::InUse => "starts when you are not using this computer",
            Self::Unknown => {
                "cannot see whether you are using this computer. To share now, choose Always"
            }
        }
    }
}

/// What the owner has chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub mode: Mode,
    /// Forgotten when the agent ends.
    #[serde(skip)]
    pub paused: bool,
}

impl Choice {
    pub fn load(folder: &Path) -> Self {
        let data = std::fs::read(file(folder)).ok();
        let choice = data.and_then(|data| serde_json::from_slice(&data).ok());
        choice.unwrap_or_default()
    }

    pub fn save(self, folder: &Path) -> Result<()> {
        let new = folder.join("choice.new");
        std::fs::write(&new, serde_json::to_vec(&self)?)?;
        std::fs::rename(new, file(folder))?;
        Ok(())
    }
}

fn file(folder: &Path) -> PathBuf {
    folder.join("choice.json")
}

/// Keep `pause` up to date, for ever. `card` is the card we use, if any.
pub async fn watch(
    mut choice: watch::Receiver<Choice>,
    card: watch::Receiver<Option<String>>,
    idle_after: Duration,
    pause: watch::Sender<Option<Pause>>,
) {
    let busy = watch::Sender::new(None);
    let hot = watch::Sender::new(false);
    let pace = watch::Sender::new(1.0);
    let look = async {
        let mut desktop = Desktop::default();
        loop {
            let now = *choice.borrow_and_update();
            let recently = |at: &Instant| at.elapsed() < idle_after;
            let new = if now.paused {
                Some(Pause::Asked)
            } else if busy.borrow().as_ref().is_some_and(recently) {
                Some(Pause::CardInUse)
            } else if *hot.borrow() {
                Some(Pause::Hot)
            } else if on_battery(Path::new(POWER)) {
                Some(Pause::Battery)
            } else if now.mode == Mode::Always {
                None
            } else {
                match desktop.idle_time().await {
                    Some(time) if time >= idle_after => None,
                    Some(_) => Some(Pause::InUse),
                    None => Some(Pause::Unknown),
                }
            };
            pause.send_if_modified(|old| std::mem::replace(old, new) != new);
            tokio::select! {
                () = sleep(LOOK_EVERY) => {}
                Ok(()) = choice.changed() => {}
            }
        }
    };
    let others = async {
        if crate::computer::sees_all_programs() {
            let work = |id| follow_card(id, &busy, &pace);
            follow(card.clone(), "whether other programs use the card", work).await;
        } else {
            // It would take our own engine for a game.
            eprintln!("Cannot see in a container whether other programs use the card");
        }
    };
    let heat = follow(card.clone(), "how hot the card is", |id| {
        follow_heat(id, &hot, &pace)
    });
    tokio::join!(look, others, heat);
}

/// The connection to the desktop of the owner.
#[derive(Default)]
struct Desktop(Option<zbus::Connection>);

impl Desktop {
    /// How long nobody has touched keyboard or mouse. So far only for GNOME, the
    /// normal desktop of Ubuntu.
    async fn idle_time(&mut self) -> Option<Duration> {
        let time = timeout(DESKTOP_ANSWERS, self.ask()).await;
        let time = time.ok().and_then(Result::ok);
        if time.is_none() {
            self.0 = None; // the owner may have logged in again
        }
        time
    }

    async fn ask(&mut self) -> Result<Duration> {
        let connection = match &self.0 {
            Some(connection) => connection,
            None => self.0.insert(zbus::Connection::session().await?),
        };
        let answer = connection
            .call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            )
            .await?;
        Ok(Duration::from_millis(answer.body().deserialize()?))
    }
}

/// A laptop without its power supply.
fn on_battery(folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    let (mut battery, mut power) = (false, false);
    for entry in entries.flatten() {
        let read = |name| std::fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        match read("type").trim() {
            // The battery of a mouse or keyboard says "Device".
            "Battery" if read("scope").trim() != "Device" => {
                battery |= read("status").trim() == "Discharging";
            }
            "Mains" | "USB" => power |= read("online").trim() == "1",
            _ => {}
        }
    }
    battery && !power
}

/// Do `work` with our card, for ever. It asks the driver, and the driver can fail.
async fn follow<F: Future<Output = Result<()>>>(
    mut card: watch::Receiver<Option<String>>,
    what: &str,
    work: impl Fn(String) -> F,
) {
    let mut reported = false;
    loop {
        let Ok(id) = card.wait_for(Option::is_some).await.map(|id| id.clone()) else {
            return std::future::pending().await;
        };
        if let Err(error) = work(id.unwrap_or_default()).await
            && !reported
        {
            eprintln!("Cannot see {what}: {error:#}");
            reported = true;
        }
        sleep(Duration::from_secs(10)).await;
    }
}

/// The lines that the driver's program writes, until this is dropped.
fn monitor(arguments: &[&str], id: &str) -> Result<(Child, Lines<BufReader<ChildStdout>>)> {
    let mut monitor = Command::new("nvidia-smi")
        .args(arguments)
        .args(["-i", id])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let output = monitor.stdout.take().context("no output")?;
    Ok((monitor, BufReader::new(output).lines()))
}

/// Write down when another program last worked on our card.
async fn follow_card(
    id: String,
    busy: &watch::Sender<Option<Instant>>,
    pace: &watch::Sender<f64>,
) -> Result<()> {
    let (_monitor, mut lines) = monitor(&["pmon", "-s", "u", "-d", "1"], &id)?;
    let mut columns = Columns::default();
    let mut clock = tokio::time::interval(Duration::from_secs(1));
    let (mut others, mut seconds) = (BTreeMap::new(), 0);
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let line = line?.context(SILENT)?;
                if let Some((process, share, name)) = columns.read(&line)
                    && !DESKTOPS.contains(&name.as_str())
                    && !is_ours(process)
                {
                    others.insert(process, (share, name));
                }
            }
            _ = clock.tick() => {
                let share = others.values().map(|(share, _)| share).sum::<f64>();
                let busy_now = needs_card(share, *pace.borrow());
                seconds = if busy_now { seconds + 1 } else { 0 };
                if seconds == BUSY_SECONDS {
                    // So that the owner can see why. This stays on this computer.
                    for (share, name) in others.values().filter(|(share, _)| *share > 0.0) {
                        eprintln!("{name} uses {share}% of the card");
                    }
                }
                others.clear();
                if seconds >= BUSY_SECONDS {
                    busy.send_replace(Some(Instant::now()));
                }
            }
        }
    }
}

/// `pace` is how fast the card runs now, from 0 to 1.
fn needs_card(share: f64, pace: f64) -> bool {
    share * pace > BUSY
}

/// Write down whether the card is too hot, and how fast it runs.
async fn follow_heat(
    id: String,
    hot: &watch::Sender<bool>,
    pace: &watch::Sender<f64>,
) -> Result<()> {
    pace.send_replace(1.0); // until we know better
    let fastest = fastest_clock(&id).await;
    let (_monitor, mut lines) = monitor(&["dmon", "-s", "pc", "-d", "1"], &id)?;
    hot.send_replace(false); // if the driver tells us nothing, it still protects the card
    let (mut columns, mut looks) = (CardColumns::default(), 0);
    loop {
        let line = lines.next_line().await?.context(SILENT)?;
        let (heat, clock) = columns.read(&line);
        if let (Some(clock), Some(fastest)) = (clock, fastest) {
            pace.send_replace((clock / fastest).min(1.0));
        }
        let Some(heat) = heat else { continue };
        looks = if heat >= HOT { looks + 1 } else { 0 };
        let now = if *hot.borrow() {
            heat > COOL
        } else {
            looks >= HOT_LOOKS
        };
        hot.send_replace(now);
    }
}

/// In MHz, if the driver knows it.
async fn fastest_clock(id: &str) -> Option<f64> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=clocks.max.sm", "--format=csv,noheader,nounits"])
        .args(["-i", id])
        .output();
    let output = output.await.ok()?.stdout;
    let clock = String::from_utf8_lossy(&output).trim().parse().ok()?;
    (clock > 0.0).then_some(clock)
}

/// Where to find what in the table of `nvidia-smi dmon`, which has a line for the card
/// every second.
#[derive(Default)]
struct CardColumns {
    heat: Option<usize>,
    clock: Option<usize>,
}

impl CardColumns {
    /// The temperature, and the speed in MHz.
    fn read(&mut self, line: &str) -> (Option<f64>, Option<f64>) {
        if let Some(names) = line.trim().strip_prefix('#') {
            let find = |name| names.split_whitespace().position(|n| n == name);
            self.heat = find("gtemp").or(self.heat);
            self.clock = find("pclk").or(self.clock);
            return (None, None);
        }
        let number = |at: Option<usize>| line.split_whitespace().nth(at?)?.parse().ok();
        (number(self.heat), number(self.clock))
    }
}

/// Every engine that vorqify runs has our folder of engines in its path.
pub fn is_ours(process: u32) -> bool {
    let program = std::fs::read_link(format!("/proc/{process}/exe"));
    program.is_ok_and(|p| p.ends_with(crate::engine::PROGRAM))
}

/// Where to find what in the table of `nvidia-smi pmon`. It has a line for each
/// program, every second. The columns differ between versions of the driver.
#[derive(Default)]
struct Columns {
    process: Option<usize>,
    share: Option<usize>,
    name: Option<usize>,
}

impl Columns {
    /// A program, how much of the card's time it uses, in percent, and its name.
    fn read(&mut self, line: &str) -> Option<(u32, f64, String)> {
        if let Some(names) = line.trim().strip_prefix('#') {
            let find = |name| names.split_whitespace().position(|n| n == name);
            if let (Some(process), Some(share)) = (find("pid"), find("sm")) {
                (self.process, self.share) = (Some(process), Some(share));
                self.name = find("command");
            }
            return None;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let process = fields.get(self.process?)?.parse().ok()?;
        // "-" means that it does nothing.
        let share = fields.get(self.share?)?.parse().unwrap_or(0.0);
        let name = self.name.and_then(|at| fields.get(at));
        let name = name.map_or("Another program", |path| {
            path.rsplit('/').next().unwrap_or(path)
        });
        Some((process, share, name.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_the_driver_is_understood() {
        let mut columns = Columns::default();
        assert_eq!(columns.read("    0    1234     G    50     1"), None);
        assert_eq!(
            columns.read("# gpu         pid   type     sm    mem    enc    dec    command"),
            None
        );
        assert_eq!(
            columns.read("# Idx           #    C/G      %      %      %      %    name"),
            None
        );
        let mut read = |line| columns.read(line);
        assert_eq!(
            read("    0       1234     G     50     1      -      -    game"),
            Some((1234, 50.0, "game".into()))
        );
        assert_eq!(
            read("    0       1234     G      -      -      -      -    Xorg"),
            Some((1234, 0.0, "Xorg".into()))
        );
        assert_eq!(
            read("    0          -     -      -      -      -      -    -"),
            None
        );
    }

    #[test]
    fn heat_and_speed_of_the_card_are_understood() {
        let mut columns = CardColumns::default();
        let mut read = |line| columns.read(line);
        assert_eq!(
            read("    0     90     86      -   6000   1770"),
            (None, None)
        );
        assert_eq!(
            read("# gpu    pwr  gtemp  mtemp   mclk   pclk"),
            (None, None)
        );
        assert_eq!(
            read("# Idx      W      C      C    MHz    MHz"),
            (None, None)
        );
        let line = "    0     90     86      -   6000   1770";
        assert_eq!(read(line), (Some(86.0), Some(1770.0)));
        assert_eq!(
            read("    0      -      -      -      -      -"),
            (None, None)
        );
    }

    #[test]
    fn only_real_work_counts() {
        // a desktop on a GTX 1660 Ti that has slowed down
        assert!(!needs_card(35.0, 435.0 / 2100.0));
        // a video in a browser
        assert!(!needs_card(60.0, 600.0 / 2100.0));
        // a light game, and an AI program
        assert!(needs_card(40.0, 1500.0 / 2100.0));
        assert!(needs_card(98.0, 1900.0 / 2100.0));
    }

    #[test]
    fn a_laptop_without_power_is_noticed() {
        let folder = std::env::temp_dir().join(format!("vorqify-power-{}", std::process::id()));
        let write = |device: &str, name: &str, text: &str| {
            std::fs::create_dir_all(folder.join(device)).unwrap();
            std::fs::write(folder.join(device).join(name), format!("{text}\n")).unwrap();
        };
        assert!(!on_battery(&folder)); // a desktop computer
        write("mouse", "type", "Battery");
        write("mouse", "scope", "Device");
        write("mouse", "status", "Discharging");
        assert!(!on_battery(&folder));
        write("BAT0", "type", "Battery");
        write("BAT0", "status", "Discharging");
        write("AC", "type", "Mains");
        write("AC", "online", "0");
        assert!(on_battery(&folder));
        write("AC", "online", "1");
        assert!(!on_battery(&folder));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_choice_is_remembered_but_not_the_pause() {
        let folder = std::env::temp_dir().join(format!("vorqify-choice-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Choice::load(&folder).mode, Mode::Idle);
        let choice = Choice {
            mode: Mode::Always,
            paused: true,
        };
        choice.save(&folder).unwrap();
        let loaded = Choice::load(&folder);
        assert_eq!((loaded.mode, loaded.paused), (Mode::Always, false));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
