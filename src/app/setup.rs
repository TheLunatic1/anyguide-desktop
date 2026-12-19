//! What the settings, keys and backups screens look like.
//!
//! The keys screen follows the one of FreeLLMAPI (KeysPage.tsx and
//! provider-list.tsx; MIT licence, see THIRD-PARTY-NOTICES.md): every service
//! by name, the keys of a service in one card, and the reason under a key.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::ai::{self, Choice, Shelf};
use super::keyring::{Then, clock};
use super::look::{Colors, hsla};
use super::settings::{self, Adding, Models, Test, Tone};
use super::state::{Screen, sentence};
use super::view::{BODY, FOOT, SMALL, keys, mark, setting, strong};
use super::{App, settings::key_status};
use crate::config::Config;
use crate::keys::{Saved, now};
use crate::services::{Group, Key, KeyCheck, SERVICES, Service};

const LINE: f32 = BODY * 1.6;

impl App {
    pub(super) fn settings(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let mut rows: Vec<AnyElement> = Group::ALL
            .map(|group| self.service_row(group, c, cx))
            .into();

        let name = ai::name_of(&s.choice.config());
        let used = ai::name_of(&s.saved.ai);
        let title = match (s.in_use(), s.ready) {
            (true, true) => format!("{name} - AnyGuide uses this one"),
            (false, true) => format!("{name} - not used yet. AnyGuide uses {used} now."),
            (_, false) => s.choice.service.name.into(),
        };
        rows.push(
            div()
                .py(px(12.))
                .border_b_1()
                .border_color(hsla(c.line))
                .child(said("service", title, bold()))
                .child(said("about", s.choice.service.about, quiet(c)))
                .into_any_element(),
        );
        if s.choice.service.has_address() {
            let address = Input::new(&self.address)
                .aria_label("Server address")
                .line_height(px(LINE));
            rows.push(setting(c, "Server address", address.into_any_element()));
        }
        if s.takes_key() {
            rows.push(self.key_row(c, cx));
        }
        rows.push(self.model_row(c, cx));
        rows.push(self.test_row(c, cx));
        rows.push(self.backup_row(c, cx));
        if let Some(hotkey) = self.state.hotkey {
            let parts: Vec<&str> = hotkey.split(" + ").collect();
            rows.push(setting(c, "Shortcut", keys(c, &parts)));
        }

        rows.push(self.connect_row(c, cx));
        div()
            .flex()
            .flex_col()
            .child(self.head("Settings", Screen::Home, None, c, cx))
            .child(body(c).children(rows))
            .child(div().px(px(22.)).pt(px(8.)).pb(px(16.)).child(said(
                "privacy",
                s.privacy(),
                quiet(c),
            )))
            .into_any_element()
    }

    fn connect_row(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let about = "Let AI apps such as VS Code or Cursor use AnyGuide (MCP).";
        let row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(said("connect-about", about, quiet(c))),
            )
            .child(
                Button::new("connect")
                    .outline()
                    .label("Connect")
                    .accessibility_label("Connect AI apps")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Connect, cx))),
            );
        setting(c, "AI apps", row.into_any_element())
    }

    pub(super) fn settings_foot(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let place = s.choice.place();
        let is_backup = place.is_some_and(|place| s.saved.backups.contains(&place));
        let back_up = (!s.in_use() && s.ready).then(|| {
            Button::new("add-backup")
                .outline()
                .label(match is_backup {
                    true => "Update backup",
                    false => "Add as backup",
                })
                .on_click(cx.listener(|app, _, _, cx| app.back_up_with_this(cx)))
        });
        foot(c)
            .child(keys(c, &["Esc"]))
            .child("goes back without saving")
            .child(div().flex_1())
            .children(back_up)
            .child(
                Button::new("save")
                    .primary()
                    .label(if s.in_use() { "Save" } else { "Use this AI" })
                    .on_click(cx.listener(|app, _, _, cx| app.save(cx))),
            )
            .into_any_element()
    }

    /// The bar at the top, and under it what there is to say.
    fn head(
        &self,
        title: &'static str,
        back: Screen,
        button: Option<Button>,
        c: Colors,
        cx: &Context<Self>,
    ) -> Div {
        let bar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(60.))
            .pl(px(12.))
            .pr(px(22.))
            .child(
                Button::new("back")
                    .ghost()
                    .icon(Icon::new(IconName::ChevronLeft))
                    .accessibility_label("Back")
                    .on_click(cx.listener(move |app, _, _, cx| app.show(back, cx))),
            )
            .child(mark(20.))
            .child(strong(title).text_size(px(18.)))
            .child(div().flex_1())
            .children(button);
        let note = self.state.settings.note.as_ref().map(|note| {
            LiveRegion::new("note", note.clone())
                .mx(px(22.))
                .mb(px(10.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(hsla(c.pick))
        });
        div().child(bar).children(note)
    }

    /// The services of one group, all in sight.
    fn service_row(&self, group: Group, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let shelves = &self.state.keys.shelves;
        let services = SERVICES.iter().filter(|service| service.group == group);
        let buttons = services.map(|service| {
            let on = s.choice.service == service;
            let has_key = shelves.iter().any(|shelf| shelf.service == service);
            let mut label = service.name.to_string();
            label += if has_key { ", key saved" } else { "" };
            label += if on { ", chosen" } else { "" };
            Button::new(SharedString::from(format!("service-{}", service.id)))
                .outline()
                .small()
                .selected(on)
                .when(on, |b| b.primary())
                .when(has_key, |b| b.icon(Icon::new(IconName::Check)))
                .label(service.name)
                .accessibility_label(label)
                .on_click(cx.listener(move |app, _, _, cx| app.pick_service(service, cx)))
        });
        let buttons = wrap().children(buttons);
        setting(c, group.title(), buttons.into_any_element())
    }

    fn key_row(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let service = s.choice.service;
        if s.keys.is_empty() {
            let label = match service.key {
                Key::Maybe => "Key, if needed".into(),
                _ => format!("{} key", service.name),
            };
            let entry = self.key_entry(&label, service.key_page, false, c, cx);
            return setting(c, &label, entry);
        }
        let now = now();
        let shown = s.keys.iter().enumerate().take(3).map(|(i, key)| {
            let (tone, status) = key_status(&key.info, false, now, clock);
            let text = format!("{} {} - {status}", key.name(i), masked(key));
            // A key that only rests needs no explaining if there are others.
            let explain = tone == Tone::Bad || s.keys.len() == 1;
            let explain = explain && !key.info.reason.is_empty();
            let reason = explain.then(|| reason(key, tone, c));
            div()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(dot(tone, c))
                        .child(said(("key", i), text, div())),
                )
                .children(reason)
        });
        let more = s.keys.len().saturating_sub(3);
        let more = (more > 0).then(|| quiet(c).child(format!("and {more} more")));
        let entry = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().children(shown).children(more))
            .child(
                Button::new("manage-keys")
                    .outline()
                    .label("Manage keys")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Keys, cx))),
            );
        let label = if s.keys.len() == 1 { "Key" } else { "Keys" };
        setting(c, label, entry.into_any_element())
    }

    /// The field for a new key, with what came of it below.
    fn key_entry(
        &self,
        label: &str,
        page: &'static str,
        cancel: bool,
        c: Colors,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = &self.state.settings;
        let checking = matches!(s.adding, Adding::Checking);
        let get = (!page.is_empty()).then(|| {
            Button::new("get-key")
                .outline()
                .icon(Icon::new(IconName::ExternalLink))
                .label("Get a key")
                .tooltip("Opens the page in your browser")
                .on_click(cx.listener(move |app, _, _, cx| app.open_page(page, cx)))
        });
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.key)
                        .mask_toggle()
                        .aria_label(label.to_string())
                        .line_height(px(LINE)),
                ),
            )
            .child(
                Button::new("add-key")
                    .primary()
                    .label("Add key")
                    .disabled(checking || s.key.trim().is_empty())
                    .on_click(cx.listener(|app, _, _, cx| app.add_key(Then::Stay, cx))),
            )
            .children(get);
        let cancel = cancel.then(|| {
            Button::new("cancel-key")
                .ghost()
                .small()
                .label("Cancel")
                .on_click(cx.listener(|app, _, _, cx| app.cancel_key(cx)))
        });
        let (tone, words, keep) = match &s.adding {
            Adding::Typing => {
                let words =
                    "AnyGuide checks the key first. Windows keeps it, not AnyGuide's files.";
                (Tone::Plain, words.to_string(), false)
            }
            Adding::Checking => (Tone::Plain, "Checking the key...".into(), false),
            Adding::Stopped { why, keep } => (Tone::Bad, why.clone(), keep.is_some()),
        };
        let keep = keep.then(|| {
            Button::new("keep-key")
                .outline()
                .small()
                .label("Keep it anyway")
                .on_click(cx.listener(|app, _, _, cx| app.keep_anyway(cx)))
        });
        let under = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_1().min_w_0().child(
                    LiveRegion::new("key-result", words)
                        .text_size(px(SMALL))
                        .text_color(hsla(color(tone, c))),
                ),
            )
            .children(keep)
            .children(cancel);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(line)
            .child(under)
            .into_any_element()
    }

    fn model_row(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let (entry, swap): (AnyElement, _) = match &self.models {
            Some((_, list)) if s.picking() => (
                Select::new(list)
                    .placeholder("Choose a model")
                    .accessibility_label("Model")
                    .into_any_element(),
                Button::new("swap-model")
                    .ghost()
                    .label("Type a name")
                    .on_click(cx.listener(|app, _, _, cx| app.type_model(cx))),
            ),
            _ => (
                Input::new(&self.model)
                    .line_height(px(LINE))
                    .aria_label("Model")
                    .into_any_element(),
                Button::new("swap-model")
                    .ghost()
                    .label("Show list")
                    .on_click(cx.listener(|app, _, _, cx| app.find_models(cx))),
            ),
        };
        let model = &s.choice.model;
        let help = match &s.models {
            Models::Looking => Some("Looking for models...".to_string()),
            Models::Failed(why) => Some(why.clone()),
            Models::Unknown if s.missing().is_some() && s.choice.service.key == Key::Needed => {
                Some("The list of models can be shown once your key is added.".into())
            }
            Models::Found(list) if s.picking() && !model.0.is_empty() && !list.contains(model) => {
                Some(format!(
                    "{model} is not in the list now. Choose another model."
                ))
            }
            _ if !s.picking() && s.choice.may_choose() => {
                Some("Leave this empty to let AnyGuide choose.".into())
            }
            _ => None,
        };
        let entry = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().flex_1().min_w_0().child(entry))
                    .child(swap),
            )
            .children(help.map(|help| said("model-help", help, quiet(c))));
        setting(c, "Model", entry.into_any_element())
    }

    fn test_row(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let test = &self.state.settings.test;
        let (tone, words) = match test {
            Test::None => (
                Tone::Plain,
                "Sends one very short question, to see if everything works.",
            ),
            Test::Running => (Tone::Plain, "Waiting for an answer..."),
            Test::Worked(words) => (Tone::Good, words.as_str()),
            Test::Failed(why) => (Tone::Bad, why.as_str()),
        };
        let entry = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                Button::new("test")
                    .outline()
                    .label("Test")
                    .disabled(matches!(test, Test::Running))
                    .on_click(cx.listener(|app, _, _, cx| app.test_ai(cx))),
            )
            .child(
                div().flex_1().min_w_0().child(
                    LiveRegion::new("test-result", words.to_string())
                        .text_size(px(SMALL))
                        .text_color(hsla(color(tone, c))),
                ),
            );
        setting(c, "Try it", entry.into_any_element())
    }

    fn backup_row(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let names: Vec<String> = self
            .state
            .settings
            .saved
            .backups()
            .map(ai::name_of)
            .collect();
        let words = match names.is_empty() {
            true => "None. Another AI can take over if yours stops working.".into(),
            false => names.join(", then "),
        };
        let all_keys = Button::new("all-keys")
            .outline()
            .label("All keys")
            .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Keys, cx)));
        let entry = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(said("backups", words, quiet(c))),
            )
            .child(
                Button::new("change-backups")
                    .outline()
                    .label("Backups")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Backups, cx))),
            )
            .child(all_keys);
        setting(c, "Backup AIs", entry.into_any_element())
    }

    pub(super) fn keys_screen(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let page = &self.state.keys;
        let all = (!page.shelves.is_empty()).then(|| {
            Button::new("check-all")
                .outline()
                .icon(Icon::new(IconName::RefreshCw))
                .label("Check all")
                .disabled(!page.checking.is_empty())
                .on_click(cx.listener(|app, _, _, cx| app.check_all_keys(cx)))
        });
        let without: Vec<&'static Service> = SERVICES
            .iter()
            .filter(|s| s.takes_key() && page.shelves.iter().all(|shelf| shelf.service != *s))
            .collect();
        let online = SERVICES.iter().filter(|s| s.takes_key()).count();
        let count = format!(
            "{} of {online} services have a key. Choose another one to add a key for it:",
            online - without.len()
        );
        let chips = without.into_iter().map(|service| {
            Button::new(SharedString::from(format!("new-{}", service.id)))
                .outline()
                .small()
                .icon(Icon::new(IconName::Plus))
                .label(service.name)
                .accessibility_label(format!("Add a key for {}", service.name))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if service.group == Group::Other {
                        // Its address has to be typed first.
                        app.show(Screen::Settings, cx);
                        app.pick_service(service, cx);
                    } else {
                        app.start_key(Config::at(service), cx);
                    }
                }))
        });
        let new = page.adding_to.as_ref().filter(|config| {
            let place = config.place().ok();
            page.shelves
                .iter()
                .all(|s| Some(&s.place) != place.as_ref())
        });
        let new = new.map(|config| card(c).p(px(14.)).child(self.new_key(config, c, cx)));
        let shelves = page.shelves.iter().map(|shelf| self.shelf(shelf, c, cx));
        let shelves: Vec<AnyElement> = shelves.collect();
        div()
            .flex()
            .flex_col()
            .child(self.head("Keys", Screen::Settings, all, c, cx))
            .child(
                body(c)
                    .gap(px(14.))
                    .py(px(14.))
                    .child(said(
                        "about-keys",
                        "A key lets AnyGuide use your account at a service. If one key reaches \
                         its limit, the next one of the same service is used. Windows keeps your \
                         keys.",
                        quiet(c),
                    ))
                    .children(shelves)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(said("count", count, quiet(c)))
                            .child(wrap().children(chips)),
                    )
                    .children(new),
            )
            .into_any_element()
    }

    fn new_key(&self, config: &Config, c: Colors, cx: &Context<Self>) -> AnyElement {
        let service = crate::services::of(config);
        let label = format!("New {} key", ai::name_of(config));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(strong(label.clone()))
            .child(self.key_entry(&label, service.key_page, true, c, cx))
            .into_any_element()
    }

    /// One service with its keys.
    fn shelf(&self, shelf: &Shelf, c: Colors, cx: &Context<Self>) -> AnyElement {
        let page = &self.state.keys;
        let now = now();
        let on = shelf.keys.iter().any(|k| k.info.on);
        let counts = settings::summary(&shelf.keys, now);
        let counts = counts.into_iter().enumerate().map(|(i, (tone, words))| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(dot(tone, c))
                .child(said(
                    SharedString::from(format!("{}-sum-{i}", shelf.place)),
                    words,
                    quiet(c),
                ))
        });
        let (place, ids) = (shelf.place.clone(), ids(shelf));
        let name = &shelf.name;
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(
                Switch::new(SharedString::from(format!("{place}-all")))
                    .checked(on)
                    .accessibility_label(format!("Use {name} keys"))
                    .on_click(cx.listener(move |app, on: &bool, _, cx| {
                        for id in &ids {
                            app.switch_key(&place, *id, *on, cx);
                        }
                    })),
            )
            .child(said(
                SharedString::from(format!("{}-name", shelf.place)),
                name.clone(),
                bold().text_size(px(17.)),
            ))
            .children(counts);
        let free = shelf.service.check != KeyCheck::Never;
        let unchecked = (!free).then(|| {
            div().px(px(14.)).py(px(10.)).child(said(
                SharedString::from(format!("{}-unchecked", shelf.place)),
                settings::cannot_check(name),
                quiet(c),
            ))
        });
        let rows = shelf.keys.iter().enumerate();
        let rows: Vec<AnyElement> = rows
            .map(|(i, key)| self.key_line(shelf, i, key, c, cx))
            .collect();
        let adding = page.adding_to.as_ref().and_then(|a| a.place().ok());
        let last = div().px(px(14.)).py(px(10.));
        let last = if adding.as_ref() == Some(&shelf.place) {
            last.child(self.new_key(&shelf.config, c, cx))
        } else {
            let config = shelf.config.clone();
            let button = Button::new(SharedString::from(format!("{}-more", shelf.place)))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Plus))
                .label("Add another key")
                .accessibility_label(format!("Add another {name} key"))
                .on_click(cx.listener(move |app, _, _, cx| app.start_key(config.clone(), cx)));
            last.child(div().flex().child(button))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .child(card(c).children(unchecked).children(rows).child(last))
            .into_any_element()
    }

    fn key_line(
        &self,
        shelf: &Shelf,
        i: usize,
        key: &Saved,
        c: Colors,
        cx: &Context<Self>,
    ) -> AnyElement {
        let page = &self.state.keys;
        let (place, id) = (shelf.place.clone(), key.info.id);
        let checking = page.is_checking(&place, id);
        let (tone, status) = key_status(&key.info, checking, now(), clock);
        let name = key.name(i);
        let full = format!("{} {name}", shelf.name);
        let at = |what: &str| SharedString::from(format!("{place}-{id}-{what}"));
        let when = match key.info.checked {
            Some(then) if !checking => {
                format!("{status} - checked {}", settings::ago(then, now()))
            }
            _ => status,
        };

        let (p, info) = (place.clone(), &key.info);
        let switch = Switch::new(at("on"))
            .checked(info.on)
            .accessibility_label(format!("Use {full}"))
            .on_click(cx.listener(move |app, on: &bool, _, cx| app.switch_key(&p, id, *on, cx)));
        let which = (shelf.config.clone(), id);
        let check = (shelf.service.check != KeyCheck::Never).then(|| {
            Button::new(at("check"))
                .outline()
                .small()
                .label("Check now")
                .accessibility_label(format!("Check {full} now"))
                .disabled(checking)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.check_keys(vec![which.clone()], cx);
                }))
        });
        let p = place.clone();
        let change = Button::new(at("change"))
            .ghost()
            .small()
            .label("Change")
            .accessibility_label(format!("Change {full}"))
            .on_click(cx.listener(move |app, _, _, cx| app.open_key(&p, id, false, cx)));
        let p = place.clone();
        let remove = Button::new(at("remove"))
            .ghost()
            .small()
            .label("Remove")
            .accessibility_label(format!("Remove {full}"))
            .on_click(cx.listener(move |app, _, _, cx| app.open_key(&p, id, true, cx)));

        let words = div()
            .flex_1()
            .min_w_0()
            .child(said(at("name"), format!("{name} {}", masked(key)), bold()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(tone, c))
                    .child(
                        div().flex_1().min_w_0().child(
                            LiveRegion::new(at("status"), when)
                                .text_size(px(SMALL))
                                .text_color(hsla(color(tone, c))),
                        ),
                    ),
            );
        let line = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(switch)
            .child(words)
            .children(check)
            .child(change)
            .child(remove);
        let reason =
            (!info.reason.is_empty()).then(|| div().pl(px(48.)).child(reason(key, tone, c)));
        let open = page.is_open(&place, id).then(|| match page.removing {
            true => self.ask_to_remove(&full, cx),
            false => self.change_key_row(shelf, i, key, cx),
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(14.))
            .py(px(12.))
            .border_b_1()
            .border_color(hsla(c.line))
            .child(line)
            .children(reason)
            .children(open)
            .into_any_element()
    }

    fn ask_to_remove(&self, full: &str, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(said(
                "ask-remove",
                format!("Remove {full} from this PC?"),
                div(),
            )))
            .child(
                Button::new("yes-remove")
                    .danger()
                    .small()
                    .label("Yes, remove it")
                    .on_click(cx.listener(|app, _, _, cx| app.remove_key(cx))),
            )
            .child(
                Button::new("no-keep")
                    .outline()
                    .small()
                    .label("Keep it")
                    .on_click(cx.listener(|app, _, _, cx| app.close_key(cx))),
            )
            .into_any_element()
    }

    /// A new name, and its place among the keys of the same service.
    fn change_key_row(
        &self,
        shelf: &Shelf,
        i: usize,
        key: &Saved,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = key.info.id;
        let shift = |by: isize, label: &'static str, icon, off: bool| {
            let place = shelf.place.clone();
            Button::new(label)
                .outline()
                .icon(Icon::new(icon))
                .label(label)
                .disabled(off)
                .on_click(cx.listener(move |app, _, _, cx| app.move_key(&place, id, by, cx)))
        };
        let moves = (shelf.keys.len() > 1).then(|| {
            let last = i + 1 == shelf.keys.len();
            [
                shift(-1, "Use earlier", IconName::ArrowUp, i == 0),
                shift(1, "Use later", IconName::ArrowDown, last),
            ]
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_1().min_w(px(160.)).child(
                    Input::new(&self.label)
                        .aria_label("Name of this key")
                        .line_height(px(LINE)),
                ),
            )
            .children(moves.into_iter().flatten())
            .child(
                Button::new("save-name")
                    .primary()
                    .label("Save name")
                    .on_click(cx.listener(|app, _, _, cx| app.rename_key(cx))),
            )
            .child(
                Button::new("close-key")
                    .ghost()
                    .label("Close")
                    .on_click(cx.listener(|app, _, _, cx| app.close_key(cx))),
            )
            .into_any_element()
    }

    pub(super) fn backups_screen(&self, c: Colors, cx: &Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let name = ai::name_of(&s.saved.ai);
        let backups: Vec<&Config> = s.saved.backups().collect();
        let first = div()
            .px(px(14.))
            .py(px(12.))
            .border_b_1()
            .border_color(hsla(c.line))
            .child(said("first", format!("First: {name}"), bold()));
        let none = backups.is_empty().then(|| {
            div().px(px(14.)).py(px(12.)).child(said(
                "no-backups",
                "No backups. If this AI stops working, the task stops too.",
                quiet(c),
            ))
        });
        let rows = backups.iter().enumerate().map(|(i, config)| {
            let place = config.place().unwrap_or_default();
            let name = ai::name_of(config);
            let at = |what: &str| SharedString::from(format!("{place}-{what}"));
            let model = match config.model.as_str() {
                "" => "AnyGuide chooses the model".into(),
                model => format!("with {model}"),
            };
            let choice = Choice::new(config);
            let here = match (choice.is_on_this_pc(), choice.service.id) {
                (true, "ollama") => "on this PC",
                (true, _) => "on this PC, but it may pass text on",
                (false, _) => "online",
            };
            let (up, gone) = (place.clone(), place.clone());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(12.))
                .border_b_1()
                .border_color(hsla(c.line))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(said(at("backup"), format!("Then: {name}"), bold()))
                        .child(said(at("model"), format!("{model}, {here}"), quiet(c))),
                )
                .children((i > 0).then(|| {
                    Button::new(at("up"))
                        .outline()
                        .small()
                        .icon(Icon::new(IconName::ArrowUp))
                        .label("Use earlier")
                        .accessibility_label(format!("Use {name} earlier"))
                        .on_click(cx.listener(move |app, _, _, cx| app.raise_backup(&up, cx)))
                }))
                .child(
                    Button::new(at("gone"))
                        .ghost()
                        .small()
                        .label("Remove")
                        .accessibility_label(format!("Remove {name} from the backups"))
                        .on_click(cx.listener(move |app, _, _, cx| app.remove_backup(&gone, cx))),
                )
        });

        let candidates = self.backup_candidates();
        let add = match candidates.is_empty() {
            true => said(
                "no-more",
                "To add one, go back to Settings, choose a service and set it up.",
                quiet(c),
            ),
            false => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(said(
                    "add-about",
                    "Add a service that you have set up:",
                    quiet(c),
                ))
                .child(wrap().children(candidates.into_iter().map(|config| {
                    let name = ai::name_of(&config);
                    let place = config.place().unwrap_or_default();
                    Button::new(SharedString::from(format!("{place}-add")))
                        .outline()
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(name.clone())
                        .accessibility_label(format!("Add {name} as a backup"))
                        .on_click(
                            cx.listener(move |app, _, _, cx| app.add_backup(config.clone(), cx)),
                        )
                })))
                .into_any_element(),
        };

        let all = [&s.saved.ai].into_iter().chain(backups.iter().copied());
        let from_here = all
            .into_iter()
            .any(|config| Choice::new(config).is_on_this_pc());
        let leave = from_here.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    Switch::new("leave-pc")
                        .checked(s.saved.leave_pc)
                        .label("An online AI may take over from one on this PC")
                        .accessibility_label("An online AI may take over from one on this PC")
                        .on_click(cx.listener(|app, on: &bool, _, cx| app.allow_leaving(*on, cx))),
                )
                .child(said(
                    "leave-about",
                    "If this is on, what AnyGuide reads, such as the text in your windows, is \
                     sent to the next AI in this list when the AI on this PC cannot continue, \
                     even if that one is online or may pass it on. If it is off, that text stays \
                     on this PC, and the task stops if no other AI here can continue.",
                    quiet(c),
                ))
        });
        div()
            .flex()
            .flex_col()
            .child(self.head("Backup AIs", Screen::Settings, None, c, cx))
            .child(
                body(c)
                    .gap(px(14.))
                    .py(px(14.))
                    .child(said(
                        "about-backups",
                        "If the AI you use reaches a limit or stops working, the next one in this \
                         list continues the same task. The list of steps says when that happens. \
                         A backup gets what AnyGuide reads, and using it may cost money.",
                        quiet(c),
                    ))
                    .child(card(c).child(first).children(none).children(rows))
                    .child(add)
                    .children(leave),
            )
            .into_any_element()
    }

    /// Services that could become a backup without setting up anything first.
    fn backup_candidates(&self) -> Vec<Config> {
        let saved = &self.state.settings.saved;
        let shelves = &self.state.keys.shelves;
        let has_key = |config: &Config| {
            let place = config.place().ok();
            shelves.iter().any(|s| Some(&s.place) == place.as_ref())
        };
        let known = saved.known.iter();
        let known = known.filter(|c| Choice::new(c).service.key != Key::Needed || has_key(c));
        let used = |config: &Config| {
            let place = config.place().ok();
            place.is_none()
                || place == saved.ai.place().ok()
                || place.is_some_and(|place| saved.backups.contains(&place))
        };
        let mut found: Vec<Config> = Vec::new();
        for config in known.chain(shelves.iter().map(|s| &s.config)) {
            let place = config.place().ok();
            if !used(config) && found.iter().all(|f| f.place().ok() != place) {
                found.push(config.clone());
            }
        }
        found
    }
}

fn ids(shelf: &Shelf) -> Vec<u32> {
    shelf.keys.iter().map(|k| k.info.id).collect()
}

fn masked(key: &Saved) -> String {
    format!("\u{2022}\u{2022}\u{2022}\u{2022}{}", key.ending)
}

fn reason(key: &Saved, tone: Tone, c: Colors) -> AnyElement {
    let id = SharedString::from(format!("reason-{}-{}", key.info.id, key.ending));
    let words = sentence(&key.info.reason);
    said(
        id,
        words,
        div().text_size(px(SMALL)).text_color(hsla(color(tone, c))),
    )
}

fn color(tone: Tone, c: Colors) -> u32 {
    match tone {
        Tone::Good => c.good,
        Tone::Bad => c.bad,
        Tone::Wait => c.text,
        Tone::Plain => c.soft,
    }
}

/// Always next to words that say the same, for people who cannot tell the
/// colours apart.
fn dot(tone: Tone, c: Colors) -> Div {
    let fill = match tone {
        Tone::Wait => super::look::AMBER,
        _ => color(tone, c),
    };
    div().size(px(9.)).flex_none().rounded_full().bg(hsla(fill))
}

/// Text that screen readers and UI Automation can find.
fn said(
    id: impl Into<gpui_kit::ElementId>,
    text: impl Into<SharedString>,
    look: Div,
) -> AnyElement {
    let text = text.into();
    look.id(id)
        .role(Role::Label)
        .aria_value(text.clone())
        .child(text)
        .into_any_element()
}

fn bold() -> Div {
    div().font_weight(FontWeight::SEMIBOLD)
}

fn quiet(c: Colors) -> Div {
    div().text_size(px(SMALL)).text_color(hsla(c.soft))
}

fn wrap() -> Div {
    div().flex().flex_wrap().gap(px(6.))
}

fn card(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .border_1()
        .border_color(hsla(c.line))
}

fn body(c: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(22.))
        .py(px(6.))
        .border_t_1()
        .border_color(hsla(c.line))
}

fn foot(c: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(22.))
        .h(px(FOOT))
        .flex_none()
        .border_t_1()
        .border_color(hsla(c.line))
        .text_size(px(14.))
        .text_color(hsla(c.soft))
}
