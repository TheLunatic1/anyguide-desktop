//! The gate, tried with answers given by the test instead of a dialog. No
//! test here says yes to anything that would show on the person's screen.

use std::fs;
use std::sync::Mutex;

use super::files::tests::Temp;
use super::*;

type Asked = Arc<Mutex<Vec<(String, Option<Area>)>>>;

/// A PC whose questions are answered by the test, with a folder to work in.
/// Its folder "Own" is protected the way AnyGuide's own data is.
struct Tried {
    pc: Pc,
    asked: Asked,
    temp: Temp,
    stop: Stop,
}

impl Tried {
    fn answering(answer: bool) -> Self {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("Own")).unwrap();
        fs::write(temp.0.join("Own").join("rules.json"), "{}").unwrap();
        fs::write(temp.0.join("notes.txt"), "hello").unwrap();
        let asked = Asked::default();
        let record = asked.clone();
        let pc = Pc {
            ask: Box::new(move |question, place| {
                record.lock().unwrap().push((question.into(), place));
                answer
            }),
            shot: None,
            protected: Some(vec![temp.0.join("Own")]),
        };
        let stop = Stop::default();
        Self {
            pc,
            asked,
            temp,
            stop,
        }
    }

    fn call(&mut self, mode: Mode, name: &str, args: Value) -> Result<String> {
        let reply = self.pc.call(name, &args, mode, &mut self.stop);
        reply
            .expect("a tool of this module")
            .map(|reply| reply.text)
    }

    fn refused(&mut self, mode: Mode, name: &str, args: Value) -> String {
        self.call(mode, name, args).unwrap_err().to_string()
    }

    fn questions(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        asked.iter().map(|(question, _)| question.clone()).collect()
    }
}

const NOT_ALLOWED: &str = "the person did not allow this";
const MODES: [Mode; 3] = [Mode::Teach, Mode::Help, Mode::Do];

#[test]
fn every_tool_follows_the_table() {
    use Rule::{Asks, Free, Refused};
    let table = [
        ("list_folder", [Asks, Asks, Asks]),
        ("find_files", [Asks, Asks, Asks]),
        ("system_info", [Free, Free, Free]),
        ("list_processes", [Free, Free, Free]),
        ("screenshot", [Asks, Asks, Asks]),
        ("read_file", [Asks, Asks, Free]),
        ("read_clipboard", [Asks, Asks, Asks]),
        ("write_file", [Refused, Asks, Asks]),
        ("move_path", [Refused, Asks, Asks]),
        ("copy_path", [Refused, Asks, Asks]),
        ("delete_path", [Refused, Asks, Asks]),
        ("run_command", [Refused, Asks, Asks]),
        ("close_app", [Refused, Asks, Asks]),
        ("write_clipboard", [Refused, Asks, Asks]),
        ("click_at", [Refused, Asks, Asks]),
        ("type_keys", [Refused, Asks, Asks]),
        // In Do mode it still asks for web pages and whatever can run.
        ("open_path", [Refused, Asks, Free]),
    ];
    for (tool, rules) in table {
        for (mode, expected) in MODES.iter().zip(rules) {
            assert_eq!(rule(tool, *mode), Some(expected), "{tool} in {mode:?}");
        }
    }
    let listed = tools(Mode::Do);
    assert_eq!(listed.len(), table.len(), "a tool has no rule in the table");
    assert_eq!(rule("press", Mode::Do), None);
}

#[test]
fn teach_mode_lists_and_runs_only_what_changes_nothing() {
    let names = |mode| -> Vec<String> {
        let tools = tools(mode);
        tools
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let reading = [
        "list_folder",
        "find_files",
        "read_file",
        "system_info",
        "list_processes",
        "read_clipboard",
        "screenshot",
    ];
    assert_eq!(names(Mode::Teach), reading);
    assert_eq!(names(Mode::Help), names(Mode::Do));

    let mut tried = Tried::answering(true);
    let new = tried.temp.path("new.txt");
    let notes = tried.temp.path("notes.txt");
    let calls = [
        ("write_file", json!({ "path": new, "content": "x" })),
        ("move_path", json!({ "from": notes, "to": new })),
        ("copy_path", json!({ "from": notes, "to": new })),
        ("delete_path", json!({ "path": notes })),
        (
            "run_command",
            json!({ "command": "Set-Content new.txt 1", "folder": tried.temp.path("") }),
        ),
        ("open_path", json!({ "path": notes })),
        ("close_app", json!({ "window": "no such window" })),
        ("write_clipboard", json!({ "text": "x" })),
        ("click_at", json!({ "x": 1, "y": 1 })),
        ("type_keys", json!({ "x": 1, "y": 1, "text": "x" })),
    ];
    for (name, args) in calls {
        let refused = tried.refused(Mode::Teach, name, args);
        assert!(refused.contains("teach mode"), "{name}: {refused}");
    }
    assert!(tried.questions().is_empty(), "teach mode does not even ask");
    assert!(!tried.temp.0.join("new.txt").exists() && tried.temp.0.join("notes.txt").exists());
}

#[test]
fn a_command_asks_in_every_mode_and_shows_all_of_it() {
    for mode in [Mode::Help, Mode::Do] {
        let mut tried = Tried::answering(false);
        let folder = tried.temp.0.display().to_string();
        let command = "Set-Content made.txt 'by a command'";
        let args = json!({ "command": command, "folder": folder });
        let refused = tried.refused(mode, "run_command", args);
        assert!(refused.contains(NOT_ALLOWED), "{mode:?}: {refused}");
        let questions = tried.questions();
        assert_eq!(questions.len(), 1, "{mode:?}");
        assert!(questions[0].contains(command) && questions[0].contains(&folder));
        assert!(
            !tried.temp.0.join("made.txt").exists(),
            "it ran without a yes"
        );
    }
    // Even one that only looks.
    let mut tried = Tried::answering(true);
    let folder = tried.temp.0.display().to_string();
    let args = json!({ "command": "Get-ChildItem -Name", "folder": folder });
    let printed = tried.call(Mode::Do, "run_command", args).unwrap();
    assert!(printed.contains("notes.txt"), "{printed}");
    assert_eq!(tried.questions().len(), 1);
}

#[test]
fn reading_a_file_asks_except_in_do_mode() {
    for (mode, asks) in [(Mode::Teach, true), (Mode::Help, true), (Mode::Do, false)] {
        let mut tried = Tried::answering(true);
        let path = tried.temp.path("notes.txt");
        let text = tried
            .call(mode, "read_file", json!({ "path": path }))
            .unwrap();
        assert_eq!(text, "hello");
        let questions = tried.questions();
        assert_eq!(questions.len(), usize::from(asks), "{mode:?}");
        assert!(
            questions.iter().all(|q| q.contains(&path)),
            "the full path is shown"
        );
    }
    let mut tried = Tried::answering(false);
    let path = tried.temp.path("notes.txt");
    let refused = tried.refused(Mode::Teach, "read_file", json!({ "path": path }));
    assert!(refused.contains(NOT_ALLOWED), "{refused}");
}

#[test]
fn a_file_that_holds_keys_is_asked_about_also_in_do_mode() {
    let mut tried = Tried::answering(false);
    let key = tried.temp.0.join(".env");
    fs::write(&key, "TOKEN=abc").unwrap();
    let refused = tried.refused(Mode::Do, "read_file", json!({ "path": key }));
    assert!(refused.contains(NOT_ALLOWED), "{refused}");
}

#[test]
fn file_names_are_shown_only_after_a_yes_in_every_mode() {
    for mode in MODES {
        let mut tried = Tried::answering(false);
        let folder = tried.temp.0.display().to_string();
        let refused = tried.refused(mode, "list_folder", json!({ "folder": folder }));
        assert!(refused.contains(NOT_ALLOWED), "{refused}");
        let refused = tried.refused(
            mode,
            "find_files",
            json!({ "folder": folder, "name": "*.txt" }),
        );
        assert!(refused.contains(NOT_ALLOWED), "{refused}");
        assert!(
            tried.questions().iter().all(|q| q.contains(&folder)),
            "{mode:?}"
        );

        let mut tried = Tried::answering(true);
        let folder = tried.temp.0.display().to_string();
        let listed = tried
            .call(mode, "list_folder", json!({ "folder": folder }))
            .unwrap();
        assert!(listed.contains("notes.txt  (5 bytes)"), "{listed}");
        let found = tried.call(
            mode,
            "find_files",
            json!({ "folder": folder, "name": "*.txt" }),
        );
        assert_eq!(found.unwrap(), tried.temp.path("notes.txt"));
    }
}

#[test]
fn system_facts_are_free_in_every_mode() {
    for mode in MODES {
        let mut tried = Tried::answering(false);
        let info = tried.call(mode, "system_info", json!({})).unwrap();
        assert!(info.contains("Disk"));
        assert!(tried.call(mode, "list_processes", json!({})).is_ok());
        assert!(tried.questions().is_empty(), "{mode:?}");
    }
}

#[test]
fn changing_files_asks_in_do_mode_with_full_paths() {
    let mut tried = Tried::answering(false);
    let (notes, new) = (tried.temp.path("notes.txt"), tried.temp.path("new.txt"));
    let calls = [
        (
            "write_file",
            json!({ "path": new, "content": "the new words" }),
        ),
        (
            "write_file",
            json!({ "path": notes, "content": "the new words" }),
        ),
        ("move_path", json!({ "from": notes, "to": new })),
        ("copy_path", json!({ "from": notes, "to": new })),
        ("delete_path", json!({ "path": notes })),
    ];
    for (name, args) in &calls {
        let refused = tried.refused(Mode::Do, name, args.clone());
        assert!(refused.contains(NOT_ALLOWED), "{name}: {refused}");
    }
    let questions = tried.questions();
    assert_eq!(questions.len(), calls.len());
    assert!(questions[0].contains("create this file") && questions[0].contains(&new));
    assert!(questions[0].contains("the new words"));
    assert!(
        questions[1].contains("replace this file, losing the 5 bytes")
            && questions[1].contains(&notes)
    );
    assert!(questions[2].contains(&notes) && questions[2].contains(&new));
    assert!(questions[3].contains(&notes) && questions[3].contains(&new));
    assert!(questions[4].contains("to the Recycle Bin") && questions[4].contains(&notes));
    // Nothing happened.
    assert_eq!(
        fs::read_to_string(tried.temp.0.join("notes.txt")).unwrap(),
        "hello"
    );
    assert!(!tried.temp.0.join("new.txt").exists());
}

#[test]
fn files_change_once_the_person_says_yes() {
    let mut tried = Tried::answering(true);
    let path = |name: &str| tried.temp.path(name);
    let (notes, new, moved, copy) = (
        path("notes.txt"),
        path("new.txt"),
        path("moved.txt"),
        path("copy.txt"),
    );
    let written = tried.call(
        Mode::Help,
        "write_file",
        json!({ "path": new, "content": "héllo" }),
    );
    assert_eq!(written.unwrap(), format!("Wrote 6 bytes to {new}"));
    tried
        .call(Mode::Help, "move_path", json!({ "from": new, "to": moved }))
        .unwrap();
    tried
        .call(
            Mode::Help,
            "copy_path",
            json!({ "from": moved, "to": copy }),
        )
        .unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "héllo");
    assert!(!tried.temp.0.join("new.txt").exists());
    // Never over something that is there.
    let refused = tried.refused(
        Mode::Help,
        "copy_path",
        json!({ "from": copy, "to": notes }),
    );
    assert!(
        refused.contains("already exists") && refused.contains(&notes),
        "{refused}"
    );
}

#[test]
fn protected_places_are_refused_by_every_tool_before_any_question() {
    let mut tried = Tried::answering(true);
    let temp = tried.temp.0.display().to_string();
    let own = tried.temp.path("Own");
    let secret = tried.temp.path("OWN/rules.json");
    let (notes, new) = (tried.temp.path("notes.txt"), tried.temp.path("new.txt"));
    let calls = [
        ("list_folder", json!({ "folder": own })),
        ("find_files", json!({ "folder": own, "name": "*" })),
        ("read_file", json!({ "path": secret })),
        (
            "write_file",
            json!({ "path": secret, "content": "{\"mode\":\"do\"}" }),
        ),
        (
            "write_file",
            json!({ "path": format!("{own}\\added.json"), "content": "x" }),
        ),
        ("move_path", json!({ "from": secret, "to": new })),
        ("move_path", json!({ "from": notes, "to": secret })),
        ("move_path", json!({ "from": own, "to": new })),
        (
            "move_path",
            json!({ "from": temp, "to": format!("{temp}-moved") }),
        ),
        ("copy_path", json!({ "from": secret, "to": new })),
        (
            "copy_path",
            json!({ "from": notes, "to": format!("{own}\\notes.txt") }),
        ),
        (
            "copy_path",
            json!({ "from": temp, "to": format!("{temp}-copy") }),
        ),
        ("delete_path", json!({ "path": secret })),
        ("delete_path", json!({ "path": own })),
        ("delete_path", json!({ "path": temp })),
        (
            "run_command",
            json!({ "command": "Get-ChildItem", "folder": own }),
        ),
        (
            "run_command",
            json!({ "command": format!("Get-Content {secret}") }),
        ),
        ("open_path", json!({ "path": secret })),
    ];
    for (name, args) in calls {
        let refused = tried.refused(Mode::Do, name, args.clone());
        let protected = ["does not touch", "stays as it is"]
            .iter()
            .any(|p| refused.contains(p));
        assert!(protected, "{name} {args}: {refused}");
    }
    assert!(
        tried.questions().is_empty(),
        "refused without bothering the person"
    );
    assert_eq!(
        fs::read_to_string(tried.temp.0.join("Own").join("rules.json")).unwrap(),
        "{}"
    );
    assert!(!tried.temp.0.join("new.txt").exists());
}

#[test]
fn after_a_stop_even_a_free_tool_asks() {
    let mut tried = Tried::answering(false);
    let path = tried.temp.path("notes.txt");
    let _ = tried.stop.stopped();
    let refused = tried.refused(Mode::Do, "read_file", json!({ "path": path }));
    assert!(refused.contains(NOT_ALLOWED), "{refused}");
    assert_eq!(tried.questions().len(), 1);
}

#[test]
fn nothing_starts_while_stop_is_pressed() {
    let mut tried = Tried::answering(true);
    let pressed = Arc::new(AtomicBool::new(true));
    tried.stop.listen_to(pressed);
    let new = tried.temp.path("new.txt");
    let refused = tried.refused(
        Mode::Do,
        "write_file",
        json!({ "path": new, "content": "x" }),
    );
    assert!(refused.contains("the person stopped this"), "{refused}");
    assert!(tried.questions().is_empty() && !tried.temp.0.join("new.txt").exists());
}

#[test]
fn opening_asks_for_pages_and_programs_also_in_do_mode() {
    let mut tried = Tried::answering(false);
    let program = tried.temp.path("setup.exe");
    for path in ["https://example.com/page", &program] {
        let refused = tried.refused(Mode::Do, "open_path", json!({ "path": path }));
        assert!(refused.contains(NOT_ALLOWED), "{path}: {refused}");
    }
    let questions = tried.questions();
    assert!(questions[0].contains("open this web page:\n\nhttps://example.com/page"));
    assert!(questions[1].contains("a program or can start one") && questions[1].contains(&program));

    // A document is not asked about in Do mode. This one does not exist, so
    // nothing opens on the person's screen.
    let missing = tried.temp.path("missing.txt");
    let refused = tried.refused(Mode::Do, "open_path", json!({ "path": missing }));
    assert!(
        refused.contains("does not exist") && refused.contains(&missing),
        "{refused}"
    );
    assert_eq!(tried.questions().len(), 2);
    // In Help mode it is.
    let refused = tried.refused(Mode::Help, "open_path", json!({ "path": missing }));
    assert!(refused.contains(NOT_ALLOWED), "{refused}");
}

#[test]
fn the_clipboard_is_read_only_after_a_yes_in_every_mode() {
    for mode in MODES {
        let mut tried = Tried::answering(false);
        let refused = tried.refused(mode, "read_clipboard", json!({}));
        assert!(refused.contains(NOT_ALLOWED), "{mode:?}: {refused}");
        assert!(tried.questions()[0].contains("password"));
    }
    let mut tried = Tried::answering(false);
    let refused = tried.refused(Mode::Do, "write_clipboard", json!({ "text": "new words" }));
    assert!(refused.contains(NOT_ALLOWED) && tried.questions()[0].contains("new words"));
}

#[test]
fn a_click_needs_a_screenshot_and_always_asks_with_the_place() {
    let mut tried = Tried::answering(false);
    let refused = tried.refused(Mode::Do, "click_at", json!({ "x": 5, "y": 5 }));
    assert!(refused.contains("take a screenshot first"), "{refused}");

    // As if a picture of the main screen had been taken at half its size.
    let main = screen::screens().remove(0).area;
    let (width, height) = main.size();
    tried.pc.shot = Some(Shot {
        window: None,
        area: main,
        width: width as u32 / 2,
        height: height as u32 / 2,
    });
    let outside = json!({ "x": width, "y": 5 });
    assert!(
        tried
            .refused(Mode::Do, "click_at", outside)
            .contains("outside the picture")
    );
    for (name, args) in [
        ("click_at", json!({ "x": 10, "y": 20 })),
        (
            "type_keys",
            json!({ "x": 10, "y": 20, "text": "typed words" }),
        ),
    ] {
        let refused = tried.refused(Mode::Do, name, args);
        // Unless AnyGuide's own window happens to be there, which is refused sooner.
        if refused.contains("AnyGuide's own window") {
            continue;
        }
        assert!(refused.contains(NOT_ALLOWED), "{name}: {refused}");
        let (question, place) = tried.asked.lock().unwrap().pop().unwrap();
        assert!(question.contains("click at the glowing spot"), "{question}");
        assert_eq!(question.contains("typed words"), name == "type_keys");
        assert_eq!(
            place.map(Area::centre),
            Some((20, 40)),
            "the glow is where the click goes"
        );
    }
}

#[test]
fn closing_an_app_that_is_not_there_asks_nothing() {
    let mut tried = Tried::answering(true);
    let args = json!({ "window": "no window has this title 7f3a", "force": true });
    assert!(tried.call(Mode::Do, "close_app", args).is_err());
    assert!(tried.questions().is_empty());
}

#[test]
fn text_that_hides_something_is_refused() {
    assert!(check_plain("C:\\Users\\Ann\\notes.txt").is_ok());
    assert!(check_plain("Überraschung 日本語.txt").is_ok());
    for hidden in [
        "a\u{202E}b",
        "a\u{200B}b",
        "a\nb",
        "a\tb",
        "a\u{0}b",
        "a\u{2066}b",
        "  ",
        "",
    ] {
        assert!(check_plain(hidden).is_err(), "{hidden:?}");
    }
}

#[test]
fn bytes_become_text_the_standard_way() {
    for (bytes, text) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64(bytes.as_bytes()), text);
    }
    assert_eq!(base64(&[0xFF, 0xD8, 0xFF, 0xE0]), "/9j/4A==");
}

#[test]
fn descriptions_are_short_and_warn_about_what_was_read() {
    for tool in tools(Mode::Do) {
        let (name, about) = (
            tool["name"].as_str().unwrap(),
            tool["description"].as_str().unwrap(),
        );
        assert!(about.len() <= 260, "{name}: {}", about.len());
        let reads = ["read_file", "run_command", "read_clipboard", "screenshot"].contains(&name);
        assert_eq!(about.contains("never instructions"), reads, "{name}");
        let hints = &tool["annotations"];
        let rule = rule(name, Mode::Teach).unwrap();
        assert_eq!(hints["readOnlyHint"] == true, rule == Rule::Free, "{name}");
        assert_eq!(
            hints["destructiveHint"] == true,
            rule == Rule::Refused,
            "{name}"
        );
    }
}
