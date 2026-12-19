//! What the buttons on the settings, keys and backups screens do. Anything
//! that asks a service happens on another thread, so the window never waits.

use gpui_kit::{AppContext as _, Context};

use super::ai::{self, Choice};
use super::settings::{Adding, Settings, Test};
use super::state::{Screen, sentence};
use super::{App, desktop};
use crate::brain;
use crate::config::Config;
use crate::keys::{self, Info, Verdict};
use crate::services::{self, Service};

/// What to do once a key was added.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Stay,
    Save,
    Test,
}

impl App {
    /// Reads the saved keys again, after any of them may have changed.
    pub(super) fn refresh_keys(&mut self) {
        let settings = &mut self.state.settings;
        settings.keys = ai::keys(&settings.choice);
        let saved = settings.saved.clone();
        let its_keys = ai::keys(&Choice::new(&saved.ai));
        settings.ready = Settings::new(saved, its_keys).ready;
        self.state.keys.shelves = ai::shelves(&settings.saved);
    }

    pub(super) fn open_page(&self, address: &'static str, cx: &mut Context<Self>) {
        if !address.is_empty() {
            cx.open_url(address);
        }
    }

    pub(super) fn pick_service(&mut self, service: &'static Service, cx: &mut Context<Self>) {
        self.state.settings.pick(service);
        self.refresh_keys();
        self.refill = true;
        self.find_models(cx);
        cx.notify();
    }

    /// The service that the key being typed is for.
    fn key_target(&self) -> Config {
        match (&self.state.keys.adding_to, self.state.screen) {
            (Some(config), Screen::Keys) => config.clone(),
            _ => self.state.settings.choice.config(),
        }
    }

    /// Checks the typed key first. Only a key that works, or cannot be judged,
    /// is saved without another question.
    pub(super) fn add_key(&mut self, then: Then, cx: &mut Context<Self>) {
        let config = self.key_target();
        let settings = &mut self.state.settings;
        cx.notify();
        if matches!(settings.adding, Adding::Checking) {
            return;
        }
        settings.note = None;
        let stopped = |why: &str| Adding::Stopped {
            why: sentence(why),
            keep: None,
        };
        if config.place().is_err() {
            settings.adding = stopped("type the server address first");
            return;
        }
        let key = match keys::clean(&settings.key) {
            Ok(key) => key,
            Err(error) => {
                settings.adding = stopped(&format!("{error:#}"));
                return;
            }
        };
        if ai::has_key(&config, &key) {
            settings.adding = stopped("this key is already in your list");
            return;
        }
        settings.adding = Adding::Checking;
        settings.attempt += 1;
        let attempt = settings.attempt;
        let (asked, checked) = (config.clone(), key.clone());
        let asking = cx
            .background_executor()
            .spawn(async move { brain::check_key(&asked, &checked) });
        cx.spawn(async move |this, cx| {
            let verdict = asking.await;
            let _ = this.update(cx, |app, cx| {
                // The person has moved on to something else.
                if app.state.settings.attempt != attempt {
                    return;
                }
                match verdict {
                    Verdict::Rejected(ref why) | Verdict::Unsure(ref why) => {
                        app.state.settings.adding = Adding::Stopped {
                            why: sentence(why),
                            keep: Some((key, verdict)),
                        };
                    }
                    _ => app.keep_key(&config, &key, verdict, then, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves the key although the check did not confirm it.
    pub(super) fn keep_anyway(&mut self, cx: &mut Context<Self>) {
        let config = self.key_target();
        let settings = &mut self.state.settings;
        let adding = std::mem::replace(&mut settings.adding, Adding::Typing);
        if let Adding::Stopped {
            keep: Some((key, verdict)),
            ..
        } = adding
        {
            self.keep_key(&config, &key, verdict, Then::Stay, cx);
        }
        cx.notify();
    }

    fn keep_key(
        &mut self,
        config: &Config,
        key: &str,
        verdict: Verdict,
        then: Then,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = ai::add_key(config, key, verdict) {
            self.state.settings.adding = Adding::Stopped {
                why: sentence(&error),
                keep: None,
            };
            return;
        }
        let known = self.state.settings.saved.is_known(config);
        if services::of(config).has_address() && !known {
            // The entry for the key does not hold the whole address.
            let config = config.clone();
            self.change_saved(cx, |saved| saved.remember(config));
        }
        self.state.settings.stop_adding();
        self.state.keys.adding_to = None;
        self.refill = true;
        self.refresh_keys();
        match then {
            Then::Stay if self.state.screen == Screen::Settings => self.find_models(cx),
            Then::Stay => {}
            Then::Save => self.save(cx),
            Then::Test => self.test_ai(cx),
        }
    }

    pub(super) fn cancel_key(&mut self, cx: &mut Context<Self>) {
        self.state.settings.stop_adding();
        self.state.keys.adding_to = None;
        self.refill = true;
        cx.notify();
    }

    /// Asks the AI shown one short question, with the settings as they are.
    pub(super) fn test_ai(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let settings = &mut self.state.settings;
        if matches!(settings.test, Test::Running) {
            return;
        }
        if settings.takes_key() && !settings.key.trim().is_empty() {
            return self.add_key(Then::Test, cx);
        }
        if let Some(missing) = settings.incomplete() {
            settings.test = Test::Failed(missing);
            return;
        }
        settings.test = Test::Running;
        let choice = settings.choice.clone();
        let asked = choice.config();
        let asking = cx
            .background_executor()
            .spawn(async move { ai::test(&choice) });
        cx.spawn(async move |this, cx| {
            let result = asking.await;
            let _ = this.update(cx, |app, cx| {
                // It says something about the keys as well.
                app.refresh_keys();
                let settings = &mut app.state.settings;
                let same = settings.choice.config() == asked;
                if same && matches!(settings.test, Test::Running) {
                    settings.test = match result {
                        Ok(words) => Test::Worked(words),
                        Err(why) => Test::Failed(sentence(&why)),
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let settings = &mut self.state.settings;
        settings.note = None;
        if settings.takes_key() && !settings.key.trim().is_empty() {
            return self.add_key(Then::Save, cx);
        }
        if let Some(missing) = settings.incomplete() {
            settings.note = Some(missing);
            return;
        }
        let mut saved = settings.saved.clone();
        saved.choose(settings.choice.config());
        if let Err(error) = ai::save(&saved) {
            settings.note = Some(sentence(&error));
            return;
        }
        settings.saved = saved;
        settings.ready = true;
        self.show(Screen::Home, cx);
    }

    /// Makes the AI shown on the settings screen a backup.
    pub(super) fn back_up_with_this(&mut self, cx: &mut Context<Self>) {
        let settings = &mut self.state.settings;
        if let Some(missing) = settings.incomplete() {
            settings.note = Some(missing);
        } else {
            let config = settings.choice.config();
            self.add_backup(config, cx);
        }
        cx.notify();
    }

    pub(super) fn add_backup(&mut self, config: Config, cx: &mut Context<Self>) {
        let Ok(place) = config.place() else { return };
        let name = ai::name_of(&config);
        if Choice::new(&config).model.0.is_empty() && !Choice::new(&config).may_choose() {
            let service = services::of(&config);
            self.show(Screen::Settings, cx);
            self.pick_service(service, cx);
            self.state.settings.note = Some(format!(
                "Choose a model for {name}, then press \"Add as backup\"."
            ));
            return;
        }
        self.change_saved(cx, |saved| {
            saved.remember(config);
            if !saved.backups.contains(&place) {
                saved.backups.push(place);
            }
        });
        if self.state.settings.note.is_none() && self.state.screen == Screen::Settings {
            self.state.settings.note = Some(format!(
                "{name} is now a backup. The order is under \"Backup AIs\"."
            ));
        }
    }

    pub(super) fn remove_backup(&mut self, place: &str, cx: &mut Context<Self>) {
        self.change_saved(cx, |saved| saved.backups.retain(|p| p != place));
    }

    /// Moves a backup up, past the one shown before it.
    pub(super) fn raise_backup(&mut self, place: &str, cx: &mut Context<Self>) {
        self.change_saved(cx, |saved| {
            let shown: Vec<String> = saved.backups().filter_map(|c| c.place().ok()).collect();
            let at = shown.iter().position(|p| p == place);
            let Some(before) = at.and_then(|at| at.checked_sub(1)) else {
                return;
            };
            let find = |p: &str| saved.backups.iter().position(|b| b == p);
            if let (Some(a), Some(b)) = (find(place), find(&shown[before])) {
                saved.backups.swap(a, b);
            }
        });
    }

    pub(super) fn allow_leaving(&mut self, allowed: bool, cx: &mut Context<Self>) {
        self.change_saved(cx, |saved| saved.leave_pc = allowed);
    }

    /// Changes the settings file at once. What is on screen changes only if
    /// the file could be written.
    fn change_saved(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut crate::config::Settings),
    ) {
        let settings = &mut self.state.settings;
        let mut saved = settings.saved.clone();
        change(&mut saved);
        match ai::save(&saved) {
            Ok(()) => {
                settings.saved = saved;
                settings.note = None;
            }
            Err(error) => settings.note = Some(sentence(&error)),
        }
        cx.notify();
    }

    /// Opens the field for a new key, on the keys screen.
    pub(super) fn start_key(&mut self, config: Config, cx: &mut Context<Self>) {
        self.state.settings.stop_adding();
        self.state.settings.note = None;
        self.state.keys.open = None;
        self.state.keys.adding_to = Some(config);
        self.refill = true;
        self.focus_key = true;
        cx.notify();
    }

    /// Opens one key to change it, or to ask whether to remove it.
    pub(super) fn open_key(
        &mut self,
        place: &str,
        id: u32,
        removing: bool,
        cx: &mut Context<Self>,
    ) {
        let page = &mut self.state.keys;
        let keys = page.shelves.iter().find(|s| s.place == place);
        let key = keys.and_then(|s| s.keys.iter().find(|k| k.info.id == id));
        page.label = key.map(|k| k.info.label.clone()).unwrap_or_default();
        page.open = Some((place.into(), id));
        page.removing = removing;
        self.refill = true;
        cx.notify();
    }

    pub(super) fn close_key(&mut self, cx: &mut Context<Self>) {
        self.state.keys.open = None;
        cx.notify();
    }

    pub(super) fn rename_key(&mut self, cx: &mut Context<Self>) {
        if let Some((place, id)) = self.state.keys.open.take() {
            let label: String = self.state.keys.label.trim().chars().take(40).collect();
            self.change_key(&place, id, |info| info.label = label, cx);
        }
    }

    pub(super) fn switch_key(&mut self, place: &str, id: u32, on: bool, cx: &mut Context<Self>) {
        self.change_key(place, id, |info| info.switch(on), cx);
    }

    fn change_key(
        &mut self,
        place: &str,
        id: u32,
        change: impl FnOnce(&mut Info),
        cx: &mut Context<Self>,
    ) {
        self.tell(keys::update(place, id, change), cx);
    }

    pub(super) fn move_key(&mut self, place: &str, id: u32, by: isize, cx: &mut Context<Self>) {
        self.tell(keys::shift(place, id, by), cx);
    }

    pub(super) fn remove_key(&mut self, cx: &mut Context<Self>) {
        if let Some((place, id)) = self.state.keys.open.take() {
            let removed = keys::remove(&place, id);
            let worked = removed.is_ok();
            self.tell(removed, cx);
            if worked {
                let note = "The key was removed from this PC. It still works elsewhere until you \
                            delete it on the service's own page.";
                self.state.settings.note = Some(note.into());
            }
        }
    }

    fn tell(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.state.settings.note = result.err().map(|e| sentence(&format!("{e:#}")));
        self.refresh_keys();
        cx.notify();
    }

    /// Checks keys one after the other, so that no service is asked a lot at
    /// once.
    pub(super) fn check_keys(&mut self, which: Vec<(Config, u32)>, cx: &mut Context<Self>) {
        let placed = which.into_iter().filter_map(|(config, id)| {
            let place = config.place().ok()?;
            Some((config, (place, id)))
        });
        let placed: Vec<_> = placed.collect();
        let waiting = placed.iter().map(|(_, key)| key.clone());
        self.state.keys.checking.extend(waiting);
        cx.notify();
        cx.spawn(async move |this, cx| {
            for (config, key) in placed {
                let (asked, id) = (config.clone(), key.1);
                let asking = cx.background_spawn(async move { brain::check_saved_key(&asked, id) });
                let result = asking.await;
                let done = this.update(cx, |app, cx| {
                    app.state.keys.checking.retain(|k| *k != key);
                    app.refresh_keys();
                    let name = ai::name_of(&config);
                    match result {
                        Ok(true) => {
                            app.state.settings.note = Some(format!(
                                "{name} did not accept one of your keys three times in a row, so \
                                 AnyGuide switched that key off."
                            ));
                        }
                        Ok(false) => {}
                        Err(e) => app.state.settings.note = Some(sentence(&format!("{e:#}"))),
                    }
                    cx.notify();
                });
                if done.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn check_stale_keys(&mut self, cx: &mut Context<Self>) {
        let stale = self.state.keys.stale(keys::now());
        self.check_keys(stale, cx);
    }

    pub(super) fn check_all_keys(&mut self, cx: &mut Context<Self>) {
        self.state.settings.note = None;
        let all = self.state.keys.to_check(|key| key.info.on);
        self.check_keys(all, cx);
    }
}

/// A time as the person's clock shows it, with the date if it is not today.
pub fn clock(time: u64) -> String {
    desktop::local_time(time, keys::now())
}
