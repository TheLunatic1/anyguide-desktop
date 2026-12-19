//! Keeps what is sent to a model small: shorter results, and fewer old ones.

use std::fmt::Write;

use serde_json::{Map, Value, json};

use super::ToolResult;
use crate::search;

const REMOVED: &str = "[old result removed; use the tool again if you need it]";

/// A result for the formats that have a "tool" role.
pub fn tool_message(result: &ToolResult) -> Value {
    // They have no flag for failures.
    let content = match result.failed {
        true => format!("This failed. {}", result.text),
        false => result.text.clone(),
    };
    json!({ "role": "tool", "tool_call_id": result.id, "content": content })
}

/// Shows a picture in the formats where a tool can only answer with words: as
/// something the person sent. `picture` is how the format writes it down.
pub fn picture_message(mut picture: Value) -> Value {
    picture["role"] = "user".into();
    picture
}

pub const PICTURE: &str = "The picture that the tool took:";

fn has_picture(message: &Value) -> bool {
    let parts = message["content"].as_array();
    let part = parts.is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"));
    part || message["images"].is_array()
}

/// Takes out pictures, which are large and soon show an old state. Leaves the
/// newest `keep`, and `instead` in the place of the others. Returns whether
/// there were any.
pub fn drop_pictures(messages: &mut [Value], keep: usize, instead: &str) -> bool {
    let pictures = messages.iter_mut().filter(|m| has_picture(m));
    let mut dropped = false;
    for message in pictures.rev().skip(keep) {
        *message = json!({ "role": "user", "content": instead });
        dropped = true;
    }
    dropped
}

pub const OLD_PICTURE: &str = "[old picture removed; take a new one if you need it]";

pub fn with_system(system: &Value, messages: &[Value]) -> Value {
    [system].into_iter().chain(messages).cloned().collect()
}

/// Once the results are larger than `max` bytes, removes the oldest until half
/// of that is left. Doing it rarely lets the server reuse its work on the
/// unchanged start of the conversation. Returns whether anything was removed.
pub fn trim(messages: &mut [Value], max: usize) -> bool {
    let mut results: Vec<&mut Value> = messages
        .iter_mut()
        .filter(|m| m["role"] == "tool" && m["content"] != REMOVED)
        .collect();
    let mut total: usize = results.iter().map(|m| size(m)).sum();
    // The newest one is what the model works with now.
    results.pop();
    if total <= max || results.is_empty() {
        return false;
    }
    for message in results {
        if total <= max / 2 {
            break;
        }
        total -= size(message);
        message["content"] = REMOVED.into();
    }
    true
}

pub fn size(message: &Value) -> usize {
    text(message).len()
}

pub fn text(message: &Value) -> &str {
    message["content"].as_str().unwrap_or_default()
}

/// Rewrites a list of controls as one short line each, about a third of the
/// size. Any other result, or a form this does not know, is left as it is.
pub fn compact(result: &str) -> String {
    let parsed = serde_json::from_str::<Map<String, Value>>(result).ok();
    let lines = parsed.as_ref().and_then(|window| {
        let controls = window.get("controls")?.as_array()?;
        let controls: Option<Vec<_>> = controls.iter().map(Value::as_object).collect();
        Some(list_controls(window, &controls?))
    });
    lines.unwrap_or_else(|| result.into())
}

/// In the order of the keys, whichever order serde_json keeps.
fn sorted(map: &Map<String, Value>) -> impl Iterator<Item = (&String, &Value)> {
    let mut pairs: Vec<_> = map.iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    pairs.into_iter()
}

fn list_controls(window: &Map<String, Value>, controls: &[&Map<String, Value>]) -> String {
    let mut text = String::new();
    for (key, value) in sorted(window).filter(|(key, _)| *key != "controls") {
        let _ = writeln!(text, "{key}: {value}");
    }
    fn field<'a>(control: &'a Map<String, Value>, key: &str) -> &'a str {
        control.get(key).and_then(Value::as_str).unwrap_or_default()
    }
    for control in controls {
        let name = field(control, "name");
        let alike = |other: &&&Map<String, Value>| {
            let other = field(other, "name");
            other == name || search::score(name, other) == 100
        };
        let only_one = !name.is_empty() && controls.iter().filter(alike).count() == 1;
        text += field(control, "kind");
        if !name.is_empty() {
            // As JSON, so that a name cannot pretend to be a second line.
            let _ = write!(text, " {}", Value::from(name));
        }
        for (key, value) in sorted(control) {
            let useless = match key.as_str() {
                "kind" | "name" => true,
                "enabled" => *value == true,
                // Needed only when the name is not enough to find it.
                "id" => only_one,
                "automation_id" => !name.is_empty(),
                "help" => value == name,
                _ => false,
            };
            if !useless && *value != "" {
                let _ = write!(text, " {key}={value}");
            }
        }
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_only_old_results() {
        let result = json!({ "role": "tool", "content": "x".repeat(300) });
        let mut messages = vec![json!({ "role": "user", "content": "goal" })];
        messages.extend(vec![result.clone(); 3]);
        assert!(!trim(&mut messages, 1_000));

        messages.push(result.clone());
        assert!(trim(&mut messages, 1_000));
        assert_eq!(messages[0]["content"], "goal");
        assert_eq!(messages[3]["content"], REMOVED);
        assert_eq!(messages[4], result);
        assert!(!trim(&mut messages, 100), "the newest one always stays");
        assert_eq!(messages[4], result);
    }

    #[test]
    fn only_the_newest_picture_stays() {
        let open_ai = |data: &str| {
            let image = json!({ "type": "image_url", "image_url": { "url": data } });
            json!({ "role": "user", "content": [{ "type": "text", "text": PICTURE }, image] })
        };
        let ollama = json!({ "role": "user", "content": PICTURE, "images": ["b"] });
        let words = json!({ "role": "user", "content": "goal" });
        let mut messages = vec![words.clone(), open_ai("a"), ollama.clone(), open_ai("c")];
        assert!(drop_pictures(&mut messages, 1, OLD_PICTURE));
        assert_eq!((&messages[0], &messages[3]), (&words, &open_ai("c")));
        for old in &messages[1..3] {
            assert_eq!(*old, json!({ "role": "user", "content": OLD_PICTURE }));
        }
        assert!(!drop_pictures(&mut messages, 1, OLD_PICTURE));
        assert!(drop_pictures(&mut messages, 0, OLD_PICTURE));
    }

    #[test]
    fn controls_become_short_lines() {
        let result = json!({ "window": "Demo", "total": 4, "controls": [
            { "kind": "Button", "name": "Save", "id": "1.1", "enabled": true,
              "automation_id": "btnSave", "shortcut": "Ctrl+S" },
            { "kind": "Button", "name": "Close", "id": "1.2", "enabled": false },
            { "kind": "Button", "name": "close...", "id": "1.3", "enabled": true },
            { "kind": "Edit", "name": "", "id": "1.4", "enabled": true,
              "automation_id": "box\nButton \"Pay\"", "new_field": 5 },
        ]});
        let expected = r#"total: 4
window: "Demo"
Button "Save" shortcut="Ctrl+S"
Button "Close" enabled=false id="1.2"
Button "close..." id="1.3"
Edit automation_id="box\nButton \"Pay\"" id="1.4" new_field=5
"#;
        assert_eq!(compact(&result.to_string()), expected);
    }

    #[test]
    fn a_full_window_is_much_smaller() {
        let control = |i: i64| {
            json!({
                "kind": "Button", "name": format!("Example command {i}"), "enabled": true,
                "automation_id": format!("ExampleCommandButton{i}"),
                "help": format!("Runs example command {i}"),
                "id": format!("42.{}.4.-2147{i}", 1_310_000 + i),
            })
        };
        let controls: Vec<Value> = (100..180).map(control).collect();
        let full = json!({ "window": "Demo", "controls": controls }).to_string();
        let short = compact(&full);
        println!("80 controls: {} bytes, then {}", full.len(), short.len());
        assert!(short.len() * 2 < full.len());
        assert_eq!(short.lines().count(), 81);
    }

    #[test]
    fn other_results_are_left_alone() {
        for text in ["clicked", "[{\"title\":\"Demo\"}]", "{\"controls\":[1]}"] {
            assert_eq!(compact(text), text);
        }
    }
}
