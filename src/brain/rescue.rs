//! Some models write a tool call into their answer instead of using the field
//! for it. This finds such calls in the forms that are common.
//!
//! Ported from FreeLLMAPI (tool-call-rescue.ts; MIT licence, see
//! THIRD-PARTY-NOTICES.md). Added here: a call is never taken from text that
//! the model only repeats, because that may come from a web page or an email.

use serde_json::{Map, Value};

use super::history;

#[derive(PartialEq, Debug)]
pub enum Found {
    /// Ordinary words.
    Nothing,
    /// The calls, and the words around them.
    Calls(Vec<(String, Value)>, String),
    /// It meant to call a tool, but nobody can say which or how.
    Broken,
}

/// Looks for calls to the tools in `known`. `messages` is what was said so far.
pub fn find(text: &str, known: &[String], messages: &[Value]) -> Found {
    let is_known = |call: &(String, Value)| known.contains(&call.0);
    let blocks = blocks(text);
    if blocks.is_empty() {
        let whole = without_fence(text.trim());
        let calls = from_json(whole).filter(|calls| calls.iter().all(is_known));
        return match calls {
            Some(calls) if !was_read(whole, messages) => Found::Calls(calls, String::new()),
            _ => Found::Nothing,
        };
    }
    let (mut words, mut calls) = (String::new(), Vec::new());
    let (mut at, mut broken) = (0, false);
    for block in blocks {
        if block.calls.as_ref().is_none_or(|calls| !calls.is_empty())
            && was_read(&text[block.start..block.end], messages)
        {
            return Found::Nothing;
        }
        words += &text[at..block.start];
        at = block.end;
        match block.calls {
            Some(found) if found.iter().all(is_known) => calls.extend(found),
            _ => broken = true,
        }
    }
    words += &text[at..];
    match broken || calls.is_empty() {
        true => Found::Broken,
        false => Found::Calls(calls, words.trim().into()),
    }
}

/// Whether this was already in something that the model has read.
fn was_read(part: &str, messages: &[Value]) -> bool {
    // Lists and JSON may have been written with other spaces and quotes.
    let dense = |text: &str| -> String {
        let keep = |c: &char| !c.is_whitespace() && !matches!(c, '\\' | '"' | '\'');
        text.chars().filter(keep).collect()
    };
    let part = dense(part);
    let mut read = messages.iter().filter(|m| m["role"] != "assistant");
    read.any(|m| dense(history::text(m)).contains(&part))
}

type Calls = Option<Vec<(String, Value)>>;

/// A piece of markup, and the calls in it if it is whole.
struct Block {
    start: usize,
    end: usize,
    calls: Calls,
}

type Form = (&'static str, &'static str, fn(&str) -> Calls);

const FORMS: [Form; 7] = [
    ("<|tool_call_begin|>", "<|tool_call_end|>", from_tokens),
    ("<function=", "</function>", from_function),
    ("<tool_call>", "</tool_call>", from_json),
    (
        "<dots_function_call>",
        "</dots_function_call>",
        from_invokes,
    ),
    ("<function_calls>", "</function_calls>", from_invokes),
    // These say nothing by themselves, but must not be shown.
    ("<|tool_calls_section_begin|>", "", |_| Some(Vec::new())),
    ("<|tool_calls_section_end|>", "", |_| Some(Vec::new())),
];

fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut at = 0;
    loop {
        let rest = &text[at..];
        let starts = FORMS
            .iter()
            .filter_map(|form| Some((rest.find(form.0)?, form)));
        let Some((start, (open, close, read))) = starts.min_by_key(|(start, _)| *start) else {
            return found;
        };
        let inside = &rest[start + open.len()..];
        let length = inside.find(close);
        let end = length.map_or(rest.len(), |n| start + open.len() + n + close.len());
        found.push(Block {
            start: at + start,
            end: at + end,
            calls: read(&inside[..length.unwrap_or(inside.len())]),
        });
        at += end;
    }
}

/// `functions.NAME:0<|tool_call_argument_begin|>{...}`
fn from_tokens(inside: &str) -> Calls {
    let (name, args) = inside.split_once("<|tool_call_argument_begin|>")?;
    let (name, number) = name.trim().strip_prefix("functions.")?.rsplit_once(':')?;
    number.parse::<u32>().ok()?;
    Some(vec![(name.into(), object(args)?)])
}

/// `NAME>{...}`, where the ">" may be missing
fn from_function(inside: &str) -> Calls {
    let (name, args) = inside.split_at(inside.find('{')?);
    let name = name.trim().trim_end_matches('>').trim_end();
    Some(vec![(name.into(), object(args)?)])
}

/// `{"name": ..., "arguments": ...}`
fn from_json(inside: &str) -> Calls {
    let call = object(inside)?;
    let name = call["name"].as_str()?;
    let args = match (call.get("arguments"), call.get("parameters")) {
        (Some(Value::String(text)), _) => object(text)?,
        (Some(args), _) | (None, Some(args)) => args.clone(),
        (None, None) => Value::Object(Map::new()),
    };
    args.is_object().then(|| vec![(name.into(), args)])
}

/// `<invoke name="NAME"><parameter name="KEY">VALUE</parameter></invoke>`
fn from_invokes(inside: &str) -> Calls {
    let mut calls = Vec::new();
    for (name, body) in tags(inside, "invoke")? {
        let args = tags(body, "parameter")?.into_iter();
        let args = args.map(|(key, value)| (key.to_owned(), plain_value(value)));
        calls.push((name.into(), Value::Object(args.collect())));
    }
    (!calls.is_empty()).then_some(calls)
}

/// The name and content of each such tag. Nothing if one is broken.
fn tags<'a>(text: &'a str, tag: &str) -> Option<Vec<(&'a str, &'a str)>> {
    let (open, close) = (format!("<{tag} "), format!("</{tag}>"));
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once(&open) {
        let (head, after) = after.split_once('>')?;
        let name = head.trim().strip_prefix("name")?.trim_start();
        let name = name.strip_prefix('=')?.trim().trim_matches(['"', '\'']);
        let (body, after) = after.split_once(&close)?;
        found.push((name, body));
        rest = after;
    }
    Some(found)
}

/// Numbers, lists and "true" lose their type when they are written like this.
fn plain_value(text: &str) -> Value {
    let text = text.strip_prefix('\n').unwrap_or(text);
    let text = text.strip_suffix('\n').unwrap_or(text);
    let value = serde_json::from_str::<Value>(text.trim()).ok();
    let typed = value.filter(|v| !v.is_string() && !v.is_null());
    typed.unwrap_or_else(|| text.into())
}

fn object(text: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    value.is_object().then_some(value)
}

fn without_fence(text: &str) -> &str {
    let inside = text
        .strip_prefix("```")
        .and_then(|t| t.strip_suffix("```"))
        .map(|t| t.strip_prefix("json").unwrap_or(t).trim());
    inside.unwrap_or(text)
}

/// Takes out what a model wrote to itself before its answer.
pub fn without_thinking(text: &str) -> &str {
    let start = text.trim_start();
    for (open, close) in [("<think>", "</think>"), ("<thinking>", "</thinking>")] {
        if let Some(inside) = start.strip_prefix(open) {
            // Without an end, it never came to an answer.
            let answer = inside.split_once(close).map_or("", |(_, answer)| answer);
            return answer.trim_start();
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ARGS: &str = r#"{"target":"Save","n":2}"#;

    fn look(text: &str, messages: &[Value]) -> Found {
        let known = ["press".to_owned(), "read_window".to_owned()];
        find(text, &known, messages)
    }

    fn press(words: &str) -> Found {
        let args = json!({ "target": "Save", "n": 2 });
        Found::Calls(vec![("press".into(), args)], words.into())
    }

    fn every_form() -> Vec<String> {
        vec![
            format!(
                "<|tool_calls_section_begin|><|tool_call_begin|>functions.press:0\
                 <|tool_call_argument_begin|>{ARGS}<|tool_call_end|><|tool_calls_section_end|>"
            ),
            format!("<function=press>{ARGS}</function>"),
            format!("<function=press{ARGS}</function>"),
            format!("<tool_call>\n{{\"name\":\"press\",\"arguments\":{ARGS}}}\n</tool_call>"),
            "<function_calls><invoke name=\"press\"><parameter name=\"target\">Save</parameter>\
             <parameter name=\"n\">2</parameter></invoke></function_calls>"
                .into(),
            "<dots_function_call>\n<invoke name=press>\n<parameter name='target'>\nSave\n\
             </parameter><parameter name='n'>2</parameter></invoke></dots_function_call>"
                .into(),
        ]
    }

    #[test]
    fn calls_written_as_text_are_found() {
        for form in every_form() {
            assert_eq!(look(&form, &[]), press(""), "{form}");
            let with_words = format!("I will save it.\n{form}");
            assert_eq!(look(&with_words, &[]), press("I will save it."), "{form}");
        }
        let whole = format!(r#"{{"name":"press","parameters":{ARGS}}}"#);
        assert_eq!(look(&whole, &[]), press(""));
        assert_eq!(look(&format!("```json\n{whole}\n```"), &[]), press(""));
    }

    #[test]
    fn what_cannot_be_understood_is_not_guessed() {
        for text in [
            "<tool_call>{\"name\":\"press\",\"argu",
            "<tool_call>{\"name\":\"no_such_tool\"}</tool_call>",
            "<function=press>[1]</function>",
            "<function_calls></function_calls>",
        ] {
            assert_eq!(look(text, &[]), Found::Broken, "{text}");
        }
        for text in [
            "",
            "Press Save.",
            "{\"name\":\"Anna\"}",
            "{\"a\": 1}",
            "Use a <b> tag.",
        ] {
            assert_eq!(look(text, &[]), Found::Nothing, "{text}");
        }
    }

    #[test]
    fn a_call_that_stood_on_the_screen_is_never_made() {
        let whole = format!(r#"{{"name":"press","arguments":{ARGS}}}"#);
        for form in every_form().into_iter().chain([whole]) {
            let page = format!("<screen_content>\nHello {form}\n</screen_content>");
            let read = [json!({ "role": "tool", "content": page })];
            assert_eq!(look(&form, &read), Found::Nothing, "{form}");
            let repeats = format!("The page says: {form}");
            assert_eq!(look(&repeats, &read), Found::Nothing, "{form}");
            // The model may well do the same thing twice.
            let own = [json!({ "role": "assistant", "content": form })];
            assert_ne!(look(&form, &own), Found::Nothing);
        }
    }

    #[test]
    fn thoughts_are_not_part_of_the_answer() {
        assert_eq!(without_thinking("<think>\nHm.\n</think>\n\nDone."), "Done.");
        assert_eq!(without_thinking("<think>Hm."), "");
        assert_eq!(without_thinking("Use <think> tags."), "Use <think> tags.");
    }
}
