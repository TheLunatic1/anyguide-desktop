//! Works out what went wrong from what an AI service sent, and says it in one
//! plain sentence that tells the person what to do.
//!
//! The signs to look for, the waiting times and the redaction are ported from
//! FreeLLMAPI (error-classify.ts, base.ts and error-redaction.ts; MIT licence,
//! see THIRD-PARTY-NOTICES.md).

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::shorten;
use crate::keys::{Limit, Verdict};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    // About the key or the account.
    NeedsKey,
    Rejected,
    Suspended,
    NoCredit,
    DailyLimit,
    TooMany,
    /// The key is fine, but may not do this.
    NotAllowed,
    // About the service.
    Busy,
    Unreachable,
    Dropped,
    TooSlow,
    ModelGone,
    /// This PC cannot load the model.
    NoMemory,
    // About the request. Another AI may have the same problem.
    NoTools,
    TooLong,
    Refused,
    NotAnAi,
    /// It may not be used, because text must not leave this PC.
    KeptHere,
}

impl Kind {
    /// Trying the same thing once more, after a moment, may work.
    pub fn may_pass(self) -> bool {
        matches!(self, Self::Busy | Self::Dropped | Self::TooMany)
    }

    /// Another key of the same service may work.
    pub fn is_about_key(self) -> bool {
        matches!(
            self,
            Self::Rejected | Self::Suspended | Self::NoCredit | Self::DailyLimit | Self::TooMany
        )
    }

    /// The person should see it next to the key that was used.
    pub fn concerns_key(self) -> bool {
        use Kind::{Busy, Dropped, NotAllowed, TooSlow, Unreachable};
        self.is_about_key() || matches!(self, NotAllowed | Busy | Dropped | TooSlow | Unreachable)
    }

    /// Another AI can go on with the task.
    pub fn can_be_taken_over(self) -> bool {
        self.is_about_key()
            || matches!(
                self,
                Self::NeedsKey
                    | Self::NotAllowed
                    | Self::Busy
                    | Self::Unreachable
                    | Self::Dropped
                    | Self::TooSlow
                    | Self::ModelGone
                    | Self::NoMemory
                    | Self::KeptHere
            )
    }
}

/// Why an attempt failed. `Display` is for the person.
#[derive(Clone, Debug)]
pub struct Failure {
    pub kind: Kind,
    /// What happened and what to do, without any secrets.
    pub message: String,
    /// How long the service asked to wait.
    pub wait: Option<Duration>,
    /// Nothing if the server could not be asked at all.
    pub status: Option<u16>,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

impl Failure {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            wait: None,
            status: None,
        }
    }

    /// What this says about the key that was used.
    pub fn verdict(&self) -> Verdict {
        let reason = redact(&self.message);
        let limit = match self.kind {
            Kind::Rejected | Kind::Suspended => return Verdict::Rejected(reason),
            Kind::TooMany => Limit::TooMany,
            Kind::DailyLimit => Limit::Today,
            Kind::NoCredit => Limit::Credit,
            _ => return Verdict::Unsure(reason),
        };
        Verdict::Limited {
            limit,
            wait: self.wait,
            reason,
        }
    }
}

/// An answer that is not what was asked for.
pub struct Bad<'a> {
    /// The service, as the person knows it.
    pub who: &'a str,
    pub base: &'a str,
    pub key: Option<&'a str>,
    pub status: u16,
    pub retry_after: Option<&'a str>,
    pub body: &'a str,
}

pub fn explain(bad: &Bad) -> Failure {
    let json = serde_json::from_str::<Value>(bad.body).unwrap_or_default();
    let web_page = bad.body.trim_start().starts_with('<');
    let detail = detail(&json).unwrap_or_else(|| match json {
        // Some services answer with a few plain words.
        Value::Null if !web_page => bad.body.trim().into(),
        _ => String::new(),
    });
    // Some servers repeat the key when they reject it.
    let detail = match bad.key {
        Some(key) => detail.replace(key, "[key]"),
        None => detail,
    };
    // Codes and limits can be anywhere in the body.
    let signs = format!("{detail} {}", shorten(bad.body, 4_000)).to_lowercase();
    let status = match bad.status {
        200 => status_in_body(&json, &signs),
        status => status,
    };
    let kind = match classify(status, &signs) {
        Kind::Rejected if bad.key.is_none() => Kind::NeedsKey,
        Kind::NotAllowed if web_page => Kind::Busy,
        kind => kind,
    };
    let wait = bad
        .retry_after
        .and_then(retry_after)
        .or_else(|| wait_in_body(&json, &detail.to_lowercase()))
        .map(|wait| wait.min(Duration::from_secs(24 * 60 * 60)));
    let problem = problem(kind, bad, status, wait);
    let detail = redact(&detail);
    // For a rejected key the reply adds nothing, and may show part of it.
    let about_key = matches!(kind, Kind::Rejected | Kind::NeedsKey);
    Failure {
        kind,
        message: match detail.as_str() {
            "" => problem,
            _ if about_key => problem,
            detail => format!("{problem} ({detail})"),
        },
        wait,
        status: Some(bad.status),
    }
}

/// Each service puts its explanation somewhere else.
fn detail(json: &Value) -> Option<String> {
    let error = &json["error"];
    let places = [
        &error["message"],
        error,
        &json["message"],
        &json["detail"],
        &json["detail"]["message"],
        &json["detail"][0]["msg"],
        &json["title"],
        // Gemini puts everything in a list.
        &json[0]["error"]["message"],
    ];
    let texts = places.iter().filter_map(|place| place.as_str());
    let mut texts = texts.map(str::trim).filter(|text| !text.is_empty());
    texts.next().map(str::to_owned)
}

/// Some services say "200 OK" and put the error inside.
fn status_in_body(json: &Value, signs: &str) -> u16 {
    let code = json["error"]["code"].as_u64().unwrap_or(0);
    let has = |words: &[&str]| words.iter().any(|word| signs.contains(word));
    if (400..600).contains(&code) {
        code as u16
    } else if has(&["rate_limit", "rate limit", "too_many", "too many"]) {
        429
    } else if has(&["overload", "busy", "capacity", "unavailable"]) {
        503
    } else {
        502
    }
}

const CLOSED: [&str; 5] = [
    "suspended",
    "deactivated",
    "restricted",
    "banned",
    "been disabled",
];
const BAD_KEY: [&str; 7] = [
    "api key not valid",
    "valid api key",
    "api key expired",
    "api_key_invalid",
    "invalid api key",
    "invalid_api_key",
    "incorrect api key",
];
const UNPAID: [&str; 6] = [
    "payment required",
    "insufficient_quota",
    "insufficient credit",
    "insufficient balance",
    "insufficient user quota",
    "余额不足",
];
const DAILY: [&str; 6] = ["daily", "per day", "per_day", "per-day", "perday", "today"];
const USED_UP: [&str; 5] = ["allocation", "quota", "limit", "exhaust", "used up"];
const NO_TOOLS: [&str; 8] = [
    "support tool",
    "support function",
    "tools are not supported",
    "tools is not supported",
    "tool use is not supported",
    "tool calling is not supported",
    "function calling is not",
    "enable-auto-tool-choice",
];
const TOO_LONG: [&str; 17] = [
    "context_length",
    "context length",
    "context window",
    "context size",
    "contextwindowexceeded",
    "prompt is too long",
    "input is too long",
    "input token count",
    "longer than the max",
    "maximum number of tokens",
    "request too large",
    "request is too large",
    "payload too large",
    "request entity too large",
    "request body too large",
    "content too large",
    "exceeds max length",
];
const NO_MODEL: [&str; 12] = [
    "model not found",
    "model_not_found",
    "no model found",
    "unknown model",
    "no such model",
    "no endpoints found",
    "not a valid model",
    "invalid model",
    "not supported for chat completions",
    "decommissioned",
    "end of life",
    "has been deprecated",
];

fn classify(status: u16, signs: &str) -> Kind {
    let has = |words: &[&str]| words.iter().any(|word| signs.contains(word));
    let client = (400..500).contains(&status);
    let account = has(&["account", "organization", "organisation", "user has been"]);
    if matches!(status, 400 | 401 | 403) && account && has(&CLOSED) {
        return Kind::Suspended;
    }
    if status == 401 || (matches!(status, 400 | 403) && has(&BAD_KEY)) {
        return Kind::Rejected;
    }
    if status == 402 || has(&UNPAID) {
        return Kind::NoCredit;
    }
    if status == 429 {
        let signs = without_advertising(signs);
        let daily = DAILY.iter().any(|word| signs.contains(word));
        return match daily && has(&USED_UP) {
            true => Kind::DailyLimit,
            false => Kind::TooMany,
        };
    }
    // Groq: the model wrote a call that could not be read. It may do better.
    if status == 400 && signs.contains("tool_use_failed") {
        return Kind::Busy;
    }
    if client && has(&NO_TOOLS) {
        return Kind::NoTools;
    }
    if status == 413 || has(&TOO_LONG) {
        return Kind::TooLong;
    }
    let missing = signs.contains("model") && has(&["does not exist", "doesn't exist"]);
    if matches!(status, 404 | 410) || (client && (missing || has(&NO_MODEL))) {
        return Kind::ModelGone;
    }
    match status {
        403 => Kind::NotAllowed,
        // NVIDIA reports its own problems as bad requests.
        400 if signs.contains("degraded") => Kind::Busy,
        408 | 409 | 425 | 500.. => Kind::Busy,
        405 => Kind::NotAnAi,
        _ => Kind::Refused,
    }
}

/// "Upgrade to our best plan today" says nothing about a limit for today.
fn without_advertising(signs: &str) -> String {
    let mut clean = signs.to_owned();
    while let Some(start) = clean.find("upgrade to ") {
        let sentence = clean[start..].find(['.', '?', '!']);
        let end = sentence.map_or(clean.len(), |end| start + end);
        clean.replace_range(start..end, "");
    }
    clean
}

fn problem(kind: Kind, bad: &Bad, status: u16, wait: Option<Duration>) -> String {
    let who = bad.who;
    let again = |usual: &str| wait.map_or(usual.into(), in_words);
    match kind {
        Kind::NeedsKey => format!("{who} needs an API key; add one in the settings"),
        Kind::Rejected => format!(
            "{who} did not accept your API key; check that it is complete, or add a new one in \
             the settings"
        ),
        Kind::Suspended => {
            format!("{who} has closed or paused your account; sign in on its website to see why")
        }
        Kind::NoCredit => format!(
            "there is no credit left on your account at {who}; add some on its website, or \
             choose another AI in the settings"
        ),
        Kind::DailyLimit => format!(
            "today's limit at {who} is used up; try again {}, or choose another AI in the \
             settings",
            again("tomorrow")
        ),
        Kind::TooMany => format!(
            "{who} is getting too many requests, or your limit is reached; try again {}",
            again("in a few minutes")
        ),
        Kind::NotAllowed => format!(
            "your API key is not allowed to do this at {who}; choose another model in the \
             settings, or change what the key may do on its website"
        ),
        Kind::Busy => format!("{who} has a problem right now; try again later"),
        Kind::ModelGone => format!(
            "{who} does not know this AI model or address; choose another model in the settings"
        ),
        Kind::NoTools => "this AI model cannot use tools, which AnyGuide needs; choose another \
                          one in the settings"
            .into(),
        Kind::TooLong => "there is too much text for this AI model; start a new task, or raise \
                          the context length if the model runs on your PC"
            .into(),
        Kind::NotAnAi => not_an_ai(bad.base),
        _ => format!(
            "{who} refused the request (HTTP {status}); try again, or choose another model in \
             the settings"
        ),
    }
}

pub fn not_an_ai(base: &str) -> String {
    format!("the server at {base} did not answer like an AI model; check the address")
}

/// "in 5 minutes"
fn in_words(wait: Duration) -> String {
    let seconds = wait.as_secs();
    let (count, unit) = match seconds {
        0..60 => return "in a minute".into(),
        60..3600 => (seconds.div_ceil(60), "minute"),
        _ => (seconds.div_ceil(3600), "hour"),
    };
    let s = if count == 1 { "" } else { "s" };
    format!("in {count} {unit}{s}")
}

/// The header can hold seconds or a date.
fn retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse() {
        return Duration::try_from_secs_f64(seconds).ok();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(Duration::from_secs(http_date(value)?).saturating_sub(now))
}

/// Reads "Wed, 21 Oct 2026 07:28:00 GMT" as seconds since 1970.
fn http_date(text: &str) -> Option<u64> {
    const NAMES: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut words = text.split_once(", ")?.1.split_whitespace();
    let day: i64 = words.next()?.parse().ok()?;
    let month = NAMES.find(words.next()?)? as i64 / 3 + 1;
    let year: i64 = words.next()?.parse().ok()?;
    let mut time = words.next()?.split(':').map(|n| n.parse::<i64>().ok());
    let seconds = time.next()?? * 3600 + time.next()?? * 60 + time.next()??;
    // Counted in years that begin in March, so that a leap day comes last.
    let (y, m) = match month {
        1 | 2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468;
    (days * 86_400 + seconds).try_into().ok()
}

/// A time that the service put in its reply instead of the header.
fn wait_in_body(json: &Value, detail: &str) -> Option<Duration> {
    if let Some(wait) = wait_field(json, 0) {
        return Some(wait);
    }
    // "Please try again in 1m26.4s", "Please retry in 17.5s"
    let starts = ["try again in ", "retry in ", "retry after "];
    let rest = starts.iter().find_map(|s| Some(detail.split_once(s)?.1))?;
    spoken(rest)
}

fn wait_field(value: &Value, depth: u8) -> Option<Duration> {
    let seconds = |n: f64| Duration::try_from_secs_f64(n).ok();
    let read = |value: &Value| match value {
        Value::Number(n) => seconds(n.as_f64()?),
        Value::String(text) => match text.parse() {
            Ok(n) => seconds(n),
            Err(_) => spoken(&text.to_lowercase()),
        },
        _ => None,
    };
    match value {
        _ if depth > 6 => None,
        Value::Object(fields) => fields.iter().find_map(|(name, value)| {
            let name = name.to_lowercase().replace(['_', '-'], "");
            match name.as_str() {
                "retrydelay" | "retryafter" | "retryafterseconds" => read(value),
                _ => wait_field(value, depth + 1),
            }
        }),
        Value::Array(list) => list.iter().find_map(|v| wait_field(v, depth + 1)),
        _ => None,
    }
}

/// Adds up the parts at the start of "1h2m3.5s", "250ms" or "5 minutes".
fn spoken(text: &str) -> Option<Duration> {
    let (mut rest, mut total) = (text, None);
    loop {
        rest = rest.trim_start();
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
        let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
        let after = after.trim_start();
        let end = after.find(|c: char| !c.is_ascii_alphabetic());
        let (unit, after) = after.split_at(end.unwrap_or(after.len()));
        let size = match unit {
            "ms" => 0.001,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.,
            "h" | "hour" | "hours" => 3600.,
            "d" | "day" | "days" => 86_400.,
            _ => break,
        };
        let Ok(number) = number.parse::<f64>() else {
            break;
        };
        total = Some(total.unwrap_or(0.) + number * size);
        rest = after;
    }
    Duration::try_from_secs_f64(total?).ok()
}

/// Takes out everything that looks like a key or an address, and keeps the
/// text short. What is left can be shown and saved.
pub fn redact(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let in_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let ends_value = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']');
    let ends_url = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')');
    let mut clean = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(in_word) {
        clean += &rest[..start];
        rest = &rest[start..];
        let (word, after) = rest.split_at(rest.find(|c| !in_word(c)).unwrap_or(rest.len()));
        let lower = word.to_ascii_lowercase();
        rest = after;
        if matches!(lower.as_str(), "http" | "https") && after.starts_with("://") {
            clean += "[redacted-url]";
            rest = &after[after.find(ends_url).unwrap_or(after.len())..];
        } else if lower == "bearer" && after.starts_with(' ') {
            clean += word;
            clean += " [redacted]";
            let after = &after[1..];
            let in_token = |c: char| in_word(c) || matches!(c, '.' | '~' | '+' | '/' | '=');
            rest = &after[after.find(|c| !in_token(c)).unwrap_or(after.len())..];
        } else if is_label(&lower)
            && let Some(value) = value_after(after)
        {
            clean += word;
            clean += &after[..after.len() - value.len()];
            rest = value;
            if !value.to_ascii_lowercase().starts_with("bearer ") {
                clean += "[redacted]";
                rest = &value[value.find(ends_value).unwrap_or(value.len())..];
            }
        } else if let Some(end) = signed_token(word, after) {
            clean += "[redacted-token]";
            rest = &after[end..];
        } else {
            clean += hidden(word).unwrap_or(word);
        }
    }
    shorten(&(clean + rest), 240)
}

/// Names that are followed by a secret, as in `"api_key": "..."`.
fn is_label(word: &str) -> bool {
    let word = word.replace('-', "_");
    let labels = ["api_key", "apikey", "token", "secret", "authorization"];
    labels.contains(&word.as_str()) || word.ends_with("_api_key") || word.ends_with("_token")
}

/// What comes after a sign such as ":" or "=", with its quotes left out.
fn value_after(text: &str) -> Option<&str> {
    let quotes = ['"', '\''];
    let sign = text.trim_start_matches(quotes).trim_start();
    let value = sign.strip_prefix([':', '='])?.trim_start();
    let value = value.strip_prefix(quotes).unwrap_or(value);
    (!value.is_empty()).then_some(value)
}

/// Where a token of three long parts with dots between them ends.
fn signed_token(word: &str, after: &str) -> Option<usize> {
    let in_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let mut end = 0;
    for _ in 0..2 {
        let part = after[end..].strip_prefix('.')?;
        let length = part.find(|c| !in_word(c)).unwrap_or(part.len());
        end += 1 + (length >= 20).then_some(length)?;
    }
    (word.len() >= 20).then_some(end)
}

fn hidden(word: &str) -> Option<&'static str> {
    let starts = [
        "sk-",
        "gsk_",
        "freellmapi-",
        "xai-",
        "hf_",
        "nvapi-",
        "csk-",
    ];
    let known = starts.iter().any(|s| word.starts_with(s)) && word.len() >= 11;
    if known || (word.starts_with("AIza") && word.len() >= 24) {
        return Some("[redacted-key]");
    }
    // Names of models can be long as well, but they are made of short parts.
    let dense = word.split(['-', '_']).any(|part| part.len() >= 32);
    let hex = |c: char| c.is_ascii_hexdigit() || c == '-';
    let id = word.len() >= 32 && word.chars().all(hex);
    (dense || id).then_some("[redacted-token]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad(status: u16, body: &str) -> Failure {
        explain(&Bad {
            who: "Demo",
            base: "https://example.com/v1",
            key: Some("secret-key"),
            status,
            retry_after: None,
            body,
        })
    }

    /// Wraps a message the way most services do.
    fn says(message: &str) -> String {
        serde_json::json!({ "error": { "message": message } }).to_string()
    }

    #[test]
    fn real_error_texts_are_understood() {
        use Kind::*;
        let gemini_key = r#"[{"error":{"code":400,"message":"Please pass a valid API key."}}]"#;
        let gemini_day = r#"{"error":{"message":"You exceeded your current quota","details":
            [{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}}"#;
        let no_credit = r#"{"error":{"code":"insufficient_quota","message":"You exceeded it"}}"#;
        let token = r#"{"code":30014,"message":"Token is invalid."}"#;
        let extra = r#"{"detail":[{"msg":"Extra inputs are not permitted"}]}"#;
        let pay = r#"{"error":{"code":402,"message":"Pay first"}}"#;
        for (status, body, kind) in [
            (401, "Missing API key", Rejected),
            (401, token, Rejected),
            (400, gemini_key, Rejected),
            (400, &says("API key not valid. Try another."), Rejected),
            (
                400,
                r#"{"error":"Incorrect API key provided: ab***yz."}"#,
                Rejected,
            ),
            (403, &says("Invalid API Key"), Rejected),
            (400, &says("Organization has been restricted."), Suspended),
            (403, &says("Your account has been suspended"), Suspended),
            (
                403,
                &says("You do not have access to this model"),
                NotAllowed,
            ),
            (403, "<html>Just a moment...</html>", Busy),
            (402, "", NoCredit),
            (429, no_credit, NoCredit),
            (400, &says("Insufficient Balance"), NoCredit),
            (
                429,
                &says("Rate limit reached on requests per minute"),
                TooMany,
            ),
            (
                429,
                &says("Limit reached on tokens per day (TPD): 100000"),
                DailyLimit,
            ),
            (429, gemini_day, DailyLimit),
            (
                429,
                &says("Rate limit reached. Upgrade to our best tier today"),
                TooMany,
            ),
            (413, "", TooLong),
            (
                400,
                &says("This model's maximum context length is 8192"),
                TooLong,
            ),
            (400, &says("prompt is too long: 210000 tokens"), TooLong),
            (500, r#"{"error":"exceeds context size"}"#, TooLong),
            (404, &says("model demo missing"), ModelGone),
            (
                400,
                &says("The model `demo` has been decommissioned"),
                ModelGone,
            ),
            (400, &says("The model `demo` does not exist"), ModelGone),
            (
                404,
                &says("No endpoints found that support tool use."),
                NoTools,
            ),
            (400, r#"{"error":"demo does not support tools"}"#, NoTools),
            (
                400,
                r#"{"detail":"DEGRADED function cannot be invoked"}"#,
                Busy,
            ),
            (400, r#"{"error":{"code":"tool_use_failed"}}"#, Busy),
            (422, extra, Refused),
            (503, "", Busy),
            (529, "", Busy),
            (405, "", NotAnAi),
            (200, &says("Model is overloaded"), Busy),
            (200, &says("rate_limit hit"), TooMany),
            (200, pay, NoCredit),
        ] {
            let failure = bad(status, body);
            assert_eq!(failure.kind, kind, "{status} {body}");
            assert!(!failure.message.contains("***"));
        }
    }

    #[test]
    fn every_problem_says_what_to_do() {
        for (status, body) in [
            (400, "api key expired"),
            (401, ""),
            (402, ""),
            (403, "account suspended"),
            (403, "{}"),
            (404, ""),
            (405, ""),
            (413, ""),
            (422, ""),
            (429, ""),
            (429, "daily limit"),
            (500, ""),
            (301, ""),
        ] {
            let text = bad(status, body).message;
            let says = [
                "try again",
                "settings",
                "website",
                "start a new task",
                "check",
            ];
            assert!(says.iter().any(|s| text.contains(s)), "{text}");
            assert!(!text.trim_end_matches('.').contains(". "), "{text}");
        }
    }

    #[test]
    fn waiting_times_are_found_wherever_they_are() {
        let seconds = |body: &str| bad(429, body).wait.map(|w| w.as_secs_f64());
        for (body, expected) in [
            (says("Please try again in 1m26.5s."), 86.5),
            (says("Please retry in 17.25s."), 17.25),
            (says("Try again in 250ms"), 0.25),
            (says("Try again in 5 minutes"), 300.),
            (
                r#"{"error":{"details":[{"retryDelay":"17s"}]}}"#.into(),
                17.,
            ),
            (r#"{"error":{"x":{"retry_after_seconds":9}}}"#.into(), 9.),
            (says("Try again in 900 hours"), 86_400.),
        ] {
            assert_eq!(seconds(&body), Some(expected), "{body}");
        }
        assert_eq!(seconds(&says("Try again in a bit")), None);
        assert_eq!(retry_after("1.5"), Some(Duration::from_millis(1500)));
        assert_eq!(retry_after("-3"), None);
        assert_eq!(http_date("Thu, 01 Jan 1970 00:01:00 GMT"), Some(60));
        let leap_day = http_date("Thu, 29 Feb 2024 00:00:00 GMT");
        assert_eq!(leap_day, Some(1_709_164_800));
        // A time that has passed means: now.
        let past = retry_after("Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(past, Some(Duration::ZERO));
        assert_eq!(in_words(Duration::from_secs(86)), "in 2 minutes");
        assert_eq!(in_words(Duration::from_secs(3600)), "in 1 hour");
    }

    /// Includes the cases of FreeLLMAPI's error-redaction and health-error tests.
    #[test]
    fn secrets_and_addresses_are_taken_out() {
        let signed = ["abcdefghij0123456789"; 3].join(".");
        for (text, expected) in [
            (
                "Bearer secret-token-value-1234567890 failed at https://api.example.test/models",
                "Bearer [redacted] failed at [redacted-url]",
            ),
            (r#"{"api_key": "abc123"}"#, r#"{"api_key": "[redacted]"}"#),
            (
                r#"{"token":"abc123","n":1}"#,
                r#"{"token":"[redacted]","n":1}"#,
            ),
            ("api_key=abc123, next", "api_key=[redacted], next"),
            ("secret = abc123 next", "secret = [redacted] next"),
            (
                "Authorization: Bearer abc123",
                "Authorization: Bearer [redacted]",
            ),
            (
                "key sk-abcdefgh12345678 is bad",
                "key [redacted-key] is bad",
            ),
            ("(gsk_abcdefgh12345678).", "([redacted-key])."),
            ("0123456789abcdefghijklmnopqrstuv!", "[redacted-token]!"),
            (&format!("got {signed}."), "got [redacted-token]."),
            (
                "id 123e4567-e89b-12d3-a456-426614174000",
                "id [redacted-token]",
            ),
            (
                "see (https://example.com/x?key=1).",
                "see ([redacted-url]).",
            ),
            ("two\n  lines", "two lines"),
        ] {
            assert_eq!(redact(text), expected);
        }
        for plain in [
            "Demo key validation failed (HTTP 401): token expired",
            "max tokens: 4096 reached",
            "The model meta-llama/llama-4-maverick-17b-128e-instruct is busy.",
            "Sorry... try again at 10:30",
            "এই মডেলটি নেই",
        ] {
            assert_eq!(redact(plain), plain);
        }
        assert!(redact(&"word ".repeat(200)).chars().count() <= 241);
    }

    #[test]
    fn a_failure_says_what_it_means_for_the_key() {
        assert!(matches!(bad(401, "").verdict(), Verdict::Rejected(_)));
        assert!(matches!(bad(403, "{}").verdict(), Verdict::Unsure(_)));
        assert!(matches!(bad(503, "").verdict(), Verdict::Unsure(_)));
        let limit = |status| match bad(status, "").verdict() {
            Verdict::Limited { limit, .. } => limit,
            other => panic!("{other:?}"),
        };
        assert_eq!(limit(402), Limit::Credit);
        assert_eq!(limit(429), Limit::TooMany);
    }
}
