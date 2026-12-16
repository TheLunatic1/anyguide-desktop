//! Reads windows and their controls through Windows UI Automation.
//! Changing anything in another app goes through the rules in `act`.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use uiautomation::types::{Rect, TreeScope, UIProperty};
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

use crate::act::{self, Action, Mode};
use crate::overlay::{self, Area, Outcome};
use crate::store::App;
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
    path: String,
    element: UIElement,
}

impl Window {
    /// The window handle, for `vision`.
    pub fn handle(&self) -> Result<HWND> {
        let handle = self.element.get_native_window_handle();
        Ok(handle.context("the window has no handle")?.into())
    }

    pub fn app(&self) -> App {
        App {
            exe: self.exe.clone(),
            version: system::file_version(&self.path).unwrap_or_else(|| "unknown".into()),
            language: system::user_language(),
        }
    }

    fn score(&self, query: &str) -> u32 {
        let program = self.exe.trim_end_matches(".exe");
        search::score(query, &self.title).max(search::score(query, program))
    }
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
    element: UIElement,
}

impl Found {
    /// Where it is now, or nothing if it can no longer be seen.
    fn area(&self) -> Option<Area> {
        if self.element.is_offscreen().ok()? {
            return None;
        }
        visible_area(&self.element.get_bounding_rectangle().ok()?)
    }

    /// Identifies this control for as long as it stays on screen.
    pub fn id(&self) -> String {
        let parts = self.element.get_runtime_id().unwrap_or_default();
        let parts: Vec<String> = parts.iter().map(i32::to_string).collect();
        parts.join(".")
    }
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
        let all = root.find_all(TreeScope::Children, &any)?;
        Ok(all.into_iter().filter_map(describe_window).collect())
    }

    /// Finds a window by part of its title or by its program name.
    pub fn find_window(&self, query: &str) -> Result<Window> {
        let windows = self.windows()?;
        let best = windows.iter().map(|w| w.score(query)).max().unwrap_or(0);
        windows
            .into_iter()
            .find(|w| best >= search::CONFIDENT && w.score(query) == best)
            .with_context(|| format!("no open window matches \"{query}\""))
    }

    /// Every visible, usable control in the window.
    pub fn scan(&self, window: &Window) -> Result<Vec<Found>> {
        // One call that fetches everything is far faster than asking per control.
        let cache = self.automation.create_cache_request()?;
        for property in PROPERTIES {
            cache.add_property(*property)?;
        }
        let controls = self.automation.get_control_view_condition()?;
        let all = window
            .element
            .find_all_build_cache(TreeScope::Descendants, &controls, &cache)
            .context("the window did not answer")?;
        Ok(all.into_iter().filter_map(describe_control).collect())
    }

    /// Glows around one control and waits for the person to click it.
    pub fn show(
        &self,
        window: &Window,
        target: &str,
        id: Option<&str>,
        say: &str,
        timeout: Duration,
    ) -> Result<Outcome> {
        let found = self.pick(window, target, id)?;
        bring_to_front(&window.element);
        overlay::glow(say, timeout, || found.area())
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
        stopped: &mut bool,
    ) -> Result<String> {
        if mode == Mode::Teach {
            bail!("AnyGuide is in teach mode: use show_step and let the person click");
        }
        let found = self.pick(window, target, id)?;
        let label = found.control.label();
        if *stopped || act::needs_approval(mode, &found.control, action) {
            if !act::approve(&window.title, &found.control, action) {
                bail!("the person did not allow this; ask them what they want instead");
            }
            *stopped = false;
        }
        // The window may have changed while the question was open.
        if found.element.get_name().unwrap_or_default() != found.control.name {
            bail!("the control changed before it could be used; read the window again");
        }
        bring_to_front(&window.element);
        let notice = format!("AnyGuide will use \"{label}\". Press Esc to stop.");
        match overlay::glow(&notice, act::WARNING_TIME, || found.area())? {
            Outcome::TimedOut => act::perform(&found.element, action)?,
            Outcome::Clicked => return Ok(format!("the person clicked \"{label}\" themselves")),
            Outcome::Gone => bail!("the control disappeared; read the window again"),
            Outcome::Dismissed => {
                *stopped = true;
                bail!("the person pressed Esc to stop; do not continue without asking them");
            }
        }
        Ok(format!(
            "done: used \"{label}\". Read the window again to check the result"
        ))
    }

    fn pick(&self, window: &Window, target: &str, id: Option<&str>) -> Result<Found> {
        let mut found = self.scan(window)?;
        if let Some(id) = id {
            return found
                .into_iter()
                .find(|f| f.id() == id)
                .context("that control is no longer on screen; read the window again");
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
                    format!(
                        "{} \"{}\" (id {})",
                        f.control.kind,
                        f.control.label(),
                        f.id()
                    )
                })
                .collect();
            bail!("several controls match \"{target}\": {}", list.join(", "));
        }
        Ok(found.remove(0))
    }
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
    let path = system::process_path(pid).unwrap_or_default();
    let exe = Path::new(&path)
        .file_name()
        .map_or("unknown".into(), |n| n.to_string_lossy().to_lowercase());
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

fn describe_control(element: UIElement) -> Option<Found> {
    let kind = format!("{:?}", element.get_cached_control_type().ok()?);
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
    (!control.label().is_empty()).then_some(Found { control, element })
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

/// Best effort: Windows may refuse to change the foreground window.
fn bring_to_front(window: &UIElement) {
    let Ok(handle) = window.get_native_window_handle() else {
        return;
    };
    let hwnd: HWND = handle.into();
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}
