//! Text read from a picture of a window, as something to point at or click.
//!
//! Nothing is known about it except what it says and where it was, so it is
//! read again right before a click.

use std::hash::{DefaultHasher, Hash, Hasher};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::HWND;

use crate::input::{self, Mouse};
use crate::overlay::Area;
use crate::system;
use crate::vision::{self, TextSpot};

/// Starts the id of every spot, so it is never taken for a control's.
const ID_PREFIX: &str = "text-";

pub struct Spot {
    window: HWND,
    /// Where the window was when it was read.
    frame: Area,
    language: String,
    seen: TextSpot,
}

/// What was read, and a note for the reader about how far to trust it.
pub struct Reading {
    pub spots: Vec<Spot>,
    pub note: String,
}

/// Reads a window, which must not be minimized.
pub fn read(window: HWND) -> Result<Reading> {
    let wanted = vision::display_language()?;
    let available = vision::available_languages();
    let language = choose_language(&wanted, vision::can_read(&wanted), &available)
        .context("this PC has no text recognition installed")?;
    let frame = system::window_area(window).context("the window is not on screen")?;
    let seen = vision::read_text_in(window, &language)?;
    let note = note(&wanted, &language, seen.len());
    let spots = seen.into_iter().map(|seen| Spot {
        window,
        frame,
        language: language.clone(),
        seen,
    });
    Ok(Reading {
        spots: spots.collect(),
        note,
    })
}

/// The language of Windows if it can be read, otherwise one that can. English
/// first, since many apps are only in English.
fn choose_language(wanted: &str, can_read: bool, available: &[String]) -> Option<String> {
    if can_read {
        return Some(wanted.into());
    }
    let english = available.iter().find(|l| l.starts_with("en"));
    english.or(available.first()).cloned()
}

fn note(wanted: &str, used: &str, count: usize) -> String {
    let instead = if wanted == used {
        String::new()
    } else {
        format!(" This PC cannot read {wanted} in pictures, so {used} was used.")
    };
    if count == 0 {
        return format!("No readable text was found in {used}.{instead}");
    }
    format!(
        "Entries of kind Text were read from a picture of the window in {used}. They may be plain \
         text, not buttons, and may be misread.{instead}"
    )
}

pub fn is_spot_id(id: &str) -> bool {
    id.starts_with(ID_PREFIX)
}

impl Spot {
    pub fn text(&self) -> &str {
        &self.seen.text
    }

    /// Changes as soon as the text says something else or is somewhere else.
    pub fn id(&self) -> String {
        let a = self.seen.area.relative_to(self.frame);
        let mut hash = DefaultHasher::new();
        (&self.seen.text, a.left, a.top, a.right, a.bottom).hash(&mut hash);
        format!("{ID_PREFIX}{:x}", hash.finish())
    }

    /// Where it is if it moved along with its window. Only a fresh reading can
    /// tell whether it is still there, and that is too slow to repeat.
    pub fn area(&self) -> Option<Area> {
        moved(
            self.seen.area,
            self.frame,
            system::window_area(self.window)?,
        )
    }

    /// Reads the window again and uses the mouse only if the same text is still
    /// there. `stopped` is asked after that, because reading takes a moment.
    pub fn mouse(&self, action: Mouse, stopped: impl FnOnce() -> Result<()>) -> Result<()> {
        let expected = self.area().context("the window moved or was closed")?;
        let now = vision::read_text_in(self.window, &self.language)?;
        let (x, y) = still_there(&now, &self.seen.text, expected)
            .context("that text is no longer there, so nothing was done; read the window again")?;
        stopped()?;
        if !input::is_on_top(self.window, x, y) {
            bail!(
                "something else covers that text, so nothing was done; ask the person to move it"
            );
        }
        input::mouse(self.window, x, y, action)
    }
}

/// Follows a window that moved. After a resize the text may be anywhere.
fn moved(seen: Area, from: Area, to: Area) -> Option<Area> {
    let size = |a: Area| (a.right - a.left, a.bottom - a.top);
    (size(from) == size(to)).then(|| seen.relative_to(from).placed_in(to))
}

/// The middle of the same text at the same place, if it is in this reading.
fn still_there(now: &[TextSpot], text: &str, expected: Area) -> Option<(i32, i32)> {
    let (x, y) = expected.centre();
    now.iter()
        .find(|spot| spot.text == text && spot.area.contains(x, y))
        .map(|spot| spot.area.centre())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    fn spot(text: &str, area: Area) -> TextSpot {
        TextSpot {
            text: text.into(),
            area,
        }
    }

    #[test]
    fn only_the_same_text_in_the_same_place_is_clicked() {
        let place = area(100, 100, 160, 120);
        let same = [spot("Save", area(101, 99, 161, 120))];
        assert!(still_there(&same, "Save", place).is_some());
        let changed = [spot("Delete", place)];
        assert!(still_there(&changed, "Save", place).is_none());
        let elsewhere = [
            spot("Save", area(100, 300, 160, 320)),
            spot("Delete", place),
        ];
        assert!(still_there(&elsewhere, "Save", place).is_none());
        assert!(still_there(&[], "Save", place).is_none());
    }

    #[test]
    fn spots_follow_a_moved_window_but_not_a_resized_one() {
        let seen = area(110, 120, 150, 140);
        let from = area(100, 100, 500, 400);
        let to = moved(seen, from, area(-200, 50, 200, 350));
        assert_eq!(to, Some(area(-190, 70, -150, 90)));
        assert_eq!(moved(seen, from, area(100, 100, 600, 400)), None);
    }

    #[test]
    fn an_id_goes_stale_when_the_text_changes_or_moves() {
        let id = |text: &str, place, frame| {
            let language = String::new();
            let window = HWND::default();
            let seen = spot(text, place);
            let spot = Spot {
                window,
                frame,
                language,
                seen,
            };
            spot.id()
        };
        let frame = area(0, 0, 300, 300);
        let first = id("Save", area(10, 10, 50, 30), frame);
        assert!(is_spot_id(&first));
        assert_ne!(first, id("Send", area(10, 10, 50, 30), frame));
        assert_ne!(first, id("Save", area(10, 40, 50, 60), frame));
        // Moving the whole window changes nothing inside it.
        let moved = id("Save", area(60, 10, 100, 30), area(50, 0, 350, 300));
        assert_eq!(first, moved);
    }

    #[test]
    fn another_language_is_used_and_named() {
        let available = ["de-DE".to_string(), "en-US".to_string()];
        assert_eq!(choose_language("de-DE", true, &available).unwrap(), "de-DE");
        let used = choose_language("bn-BD", false, &available).unwrap();
        assert_eq!(used, "en-US");
        assert_eq!(
            choose_language("bn-BD", false, &available[..1]).unwrap(),
            "de-DE"
        );
        assert_eq!(choose_language("bn-BD", false, &[]), None);
        for count in [0, 5] {
            let note = note("bn-BD", &used, count);
            assert!(note.contains("bn-BD") && note.contains("en-US"), "{note}");
        }
    }

    #[test]
    fn finding_nothing_does_not_mean_empty() {
        let note = note("en-US", "en-US", 0);
        assert_eq!(note, "No readable text was found in en-US.");
    }
}
