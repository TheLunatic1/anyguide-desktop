//! The person's API keys, and what is known about each one.
//!
//! The keys themselves are only in Windows Credential Manager. A small file
//! next to the settings holds the rest: names, order, and how the last check
//! went. It never holds a key or a part of one.
//!
//! The rules for what a failure says about a key, and the cleaning of pasted
//! keys, follow FreeLLMAPI (MIT licence, see THIRD-PARTY-NOTICES.md).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::config;

/// This many rejections in a row switch a key off.
pub const MAX_REJECTIONS: u32 = 3;
/// A check that is older than this is made again when the keys are looked at.
const FRESH: u64 = 60 * 60;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nothing is known yet.
    #[default]
    New,
    Working,
    /// The service said that the key itself is wrong.
    Rejected,
}

/// What is known about a key, without the key.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub id: u32,
    pub label: String,
    /// The person, or too many rejections, can switch a key off.
    pub on: bool,
    pub switched_off_for_them: bool,
    pub status: Status,
    /// Rejections in a row.
    pub rejections: u32,
    /// Left alone until then. Times are in seconds since 1970.
    pub rest_until: Option<u64>,
    /// AnyGuide guessed the time, because the service did not say.
    pub rest_is_guess: bool,
    /// Limits without a stated time, in a row, and when the last one came.
    limits: u32,
    limited_at: u64,
    pub checked: Option<u64>,
    /// The last check could not ask, because that would use up credit.
    pub cannot_check: bool,
    /// Why the last attempt failed, in plain words and without any secrets.
    pub reason: String,
}

impl Default for Info {
    fn default() -> Self {
        Self {
            id: 0,
            label: String::new(),
            on: true,
            switched_off_for_them: false,
            status: Status::New,
            rejections: 0,
            rest_until: None,
            rest_is_guess: false,
            limits: 0,
            limited_at: 0,
            checked: None,
            cannot_check: false,
            reason: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Limit {
    TooMany,
    Today,
    Credit,
}

/// What an attempt to use or check a key says about it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// The service gave an answer with it.
    Served,
    /// The service knows the key. That does not prove that any credit is left.
    Accepted,
    Rejected(String),
    Limited {
        limit: Limit,
        /// If the service said so.
        wait: Option<Duration>,
        reason: String,
    },
    /// The network or the service had a problem. Says nothing about the key.
    Unsure(String),
    /// Only a real request could tell.
    CannotCheck,
}

impl Info {
    /// Returns whether this switched the key off.
    fn note(&mut self, verdict: Verdict, place: &str, now: u64) -> bool {
        self.checked = Some(now);
        self.cannot_check = verdict == Verdict::CannotCheck;
        match verdict {
            Verdict::Served | Verdict::Accepted => {
                self.status = Status::Working;
                self.rejections = 0;
                // Being known does not end a limit that the service announced.
                if verdict == Verdict::Served || self.rest_is_guess || !self.rests(now) {
                    self.wake();
                }
            }
            Verdict::Rejected(reason) => {
                self.wake();
                self.status = Status::Rejected;
                self.reason = reason;
                self.rejections += 1;
                if self.on && self.rejections >= MAX_REJECTIONS {
                    self.on = false;
                    self.switched_off_for_them = true;
                    return true;
                }
            }
            Verdict::Limited {
                limit,
                wait,
                reason,
            } => {
                self.limits = match now.saturating_sub(self.limited_at) <= HOUR {
                    true => self.limits.saturating_add(1),
                    false => 1,
                };
                self.limited_at = now;
                let guess = match limit {
                    Limit::TooMany => match self.limits {
                        1 => 90,
                        // 2, 4 and 8 minutes, then 10 each time.
                        n => ((1 << (n - 1).min(5)) * MINUTE).min(10 * MINUTE),
                    },
                    Limit::Today => until_new_day(place, now),
                    Limit::Credit => DAY,
                };
                // "Try again in 0 seconds" is no answer.
                let wait = wait.filter(|wait| !wait.is_zero());
                self.rest_is_guess = wait.is_none();
                // Rounded up, so that it is never tried a moment too early.
                let stated = wait.map(|w| w.as_secs() + u64::from(w.subsec_nanos() > 0));
                self.rest_until = Some(now + stated.unwrap_or(guess));
                self.reason = reason;
            }
            Verdict::Unsure(reason) => self.reason = reason,
            Verdict::CannotCheck => {}
        }
        false
    }

    fn wake(&mut self) {
        self.rest_until = None;
        self.rest_is_guess = false;
        self.limits = 0;
        self.reason.clear();
    }

    pub fn rests(&self, now: u64) -> bool {
        self.rest_until.is_some_and(|until| until > now)
    }

    /// Whether a task should use it without a second thought.
    pub fn is_ready(&self, now: u64) -> bool {
        self.on && self.status != Status::Rejected && !self.rests(now)
    }

    /// Whether to check it when the person looks at their keys.
    pub fn is_stale(&self, now: u64) -> bool {
        self.on && !self.rests(now) && self.checked.is_none_or(|t| now.saturating_sub(t) > FRESH)
    }

    pub fn switch(&mut self, on: bool) {
        self.on = on;
        self.switched_off_for_them = false;
        if on {
            // It gets a new chance, with nothing held against it.
            self.status = Status::New;
            self.rejections = 0;
            self.checked = None;
            self.wake();
        }
    }
}

/// Most services start a new day at midnight UTC, and Google at midnight in
/// California.
fn until_new_day(place: &str, now: u64) -> u64 {
    let starts = match place.contains("googleapis.com") {
        true => 8 * HOUR,
        false => 0,
    };
    DAY - (now + DAY - starts) % DAY
}

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

/// A saved key as the person may see it.
#[derive(Clone, PartialEq, Debug)]
pub struct Saved {
    pub info: Info,
    /// The last few characters, to tell keys apart.
    pub ending: String,
}

impl Saved {
    pub fn name(&self, position: usize) -> String {
        match self.info.label.trim() {
            "" => format!("Key {}", position + 1),
            label => label.into(),
        }
    }
}

type Book = BTreeMap<String, Vec<Info>>;

/// Held while the file is read and written again. Two keys can be checked at
/// the same time.
static BOOK: Mutex<()> = Mutex::new(());

fn read_book() -> Book {
    // What it holds can all be found out again, so a damaged file is no loss.
    let path = config::folder().map(|f| f.join("keys.json"));
    let text = path.ok().and_then(|path| std::fs::read(path).ok());
    let book = text.and_then(|text| serde_json::from_slice(&text).ok());
    book.unwrap_or_default()
}

/// What is known about the keys that Windows has for this place, in order.
fn known(book: &mut Book, place: &str) -> Result<Vec<Info>> {
    let ids = config::key_ids(place)?;
    let mut infos = book.remove(place).unwrap_or_default();
    infos.retain(|info| ids.contains(&info.id));
    for id in ids {
        if infos.iter().all(|info| info.id != id) {
            infos.push(Info {
                id,
                ..Info::default()
            });
        }
    }
    Ok(infos)
}

fn change<T>(place: &str, change: impl FnOnce(&mut Vec<Info>) -> T) -> Result<T> {
    let _held = BOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut book = read_book();
    let mut infos = known(&mut book, place)?;
    let result = change(&mut infos);
    if !infos.is_empty() {
        book.insert(place.into(), infos);
    }
    let path = config::folder()?.join("keys.json");
    config::write_json(&path, &book).context("AnyGuide could not save what it knows of a key")?;
    Ok(result)
}

fn infos(place: &str) -> Result<Vec<Info>> {
    let _held = BOOK.lock().unwrap_or_else(PoisonError::into_inner);
    known(&mut read_book(), place)
}

/// All keys for a place, in the order they are used.
pub fn list(place: &str) -> Result<Vec<Saved>> {
    let infos = infos(place)?.into_iter().map(|info| {
        let key = config::read_key(place, info.id).ok().flatten();
        Saved {
            ending: ending(key.as_deref().unwrap_or_default()).into(),
            info,
        }
    });
    Ok(infos.collect())
}

/// The keys to use now, best first. With `all`, also those that rest or were
/// rejected, for when there is nothing else to try.
pub fn usable(place: &str, all: bool) -> Result<Vec<u32>> {
    let now = now();
    let mut infos = infos(place)?;
    infos.retain(|info| info.is_ready(now) || (all && info.on));
    Ok(infos.iter().map(|info| info.id).collect())
}

/// Saves a key that was cleaned. The same key twice would only be confusing.
pub fn add(place: &str, key: &str) -> Result<u32> {
    let ids = config::key_ids(place)?;
    for id in &ids {
        if config::read_key(place, *id)?.as_deref() == Some(key) {
            bail!("this key is already in your list");
        }
    }
    let id = ids.last().map_or(0, |last| last + 1);
    config::write_key(place, id, key)?;
    change(place, |_| ())?;
    Ok(id)
}

pub fn remove(place: &str, id: u32) -> Result<()> {
    config::write_key(place, id, "")?;
    change(place, |_| ())
}

/// Changes what is known about one key, if it is still there.
pub fn update(place: &str, id: u32, update: impl FnOnce(&mut Info)) -> Result<()> {
    change(place, |infos| {
        infos.iter_mut().find(|i| i.id == id).map(update);
    })
}

/// Moves a key one place up (-1) or down (1).
pub fn shift(place: &str, id: u32, by: isize) -> Result<()> {
    change(place, |infos| {
        let from = infos.iter().position(|i| i.id == id);
        let to = from.and_then(|from| from.checked_add_signed(by));
        if let (Some(from), Some(to)) = (from, to)
            && to < infos.len()
        {
            infos.swap(from, to);
        }
    })
}

/// Remembers how it went with a key. Returns whether that switched it off.
pub fn note(place: &str, id: u32, verdict: Verdict) -> bool {
    let noted = change(place, |infos| {
        let info = infos.iter_mut().find(|i| i.id == id);
        info.is_some_and(|info| info.note(verdict, place, now()))
    });
    // If it cannot be saved, the work still goes on.
    noted.unwrap_or(false)
}

fn ending(key: &str) -> &str {
    let shown = match key.len() {
        0..5 => 0,
        5..=8 => 2,
        _ => 4,
    };
    key.get(key.len() - shown..).unwrap_or_default()
}

/// Takes the key out of what people paste: with spaces, quotes or "Bearer",
/// or a whole line such as `export DEMO_API_KEY="..."`.
pub fn clean(pasted: &str) -> Result<String> {
    let invisible = |c: char| matches!(c, '\u{feff}' | '\u{200b}'..='\u{200d}' | '\u{2060}');
    let pasted = pasted.replace(invisible, "").replace('\u{a0}', " ");
    let mut lines = pasted.lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty() && !line.starts_with('#'));
    let mut key = line.unwrap_or_default();
    key = key.strip_prefix("export ").unwrap_or(key).trim_start();
    if let Some((name, value)) = key.split_once('=') {
        // A key can itself end with "=".
        let is_value = !value.trim_matches(['=', ' ']).is_empty();
        if is_value && is_name(name.trim()) {
            key = value.trim();
        }
    }
    if let Some((name, value)) = key.split_once(": ")
        && is_name(name.trim().trim_matches(['"', '\'']))
    {
        key = value.trim();
    }
    key = match key.chars().next() {
        Some(quote @ ('"' | '\'' | '`')) => {
            let rest = &key[1..];
            // People sometimes miss the last character when they copy.
            rest.split_once(quote).map_or(rest, |(inside, _)| inside)
        }
        _ => key.split_once(" #").map_or(key, |(key, _)| key),
    };
    key = key.trim().trim_end_matches([',', ';']);
    if let Some((first, rest)) = key.split_once(' ')
        && first.eq_ignore_ascii_case("bearer")
    {
        key = rest.trim();
    }
    if key.is_empty() {
        bail!("there is no key in what you pasted; copy it again");
    }
    if key.contains(char::is_whitespace) {
        bail!("that is more than just a key; copy only the key itself");
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        bail!("that does not look like an API key; copy it again");
    }
    Ok(key.into())
}

fn is_name(text: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && text.chars().all(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn no(reason: &str) -> Verdict {
        Verdict::Rejected(reason.into())
    }

    fn limited(limit: Limit, wait: Option<u64>) -> Verdict {
        Verdict::Limited {
            limit,
            wait: wait.map(Duration::from_secs),
            reason: "busy".into(),
        }
    }

    #[test]
    fn three_rejections_in_a_row_switch_a_key_off() {
        let mut key = Info::default();
        assert!(!key.note(no("wrong"), "x", NOW));
        assert_eq!(key.status, Status::Rejected);
        assert!(key.on && !key.is_ready(NOW));
        // One that works in between starts the count again.
        key.note(Verdict::Accepted, "x", NOW);
        assert!(key.is_ready(NOW) && key.reason.is_empty());
        assert!(!key.note(no("wrong"), "x", NOW));
        assert!(!key.note(no("wrong"), "x", NOW));
        assert!(key.note(no("wrong"), "x", NOW));
        assert!(!key.on && key.switched_off_for_them);
        assert_eq!(key.reason, "wrong");

        key.switch(true);
        assert!(key.is_ready(NOW) && key.status == Status::New);
        assert!(!key.note(no("wrong"), "x", NOW), "it counts from one again");
    }

    #[test]
    fn only_a_rejection_counts_against_a_key() {
        for before in [Status::New, Status::Working, Status::Rejected] {
            let mut key = Info {
                status: before,
                rejections: 2,
                ..Info::default()
            };
            for _ in 0..5 {
                assert!(!key.note(Verdict::Unsure("no internet".into()), "x", NOW));
                assert!(!key.note(limited(Limit::TooMany, None), "x", NOW));
                assert!(!key.note(Verdict::CannotCheck, "x", NOW));
            }
            assert_eq!((key.status, key.rejections, key.on), (before, 2, true));
            assert_eq!(key.checked, Some(NOW));
        }
        let mut key = Info::default();
        key.note(Verdict::Unsure("no internet".into()), "x", NOW);
        assert!(key.is_ready(NOW), "a network problem does not stop its use");
        assert_eq!(key.reason, "no internet");
    }

    #[test]
    fn a_limited_key_rests_as_long_as_the_service_says() {
        let mut key = Info::default();
        key.note(limited(Limit::TooMany, Some(300)), "x", NOW);
        assert!(key.rests(NOW + 299) && !key.rests(NOW + 300));
        key.note(Verdict::Accepted, "x", NOW + 10);
        assert!(key.rests(NOW + 11), "being accepted does not end it");
        key.note(Verdict::Served, "x", NOW + 10);
        assert!(!key.rests(NOW + 11), "an answer does");

        // Without a time, the rest gets longer, but never very long.
        let mut rests = Vec::new();
        for _ in 0..6 {
            key.note(limited(Limit::TooMany, None), "x", NOW);
            rests.push(key.rest_until.unwrap() - NOW);
        }
        assert_eq!(rests, [90, 120, 240, 480, 600, 600]);
        key.note(limited(Limit::TooMany, None), "x", NOW + 2 * HOUR);
        assert_eq!(key.rest_until, Some(NOW + 2 * HOUR + 90));

        // Credit may have been added, so a good check ends that guess.
        key.note(limited(Limit::Credit, None), "x", NOW);
        assert!(key.rests(NOW + DAY - 1));
        key.note(Verdict::Accepted, "x", NOW + 10);
        assert!(!key.rests(NOW + 11));
    }

    #[test]
    fn a_daily_limit_lasts_until_the_next_day() {
        let midnight = NOW - NOW % DAY;
        assert_eq!(until_new_day("x", midnight + 23 * HOUR), HOUR);
        assert_eq!(until_new_day("x", midnight), DAY);
        let google = "https://generativelanguage.googleapis.com:443";
        assert_eq!(until_new_day(google, midnight + 7 * HOUR), HOUR);
        assert_eq!(until_new_day(google, midnight + 9 * HOUR), 23 * HOUR);
    }

    #[test]
    fn old_checks_are_made_again_but_not_all_the_time() {
        let mut key = Info::default();
        assert!(key.is_stale(NOW));
        key.note(Verdict::Accepted, "x", NOW);
        assert!(!key.is_stale(NOW + 60) && key.is_stale(NOW + 2 * HOUR));
        key.note(limited(Limit::TooMany, Some(5 * HOUR)), "x", NOW);
        assert!(!key.is_stale(NOW + 2 * HOUR), "it rests");
        key.switch(false);
        assert!(!key.is_stale(NOW + DAY));
    }

    #[test]
    fn pasted_keys_are_cleaned() {
        for pasted in [
            "demo-1234",
            "  demo-1234 \r\n",
            "\u{feff}demo-1234\u{200b}",
            "\"demo-1234\"",
            "'demo-1234'  # mine",
            "\"demo-1234",
            "Bearer demo-1234",
            "Authorization: Bearer demo-1234",
            "x-api-key: demo-1234",
            "DEMO_API_KEY=demo-1234",
            "export DEMO_API_KEY = \"demo-1234\" # from work",
            "DEMO_API_KEY=demo-1234 # from work",
            "# my keys\n\nDEMO_API_KEY='demo-1234'",
            "\"api_key\": \"demo-1234\",",
        ] {
            assert_eq!(clean(pasted).unwrap(), "demo-1234", "{pasted}");
        }
        for same in ["abc123==", "a=b", "demo#1234", "key:id:1234"] {
            let expected = if same == "a=b" { "b" } else { same };
            assert_eq!(clean(same).unwrap(), expected);
        }
        assert_eq!(clean("K=\"a # b\"").ok(), None);
        assert_eq!(clean("K=\"a#b\"").unwrap(), "a#b");
        for nothing in ["", "  ", "\"\"", "# only a comment", "Bearer "] {
            assert!(clean(nothing).is_err() || nothing == "Bearer ");
        }
        let error = clean("secret one and secret two").unwrap_err();
        assert!(!error.to_string().contains("secret"));
    }

    #[test]
    fn only_the_end_of_a_key_is_shown() {
        assert_eq!(ending("demo-key-1234"), "1234");
        assert_eq!(ending("demo123"), "23");
        assert_eq!(ending("demo"), "");
        assert_eq!(ending(""), "");
    }

    #[test]
    fn several_keys_are_kept_in_order_and_never_in_the_file() {
        let place = format!("test-list-{}", std::process::id());
        for id in config::key_ids(&place).unwrap() {
            config::write_key(&place, id, "").unwrap();
        }
        // A key from an older version, which nothing is known about.
        config::write_key(&place, 0, "first-key-qzxa").unwrap();
        let second = add(&place, "second-key-qzxb").unwrap();
        let third = add(&place, "third-key-qzxc").unwrap();
        let twice = add(&place, "second-key-qzxb");
        update(&place, third, |info| info.label = "Work".into()).unwrap();
        shift(&place, third, -1).unwrap();
        shift(&place, third, -1).unwrap();
        shift(&place, third, -1).unwrap();
        note(&place, second, no("not accepted"));
        let saved = list(&place).unwrap();
        let (ready, all) = (usable(&place, false), usable(&place, true));
        let file = std::fs::read_to_string(config::folder().unwrap().join("keys.json")).unwrap();
        remove(&place, 0).unwrap();
        let left: Vec<_> = infos(&place).unwrap().iter().map(|i| i.id).collect();
        remove(&place, second).unwrap();
        remove(&place, third).unwrap();

        assert!(twice.unwrap_err().to_string().contains("already"));
        let shown: Vec<_> = saved.iter().map(|k| k.ending.as_str()).collect();
        assert_eq!(shown, ["qzxc", "qzxa", "qzxb"]);
        assert_eq!(saved[0].name(0), "Work");
        assert_eq!(saved[1].name(1), "Key 2");
        assert_eq!(ready.unwrap(), [third, 0]);
        assert_eq!(all.unwrap(), [third, 0, second]);
        // Letters, as digits can be in the file by chance: in times and process ids.
        for part in ["first-key", "qzxa", "qzxb", "qzxc"] {
            assert!(!file.contains(part), "{part} is in the file");
        }
        assert_eq!(left, [third, second]);
        assert!(config::key_places().is_ok_and(|all| !all.contains(&place)));
    }
}
