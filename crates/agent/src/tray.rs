//! The icon near the clock. It shows that sharing goes on when VS Code is closed, and lets
//! the owner pause or stop it.
//!
//! Linux desktops draw the icon and its menu themselves, and ask us over the session bus
//! what is in them. Ubuntu and KDE do. Plain GNOME shows no icons without an extension, and
//! then everything works as before, without one.

use std::path::PathBuf;
use std::time::Duration;

use ksni::menu::StandardItem;
use ksni::{Handle, Icon, MenuItem, ToolTip, Tray, TrayMethods};
use tokio::sync::watch;
use tokio::time::sleep;
use vorqify_network::orders::State;

use crate::control::Shown;
use crate::owner::{Choice, Pause};

const SHORT_PAUSE: Duration = Duration::from_secs(60 * 60);
/// The sizes that we draw. The desktop takes the best one.
const SIZES: [u16; 4] = [16, 22, 32, 48];

/// What the owner can do here.
#[derive(Clone)]
pub struct Buttons {
    pub stop: watch::Sender<bool>,
    pub choice: watch::Sender<Choice>,
    /// The extension starts sharing again as long as this file exists.
    pub mark: PathBuf,
}

/// Show the icon until the agent ends.
pub async fn show(mut shown: watch::Receiver<Shown>, buttons: Buttons) {
    let view = View::of(&shown.borrow_and_update());
    // The desktop may start after us, or never show icons.
    let icon = TrayIcon { view, buttons }.assume_sni_available(true);
    let handle: Handle<TrayIcon> = match icon.spawn().await {
        Ok(handle) => handle,
        Err(error) => return println!("No icon near the clock: {error}"),
    };
    while shown.changed().await.is_ok() {
        let view = View::of(&shown.borrow_and_update());
        let same = handle.update(|icon| {
            let same = icon.view == view;
            icon.view = view;
            same
        });
        if same.await.is_none() {
            return;
        }
    }
}

struct TrayIcon {
    view: View,
    buttons: Buttons,
}

/// The state in a few words, the same as in VS Code (extension/panel/panel.ts).
#[derive(Clone, Debug, PartialEq)]
struct View {
    title: &'static str,
    /// Often empty.
    text: String,
    /// The card is not used, so the icon is pale.
    rests: bool,
    paused: bool,
    stopping: bool,
}

impl View {
    fn of(shown: &Shown) -> Self {
        let alone = shown.model.as_ref().is_some_and(|m| m.parts > 1) && shown.connected == 0;
        let title = match (shown.state, shown.pause) {
            (State::Ready, _) if shown.questions > 0 => "Working",
            (State::Ready, _) if alone => "Ready. Waiting for other members",
            (State::Ready, _) => "Ready",
            (State::Paused, Some(Pause::Asked)) => "Paused by you",
            (State::Paused, Some(Pause::CardInUse)) => "Waiting until your card is free",
            (State::Paused, Some(Pause::Hot)) => "Waiting until your card has cooled down",
            (State::Paused, Some(Pause::Battery)) => "Waiting until your laptop is plugged in",
            (State::Paused, Some(Pause::InUse)) => "Waiting until you're away",
            (State::Paused, _) => "Not sharing yet",
            (State::Waiting, _) => "Waiting for work",
            (State::Checking | State::Testing | State::Downloading | State::Loading, _) => {
                "Getting ready"
            }
            (State::Problem, _) => "Problem",
            (State::Off, _) => "Stopping",
        };
        // The numbers and reasons are in VS Code, under More details.
        let too_full = shown.message.contains("free memory");
        let text = match (&shown.download, shown.state) {
            (Some(p), _) => format!("{}%", p.done_mb * 100 / p.total_mb.max(1)),
            (None, State::Problem | State::Waiting) if too_full => {
                "Your card is too full at the moment. We try again by ourselves.".into()
            }
            (None, State::Problem) => "Something went wrong. We try again by ourselves.".into(),
            (None, State::Paused) if shown.pause == Some(Pause::Unknown) => {
                "To share, choose Always in VS Code.".into()
            }
            _ => String::new(),
        };
        Self {
            title,
            text,
            rests: !matches!(shown.state, State::Ready | State::Loading | State::Testing),
            paused: shown.pause == Some(Pause::Asked),
            stopping: shown.state == State::Off,
        }
    }
}

impl TrayIcon {
    fn pause(&self, pause: bool) {
        self.buttons.choice.send_modify(|c| c.paused = pause);
    }

    /// If the owner resumes and pauses again before the time is over, the new pause stays.
    fn pause_for_a_while(&self) {
        self.pause(true);
        let choice = self.buttons.choice.clone();
        tokio::spawn(async move {
            let mut changes = choice.subscribe();
            tokio::select! {
                () = sleep(SHORT_PAUSE) => choice.send_modify(|c| c.paused = false),
                _ = changes.wait_for(|c| !c.paused) => {}
            }
        });
    }

    fn stop(&self) {
        // First the mark, or VS Code would start sharing again the next time that it opens.
        if let Err(error) = std::fs::remove_file(&self.buttons.mark)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Cannot remember that sharing is off: {error}");
        }
        self.buttons.stop.send_replace(true);
    }
}

impl Tray for TrayIcon {
    /// A click with either button opens the menu.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "vorqify".into()
    }

    fn title(&self) -> String {
        format!("vorqify: {}", self.view.title)
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        SIZES.map(|size| draw(size, self.view.rests)).into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.title(),
            description: self.view.text.clone(),
            ..ToolTip::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let line = |label: String| {
            // An underscore would mark a letter for the keyboard.
            let label = label.replace('_', "__");
            MenuItem::from(StandardItem {
                label,
                enabled: false,
                ..StandardItem::default()
            })
        };
        let button = |label: &str, act: fn(&Self)| {
            MenuItem::from(StandardItem {
                label: label.into(),
                activate: Box::new(move |icon: &mut Self, _| act(icon)),
                ..StandardItem::default()
            })
        };
        let mut menu = vec![line(self.title())];
        if !self.view.text.is_empty() {
            menu.push(line(self.view.text.clone()));
        }
        if self.view.stopping {
            return menu;
        }
        menu.push(MenuItem::Separator);
        if self.view.paused {
            menu.push(button("Resume", |icon| icon.pause(false)));
        } else {
            menu.push(button("Pause for 1 hour", Self::pause_for_a_while));
            menu.push(button("Pause until I resume", |icon| icon.pause(true)));
        }
        menu.push(button("Stop sharing", Self::stop));
        menu
    }
}

/// Our logo: a V of five tiles, one of them orange, on a dark round square. So it can be
/// seen on dark and on light desktops.
fn draw(size: u16, pale: bool) -> Icon {
    const DARK: [f32; 3] = [75.0, 25.0, 55.0];
    const WHITE: [f32; 3] = [255.0, 255.0, 255.0];
    const ORANGE: [f32; 3] = [247.0, 118.0, 49.0];
    // On a square from -1 to 1. The tiles stand on a corner.
    const TILES: [(f32, f32, [f32; 3]); 5] = [
        (-0.64, -0.32, WHITE),
        (-0.32, 0.0, WHITE),
        (0.0, 0.32, WHITE),
        (0.32, 0.0, WHITE),
        (0.64, -0.32, ORANGE),
    ];
    let pixel = 2.0 / f32::from(size);
    // How much of a pixel is inside a round square, from its distance to the edge.
    let inside = |x: f32, y: f32, half: f32, round: f32| {
        let (dx, dy) = (x.abs() - half + round, y.abs() - half + round);
        let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round;
        (0.5 - outside / pixel).clamp(0.0, 1.0)
    };
    let mut data = Vec::with_capacity(usize::from(size) * usize::from(size) * 4);
    for row in 0..size {
        for column in 0..size {
            let place = |at: u16| (f32::from(at) + 0.5) * pixel - 1.0;
            let (x, y) = (place(column), place(row));
            let mut color = DARK;
            for (left, top, tile) in TILES {
                let (dx, dy) = (x - left, y - top);
                let turn = std::f32::consts::FRAC_1_SQRT_2;
                let part = inside((dx + dy) * turn, (dy - dx) * turn, 0.205, 0.04);
                for (color, tile) in color.iter_mut().zip(tile) {
                    *color += (tile - *color) * part;
                }
            }
            let strength = if pale { 0.5 } else { 1.0 };
            data.push((inside(x, y, 1.0, 0.3) * strength * 255.0) as u8);
            data.extend(color.map(|c| c as u8));
        }
    }
    Icon {
        width: size.into(),
        height: size.into(),
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::Holding;

    fn shown(state: State) -> Shown {
        Shown {
            state,
            ..Shown::default()
        }
    }

    fn icon(shown: &Shown) -> TrayIcon {
        TrayIcon {
            view: View::of(shown),
            buttons: Buttons {
                stop: watch::Sender::new(false),
                choice: watch::Sender::new(Choice::default()),
                mark: std::env::temp_dir().join("vorqify-no-such-mark"),
            },
        }
    }

    fn labels(icon: &TrayIcon) -> Vec<String> {
        let items = icon.menu().into_iter();
        items
            .map(|item| match item {
                MenuItem::Standard(item) => item.label,
                _ => "-".into(),
            })
            .collect()
    }

    #[test]
    fn the_menu_fits_the_state() {
        let mut now = shown(State::Ready);
        now.connected = 2;
        let choices = ["Pause for 1 hour", "Pause until I resume", "Stop sharing"];
        assert_eq!(labels(&icon(&now))[..2], ["vorqify: Ready", "-"]);
        assert_eq!(labels(&icon(&now))[2..], choices);
        (now.connected, now.model) = (
            0,
            Some(Holding {
                name: "Test".into(),
                part: 1,
                parts: 3,
            }),
        );
        assert_eq!(
            icon(&now).title(),
            "vorqify: Ready. Waiting for other members"
        );

        let mut paused = shown(State::Paused);
        paused.pause = Some(Pause::Asked);
        let found = labels(&icon(&paused));
        assert_eq!(
            found,
            ["vorqify: Paused by you", "-", "Resume", "Stop sharing"]
        );
        assert_eq!(labels(&icon(&shown(State::Off))), ["vorqify: Stopping"]);

        let mut full = shown(State::Problem);
        full.message = "the card has 4.1 GB of free memory, and this part needs 5.2 GB".into();
        let simple = "Your card is too full at the moment. We try again by ourselves.";
        assert_eq!(labels(&icon(&full))[..2], ["vorqify: Problem", simple]);
        let mut getting = shown(State::Downloading);
        getting.download = Some(crate::control::Progress {
            done_mb: 812,
            total_mb: 2400,
        });
        assert_eq!(
            labels(&icon(&getting))[..2],
            ["vorqify: Getting ready", "33%"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_pause_ends_by_itself() {
        let icon = icon(&shown(State::Ready));
        let paused = || icon.buttons.choice.borrow().paused;
        icon.pause_for_a_while();
        sleep(SHORT_PAUSE - Duration::from_secs(1)).await;
        assert!(paused());
        sleep(Duration::from_secs(2)).await;
        assert!(!paused());

        // The owner resumes earlier, and then pauses for good.
        icon.pause_for_a_while();
        sleep(Duration::from_secs(60)).await;
        icon.pause(false);
        sleep(Duration::from_secs(60)).await;
        icon.pause(true);
        sleep(SHORT_PAUSE * 2).await;
        assert!(paused());
    }

    #[test]
    fn the_icon_has_all_its_colors() {
        for size in SIZES {
            let icon = draw(size, false);
            assert_eq!(icon.data.len(), usize::from(size).pow(2) * 4);
            let pixels: Vec<_> = icon.data.chunks(4).collect();
            assert!(pixels[0][0] < 100, "the corners are round");
            assert!(pixels.iter().any(|p| p[1] > 230 && p[2] < 140), "orange");
            assert!(pixels.iter().any(|p| p[1] > 230 && p[3] > 230), "white");
        }
    }
}
