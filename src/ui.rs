//! Reads windows and their controls through Windows UI Automation.
//! Changing anything in another app goes through the rules in `act`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use uiautomation::patterns::{UIScrollPattern, UITextPattern};
use uiautomation::types::{Rect, ScrollAmount, TreeScope, UIProperty};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::HWND;

use crate::act::{self, Action, Direction, Mode, Stop, Way};
use crate::input::{self, Focus, Keys, Mouse};
use crate::overlay::{self, Area, Outcome};
use crate::spots::{self, Spot};
use crate::store::{self, App};
use crate::{search, system};

/// Controls a person can act on. Everything else is layout or content.
const USEFUL: &[&str] = &[
    "Button",
    "CheckBox",
    "ComboBox",
    "DataItem",
    "Edit",
    "Hyperlink",
    "ListItem",
    "MenuItem",
    "RadioButton",
    "Slider",
    "Spinner",
    "SplitButton",
    "TabItem",
    "TreeItem",
];

/// The kind of text that was read from a picture. Real controls of this kind
/// are never listed.
pub const TEXT: &str = "Text";

/// With fewer controls of its own than this, an app probably draws its own.
const FEW_CONTROLS: usize = 3;

/// Parts of a window that show someone's own content: pages, files, messages.
const CONTENT: &[&str] = &[
    "DataGrid",
    "DataItem",
    "Document",
    "List",
    "ListItem",
    "StatusBar",
    "TabItem",
    "Table",
    "Tree",
    "TreeItem",
];

const PROPERTIES: &[UIProperty] = &[
    UIProperty::Name,
    UIProperty::ControlType,
    UIProperty::AutomationId,
    UIProperty::AcceleratorKey,
    UIProperty::AccessKey,
    UIProperty::HelpText,
    UIProperty::IsEnabled,
    UIProperty::IsOffscreen,
    UIProperty::BoundingRectangle,
];

pub struct Window {
    pub title: String,
    pub exe: String,
    pub path: String,
    element: UIElement,
}

impl Window {
    /// Tells apart windows with the same title. Accepted wherever a window is
    /// asked for.
    pub fn id(&self) -> String {
        self.handle()
            .map_or(String::new(), |h| format!("#{:x}", h.0 as usize))
    }

    pub fn handle(&self) -> Result<HWND> {
        let handle = self.element.get_native_window_handle();
        Ok(handle.context("the window was closed")?.into())
    }

    /// Where the whole window is now.
    fn area(&self) -> Option<Area> {
        visible_area(&self.element.get_bounding_rectangle().ok()?)
    }

    pub fn app(&self) -> App {
        App {
            exe: self.exe.clone(),
            version: system::file_version(&self.path).unwrap_or_else(|| "unknown".into()),
            language: system::user_language(),
        }
    }
}

/// How well a window answers a query, by its title or program name.
fn score_window(query: &str, title: &str, exe: &str) -> u32 {
    if query == title || query.eq_ignore_ascii_case(exe) {
        return 100;
    }
    let program = exe.trim_end_matches(".exe");
    search::score(query, title).max(search::score(query, program))
}

/// Whether a window may be the one that is meant, next to the best match. Only
/// an exact name settles it. How long the rest of a title is says nothing: for
/// "my-notes", "Edit my notes" is not better than "my-notes - File Explorer".
fn as_likely(score: u32, best: u32) -> bool {
    score == best || (best < 100 && best > search::CONFIDENT && score > search::CONFIDENT)
}

#[derive(Serialize, Clone, Debug)]
pub struct Control {
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub automation_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    pub enabled: bool,
}

impl Control {
    /// The name, or the next best thing for controls that have none.
    pub fn label(&self) -> &str {
        [&self.name, &self.help, &self.automation_id]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("", |s| s.as_str())
    }

    fn score(&self, query: &str) -> u32 {
        search::score(query, &self.name)
            .max(search::score(query, &self.help).saturating_sub(5))
            .max(search::score(query, &self.automation_id).saturating_sub(10))
    }
}

pub struct Found {
    pub control: Control,
    /// The nearest named thing around it, to tell apart controls that share a
    /// name. Empty if only the window itself has a name.
    pub group: String,
    /// Inside a page, list or other part that shows someone's own content.
    in_content: bool,
    /// Minimize, close and so on, which every window has.
    in_title_bar: bool,
    /// Its place among the controls of the window.
    place: usize,
    source: Source,
}

enum Source {
    Control(UIElement),
    Picture(Spot),
}

/// Whether reading may change what is on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    /// Brings the window to the front if it cannot be read otherwise.
    IfNeeded,
    /// Only looks. A minimized window then has nothing to read.
    Never,
}

/// What is in a window, with a note when a picture had to be read.
pub struct Contents {
    pub found: Vec<Found>,
    pub note: Option<String>,
}

impl Found {
    /// Where it is now, or nothing if it can no longer be seen.
    fn area(&self) -> Option<Area> {
        match &self.source {
            Source::Control(element) if element.is_offscreen().ok()? => None,
            Source::Control(element) => visible_area(&element.get_bounding_rectangle().ok()?),
            Source::Picture(spot) => spot.area(),
        }
    }

    /// Identifies this control for as long as it stays on screen.
    pub fn id(&self) -> String {
        let element = match &self.source {
            Source::Control(element) => element,
            Source::Picture(spot) => return spot.id(),
        };
        let parts = element.get_runtime_id().unwrap_or_default();
        if parts.is_empty() {
            return spare_id(self.place, &self.control);
        }
        let parts: Vec<String> = parts.iter().map(i32::to_string).collect();
        parts.join(".")
    }
}

impl From<Spot> for Found {
    fn from(spot: Spot) -> Self {
        Self {
            control: Control {
                kind: TEXT.into(),
                name: spot.text().into(),
                automation_id: String::new(),
                shortcut: String::new(),
                help: String::new(),
                enabled: true,
            },
            group: String::new(),
            in_content: true,
            in_title_bar: false,
            place: 0,
            source: Source::Picture(spot),
        }
    }
}

/// For controls that Windows gives no id, such as rows in older lists. It stops
/// matching when anything moves, rather than pointing at another control.
fn spare_id(place: usize, control: &Control) -> String {
    let mut hash = DefaultHasher::new();
    (&control.kind, &control.name, &control.automation_id).hash(&mut hash);
    format!("{place}-{:x}", hash.finish())
}

/// What a control is inside of.
#[derive(Clone, Default)]
struct Around {
    group: String,
    in_content: bool,
    in_title_bar: bool,
}

pub struct Ui {
    automation: UIAutomation,
}

impl Ui {
    pub fn new() -> Result<Self> {
        let automation = UIAutomation::new().context("UI Automation is not available")?;
        Ok(Self { automation })
    }

    /// Open windows with a title, topmost first.
    pub fn windows(&self) -> Result<Vec<Window>> {
        let root = self.automation.get_root_element()?;
        let any = self.automation.create_true_condition()?;
        let all = root
            .find_all(TreeScope::Children, &any)
            .context("the open windows could not be listed")?;
        Ok(all.into_iter().filter_map(describe_window).collect())
    }

    /// Finds a window by its id, part of its title, or its program name.
    pub fn find_window(&self, query: &str) -> Result<Window> {
        let mut windows = self.windows()?;
        if query.starts_with('#')
            && let Some(index) = windows.iter().position(|w| w.id() == query)
        {
            return Ok(windows.remove(index));
        }
        let score = |w: &Window| score_window(query, &w.title, &w.exe);
        let best = windows.iter().map(score).max().unwrap_or(0);
        if best < search::CONFIDENT {
            bail!("no open window matches \"{query}\"");
        }
        windows.retain(|w| as_likely(score(w), best));
        // Using the wrong one is worse than asking.
        if windows.len() > 1 {
            let list: Vec<String> = windows
                .iter()
                .map(|w| format!("\"{}\" ({}, id {})", w.title, w.exe, w.id()))
                .collect();
            let list = list.join(", ");
            bail!("several windows match \"{query}\", use the id of one: {list}");
        }
        Ok(windows.remove(0))
    }

    /// Waits until a control matching the name appears and returns the matches.
    /// The window may not be open yet either.
    pub fn wait_for(
        &self,
        window: &str,
        target: &str,
        timeout: Duration,
        stop: &mut Stop,
    ) -> Result<Vec<Found>> {
        let mut problem = None;
        let found = wait_until(timeout, stop, || {
            let look = || {
                let mut found = rank(self.scan(&self.find_window(window)?)?, target);
                found.retain(|f| f.control.score(target) >= search::CONFIDENT);
                if found.is_empty() {
                    bail!("nothing in that window matches \"{target}\"");
                }
                Ok(found)
            };
            look().map_err(|e| problem = Some(e)).ok()
        });
        if let Some(found) = found {
            return Ok(found);
        }
        stop.check()?;
        // Too slow and too intrusive to repeat, so only one look at the end.
        if let Ok(window) = self.find_window(window)
            && let Ok(contents) = self.read(&window, Some(target), Show::Never)
        {
            let mut found = rank(contents.found, target);
            found.retain(|f| f.control.score(target) >= search::CONFIDENT);
            if !found.is_empty() {
                return Ok(found);
            }
        }
        match problem {
            Some(e) => bail!("timed out: {e}"),
            None => bail!("timed out"),
        }
    }

    /// What is in the window now. A picture is read only if the app says almost
    /// nothing, or nothing that answers the query.
    pub fn read(&self, window: &Window, query: Option<&str>, show: Show) -> Result<Contents> {
        let mut found = self.scan_shown(window, show)?;
        let answered = query.is_none_or(|q| {
            let mut scores = found.iter().map(|f| f.control.score(q));
            scores.any(|score| score >= search::CONFIDENT)
        });
        if answered && !is_nearly_empty(&found) {
            return Ok(Contents { found, note: None });
        }
        let note = match self.read_picture(window, show) {
            Ok(text) => {
                found.extend(text.spots.into_iter().map(Found::from));
                text.note
            }
            // The real controls are still worth having.
            Err(e) => format!("The text in this window could not be read: {e:#}"),
        };
        let note = Some(note);
        Ok(Contents { found, note })
    }

    /// A minimized window lists nothing, so this may open it and look again.
    fn scan_shown(&self, window: &Window, show: Show) -> Result<Vec<Found>> {
        let found = self.scan(window)?;
        if show == Show::Never || !is_nearly_empty(&found) {
            return Ok(found);
        }
        input::bring_to_front(input::active_part(window.handle()?));
        self.scan(window)
    }

    /// A picture shows a window even behind others, but not a minimized one.
    fn read_picture(&self, window: &Window, show: Show) -> Result<spots::Reading> {
        let part = input::active_part(window.handle()?);
        if show == Show::IfNeeded {
            input::bring_to_front(part);
        }
        spots::read(part)
    }

    /// Every visible, usable control in the window.
    pub fn scan(&self, window: &Window) -> Result<Vec<Found>> {
        // One call that fetches everything is far faster than asking per control.
        let cache = self.automation.create_cache_request()?;
        for property in PROPERTIES {
            cache.add_property(*property)?;
        }
        cache.set_tree_scope(TreeScope::Subtree)?;
        cache.set_tree_filter(self.automation.get_control_view_condition()?)?;
        let root = window.element.build_updated_cache(&cache);
        let root = root.context("the window did not answer")?;

        let mut found = Vec::new();
        let mut waiting: Vec<_> = children(&root).map(|c| (c, Around::default())).collect();
        while let Some((element, around)) = waiting.pop() {
            let name = element.get_cached_name().unwrap_or_default();
            let kind = cached_kind(&element);
            let mut inside = around.clone();
            if !name.trim().is_empty() && name != window.title {
                inside.group = name;
            }
            inside.in_content |= CONTENT.contains(&kind.as_str());
            inside.in_title_bar |= kind == "TitleBar";
            waiting.extend(children(&element).map(|c| (c, inside.clone())));
            let place = found.len();
            found.extend(describe_control(element, kind, around, place));
        }
        Ok(found)
    }

    /// Glows around one control and waits for the person to click it.
    pub fn show(
        &self,
        window: &Window,
        target: &str,
        id: Option<&str>,
        say: &str,
        timeout: Duration,
        stop: &Stop,
    ) -> Result<Outcome> {
        let found = self.pick(window, target, id)?;
        // Best effort. The glow is still right if the window stays behind.
        input::bring_to_front(input::active_part(window.handle()?));
        overlay::glow(say, timeout, stop, || found.area())
    }

    /// Acts on one control, if the rules and the person allow it.
    /// `stopped` stays set after Esc, so the next action must be approved.
    pub fn act(
        &self,
        window: &Window,
        target: &str,
        id: Option<&str>,
        action: Action,
        mode: Mode,
        stop: &mut Stop,
    ) -> Result<String> {
        act::check_mode(mode)?;
        let inside = match (action, id) {
            (Action::Scroll(..), None) => self.pick_inside(window, target)?,
            _ => None,
        };
        let found = match inside {
            Some(found) => found,
            None => self.pick(window, target, id)?,
        };
        let label = found.control.label();
        act::check_target(&found.control, action)?;
        let way = match &found.source {
            Source::Control(element) => act::way_to_press(element, &found.control),
            Source::Picture(_) => Way::Mouse,
        };
        let replaces = || match &found.source {
            Source::Control(element) => {
                matches!(action, Action::Type(_)) && act::holds_text(element)
            }
            Source::Picture(_) => false,
        };
        let replacing = replaces();
        let needs_approval = replacing || act::needs_approval(mode, &found.control, action, way);
        stop.permit(needs_approval, || {
            act::approve(&window.title, &found.control, action)
        })?;
        // The window may have changed while the question was open.
        if let Source::Control(element) = &found.source
            && element.get_name().unwrap_or_default() != found.control.name
        {
            bail!("the control changed before it could be used; read the window again");
        }
        let handle = input::active_part(window.handle()?);
        input::bring_to_front(handle);
        let goes_on = announce(&action.describe(label), stop, || found.area())?;
        // Only a press is done by the person's own click. Clicking a field does
        // not type into it.
        if !goes_on && action == Action::Press {
            return Ok(format!("the person clicked \"{label}\" themselves"));
        }
        match &found.source {
            Source::Picture(spot) => spot.mouse(mouse_for(action)?, || {
                if overlay::esc_pressed() {
                    return Err(stop.stopped());
                }
                stop.check()
            })?,
            Source::Control(element) => {
                if let Action::Scroll(direction, pages) = action {
                    let area = self.scrollable_around(element, direction);
                    stop.check()?;
                    return scroll(handle, area, element, direction, pages);
                }
                // Something may have been written there during the warning.
                if !replacing && replaces() {
                    bail!("someone just wrote in that field; read the window again");
                }
                act::perform(handle, element, action, way, stop)?;
            }
        }
        Ok(format!(
            "done: used \"{label}\". Read the window again to check the result"
        ))
    }

    /// Scrolls the largest scrollable part of a window.
    pub fn scroll_window(
        &self,
        window: &Window,
        direction: Direction,
        pages: u32,
        mode: Mode,
        stop: &mut Stop,
    ) -> Result<String> {
        act::check_mode(mode)?;
        let what = Action::Scroll(direction, pages).describe(&window.title);
        stop.permit(mode != Mode::Do, || {
            act::ask(&format!("AnyGuide wants to {what}"))
        })?;
        let handle = input::active_part(window.handle()?);
        input::bring_to_front(handle);
        if !announce(&what, stop, || window.area())? {
            bail!("the person is using that window, so nothing was scrolled; read it again");
        }
        let area = self.largest_scrollable(window, direction);
        stop.check()?;
        scroll(handle, area, &window.element, direction, pages)
    }

    /// Presses a key or shortcut in a window, which must be in front.
    pub fn press_keys(
        &self,
        window: &Window,
        keys: &Keys,
        mode: Mode,
        stop: &mut Stop,
    ) -> Result<String> {
        act::check_mode(mode)?;
        // Decided before asking, so that a dialog that pops up afterwards does
        // not get keys that were allowed for something else.
        let handle = input::active_part(window.handle()?);
        let what = format!(
            "press the keys {keys} in \"{}\"",
            system::window_title(handle)
        );
        // What a key does depends on where the cursor is, and that is only
        // known for the window in front.
        let harmless = |ui: &Self| {
            let focus = input::bring_to_front(handle).then(|| ui.focus()).flatten();
            keys.harmless_in(&window.exe, focus.as_ref())
        };
        let needs_approval = mode != Mode::Do || !harmless(self);
        stop.permit(needs_approval, || {
            act::ask(&format!("AnyGuide wants to {what}"))
        })?;
        if !input::bring_to_front(handle) {
            bail!("that window could not be brought to the front; ask the person to click on it");
        }
        if !announce(&what, stop, || window.area())? {
            bail!("the person is using that window, so no keys were sent; read it again");
        }
        if !keys.safe_in_password_field() && self.in_password_field() {
            bail!("the cursor may be in a password field; ask the person to press {keys}");
        }
        // The cursor may have moved during the warning.
        if !needs_approval && !harmless(self) {
            bail!(
                "the cursor moved to another control, so no keys were sent; read the window again"
            );
        }
        stop.check()?;
        input::press_keys(handle, keys)?;
        Ok(format!(
            "done: pressed {keys}. Read the window again to check the result"
        ))
    }

    /// The control that has the cursor, if the app says.
    fn focus(&self) -> Option<Focus> {
        let element = self.automation.get_focused_element().ok()?;
        let kind = |e: &UIElement| e.get_control_type().map(|k| format!("{k:?}"));
        let walker = self.automation.get_control_view_walker().ok()?;
        let parent = walker.get_parent(&element).and_then(|p| kind(&p));
        let selection = element
            .get_pattern::<UITextPattern>()
            .and_then(|p| p.get_selection());
        let has_selected_text = selection.is_ok_and(|ranges| {
            let mut texts = ranges.iter().map(|range| range.get_text(1));
            texts.any(|text| text.is_ok_and(|t| !t.is_empty()))
        });
        Some(Focus {
            kind: kind(&element).ok()?,
            // Without a parent it cannot be part of a combo box.
            parent: parent.unwrap_or_default(),
            has_selected_text,
        })
    }

    /// Also true when the app does not say.
    pub fn in_password_field(&self) -> bool {
        let focused = self.automation.get_focused_element();
        focused.and_then(|e| e.is_password()).unwrap_or(true)
    }

    /// The control itself, or the nearest list or page around it.
    fn scrollable_around(&self, element: &UIElement, way: Direction) -> Option<UIScrollPattern> {
        let walker = self.automation.get_control_view_walker().ok()?;
        let around = std::iter::successors(Some(element.clone()), |e| walker.get_parent(e).ok());
        around.take(20).find_map(|e| scrollable(&e, way))
    }

    fn largest_scrollable(&self, window: &Window, way: Direction) -> Option<UIScrollPattern> {
        let property = UIProperty::IsScrollPatternAvailable;
        let can_scroll = self
            .automation
            .create_property_condition(property, Variant::from(true), None)
            .ok()?;
        let all = window
            .element
            .find_all(TreeScope::Subtree, &can_scroll)
            .ok()?;
        all.iter()
            .filter(|e| !e.is_offscreen().unwrap_or(true))
            .filter_map(|e| {
                let a = visible_area(&e.get_bounding_rectangle().ok()?)?;
                let size = i64::from(a.right - a.left) * i64::from(a.bottom - a.top);
                Some((size, scrollable(e, way)?))
            })
            .max_by_key(|(size, _)| *size)
            .map(|(_, pattern)| pattern)
    }

    /// Something inside the list or pane with this name. `read_window` names
    /// those only as the group of what they hold. Nothing if a control has the
    /// name itself.
    fn pick_inside(&self, window: &Window, target: &str) -> Result<Option<Found>> {
        let mut found = self.scan_shown(window, Show::IfNeeded)?;
        let named = |f: &Found| f.control.score(target) >= search::CONFIDENT;
        if found.iter().any(named) {
            return Ok(None);
        }
        let place = found.iter().position(|f| {
            f.area().is_some() && search::score(target, &f.group) >= search::CONFIDENT
        });
        Ok(place.map(|place| found.swap_remove(place)))
    }

    fn pick(&self, window: &Window, target: &str, id: Option<&str>) -> Result<Found> {
        if id.is_some_and(spots::is_spot_id) {
            let spots = self.read_picture(window, Show::IfNeeded)?.spots;
            return choose(spots.into_iter().map(Found::from).collect(), target, id);
        }
        let found = self.scan_shown(window, Show::IfNeeded)?;
        let known = found
            .iter()
            .any(|f| f.control.score(target) >= search::CONFIDENT);
        if known || id.is_some() {
            return choose(found, target, id);
        }
        let text = self.read_picture(window, Show::IfNeeded);
        let text =
            text.with_context(|| format!("no control in this window matches \"{target}\""))?;
        if text.spots.is_empty() {
            bail!("no control matches \"{target}\". {}", text.note);
        }
        choose(
            text.spots.into_iter().map(Found::from).collect(),
            target,
            None,
        )
    }
}

/// The one thing that is meant, or an error that lists the choices.
fn choose(mut found: Vec<Found>, target: &str, id: Option<&str>) -> Result<Found> {
    if let Some(id) = id {
        found.retain(|f| f.id() == id);
        // Lists reuse ids for other rows when they scroll.
        found.retain(|f| f.control.score(target) >= search::CONFIDENT);
        if found.len() != 1 {
            bail!("\"{target}\" with that id is no longer on screen; read the window again");
        }
        return Ok(found.remove(0));
    }
    let scores = found.iter().map(|f| f.control.score(target));
    let best = scores.max().unwrap_or(0);
    if best < search::CONFIDENT {
        bail!("nothing in this window matches \"{target}\"");
    }
    found.retain(|f| f.control.score(target) == best);
    // Pointing at the wrong one is worse than asking.
    if found.len() > 1 {
        let list: Vec<String> = found
            .iter()
            .map(|f| {
                let (kind, label) = (&f.control.kind, f.control.label());
                let place = match f.group.as_str() {
                    "" => String::new(),
                    group => format!(" in \"{group}\""),
                };
                format!("{kind} \"{label}\"{place} (id {})", f.id())
            })
            .collect();
        bail!("several controls match \"{target}\": {}", list.join(", "));
    }
    Ok(found.remove(0))
}

fn is_nearly_empty(found: &[Found]) -> bool {
    found.iter().filter(|f| !f.in_title_bar).count() < FEW_CONTROLS
}

/// The controls that belong to the app rather than to the person using it.
pub fn for_map(window: &Window, found: &[Found]) -> Vec<Control> {
    found
        .iter()
        .filter(|f| !f.in_content && !store::shares_title(&f.control, &window.title))
        .map(|f| f.control.clone())
        .collect()
}

/// Asks again and again until there is an answer, time is up or the person
/// stops it.
fn wait_until<T>(
    timeout: Duration,
    stop: &Stop,
    mut check: impl FnMut() -> Option<T>,
) -> Option<T> {
    let started = Instant::now();
    loop {
        let asked = Instant::now();
        if let Some(answer) = check() {
            return Some(answer);
        }
        // Rest at least as long as the check took, to go easy on slow apps.
        let rest = asked.elapsed().max(Duration::from_millis(200));
        if started.elapsed() + rest >= timeout {
            return None;
        }
        let resting = Instant::now();
        while resting.elapsed() < rest {
            if stop.requested() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Shows what is about to happen, so that it can be stopped. Returns false if
/// the person clicked there themselves.
fn announce(what: &str, stop: &mut Stop, locate: impl FnMut() -> Option<Area>) -> Result<bool> {
    let notice = format!("AnyGuide will {what}. Press Esc to stop.");
    stop.warn(|stop| overlay::glow(&notice, act::WARNING_TIME, stop, locate))
}

fn scrollable(element: &UIElement, direction: Direction) -> Option<UIScrollPattern> {
    let pattern = element.get_pattern::<UIScrollPattern>().ok()?;
    let moves = match direction {
        Direction::Up | Direction::Down => pattern.is_vertically_scrollable(),
        Direction::Left | Direction::Right => pattern.is_horizontally_scrollable(),
    };
    moves.unwrap_or(false).then_some(pattern)
}

fn wheel(direction: Direction, pages: u32) -> Mouse {
    // About a page in most apps.
    let notches = pages as i32 * 5;
    match direction {
        Direction::Up => Mouse::Wheel(-notches),
        Direction::Down => Mouse::Wheel(notches),
        Direction::Left => Mouse::SideWheel(-notches),
        Direction::Right => Mouse::SideWheel(notches),
    }
}

/// How to do something to text in a picture, where only the mouse can help.
fn mouse_for(action: Action) -> Result<Mouse> {
    Ok(match action {
        Action::Press => Mouse::Click,
        Action::RightClick => Mouse::RightClick,
        Action::DoubleClick => Mouse::DoubleClick,
        Action::Scroll(direction, pages) => wheel(direction, pages),
        Action::Type(_) => bail!("text in a picture cannot be typed into"),
    })
}

/// Asks the app to scroll. The real wheel over `element` is only for apps that
/// do not offer that.
fn scroll(
    window: HWND,
    area: Option<UIScrollPattern>,
    element: &UIElement,
    direction: Direction,
    pages: u32,
) -> Result<String> {
    let way = direction.as_str();
    let Some(area) = area else {
        let kind = element.get_control_type().map(|k| format!("{k:?}"));
        if kind.is_ok_and(|k| ["ComboBox", "Slider", "Spinner"].contains(&k.as_str())) {
            bail!("the wheel would change the value of that control; scroll something else");
        }
        act::mouse(window, element, wheel(direction, pages))?;
        return Ok(format!(
            "turned the mouse wheel {way}. Read the window again to check the result"
        ));
    };
    let vertical = matches!(direction, Direction::Up | Direction::Down);
    let percent = if vertical {
        area.get_vertical_scroll_percent()
    } else {
        area.get_horizontal_scroll_percent()
    };
    let (amount, end) = match direction {
        Direction::Up | Direction::Left => (ScrollAmount::LargeDecrement, 0.0),
        Direction::Down | Direction::Right => (ScrollAmount::LargeIncrement, 100.0),
    };
    if percent.is_ok_and(|p| (p - end).abs() < 0.1) {
        return Ok(format!("cannot scroll {way}: already at the end"));
    }
    for _ in 0..pages {
        let done = if vertical {
            area.scroll(ScrollAmount::NoAmount, amount)
        } else {
            area.scroll(amount, ScrollAmount::NoAmount)
        };
        done.context("it could not be scrolled")?;
    }
    Ok(format!("scrolled {way}. Read the window again"))
}

/// Orders controls by how well they match and drops the ones that do not.
pub fn rank(found: Vec<Found>, query: &str) -> Vec<Found> {
    let mut scored: Vec<(u32, Found)> = found
        .into_iter()
        .map(|f| (f.control.score(query), f))
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, f)| f).collect()
}

fn describe_window(element: UIElement) -> Option<Window> {
    let title = element.get_name().ok().filter(|t| !t.is_empty())?;
    let pid = element.get_process_id().ok()?;
    // Never offer AnyGuide's own windows, or an AI could approve itself.
    if pid == std::process::id() {
        return None;
    }
    let mut path = system::process_path(pid).unwrap_or_default();
    if program_name(&path) == store::STORE_APP_FRAME
        && let Ok(frame) = element.get_native_window_handle()
        && let Some(app) = system::store_app_process(frame.into())
        && let Some(app_path) = system::process_path(app)
    {
        path = app_path;
    }
    let exe = program_name(&path);
    if exe == "anyguide.exe" {
        return None;
    }
    Some(Window {
        title,
        exe,
        path,
        element,
    })
}

fn program_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or("unknown".into(), |n| n.to_string_lossy().to_lowercase())
}

/// Last one first, for a list that is worked through from the end.
fn children(parent: &UIElement) -> impl Iterator<Item = UIElement> + use<> {
    let children = parent.get_cached_children().unwrap_or_default();
    children.into_iter().rev()
}

fn cached_kind(element: &UIElement) -> String {
    let kind = element.get_cached_control_type();
    kind.map_or(String::new(), |k| format!("{k:?}"))
}

fn describe_control(
    element: UIElement,
    kind: String,
    around: Around,
    place: usize,
) -> Option<Found> {
    if !USEFUL.contains(&kind.as_str()) || element.is_cached_offscreen().unwrap_or(false) {
        return None;
    }
    visible_area(&element.get_cached_bounding_rectangle().ok()?)?;
    let shortcut = element
        .get_cached_accelerator_key()
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| element.get_cached_access_key().ok())
        .unwrap_or_default();
    let control = Control {
        kind,
        name: element.get_cached_name().unwrap_or_default(),
        automation_id: element.get_cached_automation_id().unwrap_or_default(),
        shortcut,
        help: element.get_cached_help_text().unwrap_or_default(),
        enabled: element.is_cached_enabled().unwrap_or(true),
    };
    (!control.label().is_empty()).then_some(Found {
        control,
        group: around.group,
        in_content: around.in_content,
        in_title_bar: around.in_title_bar,
        place,
        source: Source::Control(element),
    })
}

fn visible_area(r: &Rect) -> Option<Area> {
    let area = Area {
        left: r.get_left(),
        top: r.get_top(),
        right: r.get_right(),
        bottom: r.get_bottom(),
    };
    (area.right > area.left && area.bottom > area.top).then_some(area)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use super::*;

    #[test]
    fn waiting_ends_with_an_answer_or_in_time() {
        let mut tries = 0;
        let answer = wait_until(Duration::from_secs(5), &Stop::default(), || {
            tries += 1;
            (tries == 2).then_some("here")
        });
        assert_eq!(answer, Some("here"));

        let started = Instant::now();
        assert!(wait_until(Duration::from_millis(250), &Stop::default(), || None::<()>).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn stop_ends_the_waiting() {
        let button = Arc::new(AtomicBool::new(true));
        let mut stop = Stop::default();
        stop.listen_to(button);
        let started = Instant::now();
        let answer = wait_until(Duration::from_secs(30), &stop, || None::<()>);
        assert!(answer.is_none() && started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_spare_id_belongs_to_one_control() {
        let row = |name: &str| Control {
            kind: "ListItem".into(),
            name: name.into(),
            automation_id: String::new(),
            shortcut: String::new(),
            help: String::new(),
            enabled: true,
        };
        assert_eq!(spare_id(3, &row("a")), spare_id(3, &row("a")));
        assert_ne!(spare_id(3, &row("a")), spare_id(4, &row("a")));
        assert_ne!(spare_id(3, &row("a")), spare_id(3, &row("b")));
    }

    #[test]
    fn what_list_windows_returns_finds_the_window() {
        let exe = "applicationframehost.exe";
        let score = |title| score_window("mcp-test", title, "explorer.exe");
        let (folder, other) = (
            score("mcp-test - File Explorer"),
            score("AnyGuide MCP test"),
        );
        assert!(as_likely(folder, other.max(folder)) && as_likely(other, other.max(folder)));
        assert!(!as_likely(folder, score("mcp-test")));
        assert!(!as_likely(score("Calculator"), folder));
        assert_eq!(score_window(exe, "Calculator", exe), 100);
        assert_eq!(score_window("...", "...", exe), 100);
        assert_eq!(score_window("calculator", "Calculator", exe), 100);
        assert!(score_window("notepad.exe", "Calculator", exe) < search::CONFIDENT);
    }
}
