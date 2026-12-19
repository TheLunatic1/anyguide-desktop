//! Talks JSON to an AI provider and explains problems in plain words.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use ureq::http::Uri;
use ureq::tls::TlsConfig;

use super::trouble::{self, Bad, Failure, Kind};

/// Long, because a local model may first have to load from disk.
const ANSWER_TIME: Duration = Duration::from_secs(300);
const CONNECT_TIME: Duration = Duration::from_secs(10);
/// A service that asks for more time than this is not asked again by itself.
const LONGEST_WAIT: Duration = Duration::from_secs(30);
const USUAL_WAIT: Duration = Duration::from_secs(2);
/// How quickly the stop button is noticed.
const TICK: Duration = Duration::from_millis(50);

/// The person pressed stop while a request was open.
#[derive(Debug)]
pub struct Stopped;

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("stopped")
    }
}

impl std::error::Error for Stopped {}

#[derive(Clone)]
pub struct Server {
    /// What the person calls it.
    name: String,
    base: String,
    headers: Vec<(&'static str, String)>,
    key: Option<String>,
    local: bool,
    agent: ureq::Agent,
}

struct Answer {
    status: u16,
    retry_after: Option<String>,
    body: String,
}

impl Server {
    /// `key_header` turns the key into the header this provider expects.
    pub fn new(
        base: &str,
        key: Option<String>,
        key_header: fn(&str) -> (&'static str, String),
    ) -> Result<Self> {
        let base = base.trim().trim_end_matches('/').to_owned();
        let uri: Uri = base
            .parse()
            .ok()
            .context("the AI server address is not valid")?;
        let https = uri.scheme_str() == Some("https");
        if !https && uri.scheme_str() != Some("http") {
            bail!("the AI server address must start with http:// or https://");
        }
        let local = uri.host().is_some_and(is_local);
        if key.is_some() && !https && !local {
            bail!(
                "AnyGuide will not send your API key over an unencrypted connection; use an \
                 https:// address, or remove the key if this server does not need one"
            );
        }
        // Deprecated only for lacking post-quantum algorithms. The suggested
        // replacement, aws-lc, is a C library that needs extra build tools.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .unversioned_rustls_crypto_provider(crypto.into())
            .build();
        let mut agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            // A redirect could carry the key to another server.
            .max_redirects(0)
            .timeout_connect(Some(CONNECT_TIME))
            .timeout_global(Some(ANSWER_TIME));
        if local {
            // A system proxy must never see what a local model is sent.
            agent = agent.proxy(None);
        }
        Ok(Self {
            name: "the AI service".into(),
            base,
            headers: key.iter().map(|key| key_header(key)).collect(),
            key,
            local,
            agent: agent.build().into(),
        })
    }

    pub fn with_header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn is_local(&self) -> bool {
        self.local
    }

    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }

    /// The same server without the end of its address, if it ends like that.
    pub fn without_path(&self, path: &str) -> Option<Self> {
        let base = self.base.strip_suffix(path)?.to_owned();
        Some(Self {
            base,
            ..self.clone()
        })
    }

    /// Asks once. The error is `Stopped` or a `Failure`.
    pub fn get(&self, path: &str, stop: &AtomicBool) -> Result<Value> {
        self.attempt(path, None, stop)
    }

    /// Asks once. The error is `Stopped` or a `Failure`.
    pub fn post(&self, path: &str, body: &Value, stop: &AtomicBool) -> Result<Value> {
        self.attempt(path, Some(body.to_string()), stop)
    }

    fn attempt(&self, path: &str, body: Option<String>, stop: &AtomicBool) -> Result<Value> {
        #[cfg(test)]
        assert!(self.local, "a test must never ask a real service");
        let (agent, headers) = (self.agent.clone(), self.headers.clone());
        let url = format!("{}{path}", self.base);
        let (sender, receiver) = mpsc::channel();
        // A model can take minutes to answer. On its own thread, the request
        // can be left behind as soon as the person presses stop.
        thread::spawn(move || sender.send(exchange(&agent, &url, &headers, body)));
        loop {
            if stop.load(Ordering::Relaxed) {
                bail!(Stopped);
            }
            match receiver.recv_timeout(TICK) {
                Ok(Ok(answer)) => return Ok(self.read(answer)?),
                Ok(Err(error)) => bail!(self.explain(error)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => bail!("the request to the AI model failed"),
            }
        }
    }

    fn read(&self, answer: Answer) -> Result<Value, Failure> {
        let bad = Bad {
            who: &self.name,
            base: &self.base,
            key: self.key.as_deref(),
            status: answer.status,
            retry_after: answer.retry_after.as_deref(),
            body: &answer.body,
        };
        if answer.status != 200 {
            return Err(trouble::explain(&bad));
        }
        let failure = |kind, message: String| {
            Err(Failure {
                status: Some(200),
                ..Failure::new(kind, message)
            })
        };
        match serde_json::from_str::<Value>(&answer.body) {
            Ok(body) if only_an_error(&body) => Err(trouble::explain(&bad)),
            Ok(body) => Ok(body),
            Err(_) if answer.body.trim_start().starts_with(['{', '[']) => failure(
                Kind::Dropped,
                format!("the answer from {} broke off; try again", self.name),
            ),
            Err(_) if answer.body.trim().is_empty() => failure(
                Kind::Dropped,
                format!("{} sent an empty answer; try again", self.name),
            ),
            Err(_) => failure(Kind::NotAnAi, trouble::not_an_ai(&self.base)),
        }
    }

    fn explain(&self, error: ureq::Error) -> Failure {
        use ureq::{Error, Timeout};
        let unreachable = match &error {
            Error::HostNotFound | Error::ConnectionFailed => true,
            Error::Timeout(Timeout::Connect | Timeout::Resolve) => true,
            Error::Io(e) => e.kind() == io::ErrorKind::ConnectionRefused,
            _ => false,
        };
        if unreachable && self.local {
            let message = format!(
                "no AI model is running at {}. Start Ollama or LM Studio and try again, or \
                 choose another AI in the settings. Ollama is free: https://ollama.com",
                self.base
            );
            Failure::new(Kind::Unreachable, message)
        } else if unreachable {
            let message = format!(
                "could not reach {}; check your internet connection",
                self.base
            );
            Failure::new(Kind::Unreachable, message)
        } else if matches!(error, Error::Timeout(_)) {
            let message = "the AI model took too long to answer; try again, or use a smaller model";
            Failure::new(Kind::TooSlow, message)
        } else {
            let error = trouble::redact(&error.to_string());
            let message = format!("the connection to the AI model failed; try again ({error})");
            Failure::new(Kind::Dropped, message)
        }
    }
}

/// How long to wait before the same question may be asked once more, if that
/// makes sense at all.
pub fn pause(failure: &Failure) -> Option<Duration> {
    let wait = failure.wait.unwrap_or(USUAL_WAIT);
    (failure.kind.may_pass() && wait <= LONGEST_WAIT).then_some(wait)
}

/// Waits, unless stop is pressed.
pub fn sleep(wait: Duration, stop: &AtomicBool) -> Result<()> {
    let started = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            bail!(Stopped);
        }
        let Some(left) = wait.checked_sub(started.elapsed()) else {
            return Ok(());
        };
        thread::sleep(left.min(TICK));
    }
}

/// Asks once more if the problem may pass by itself.
pub fn twice<T>(stop: &AtomicBool, mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    let error = match ask() {
        Ok(answer) => return Ok(answer),
        Err(error) => error,
    };
    match error.downcast_ref().and_then(pause) {
        Some(wait) => sleep(wait, stop).and_then(|()| ask()),
        None => Err(error),
    }
}

/// Some services report errors inside an answer that says it is fine.
fn only_an_error(body: &Value) -> bool {
    let answer = ["choices", "content", "message", "data", "models"];
    body.get("error").is_some_and(|e| !e.is_null()) && answer.iter().all(|key| body[*key].is_null())
}

fn exchange(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(&'static str, String)],
    body: Option<String>,
) -> Result<Answer, ureq::Error> {
    let mut answer = match body {
        Some(body) => {
            let mut request = agent.post(url).header("content-type", "application/json");
            for (name, value) in headers {
                request = request.header(*name, value);
            }
            request.send(body)?
        }
        None => {
            let mut request = agent.get(url);
            for (name, value) in headers {
                request = request.header(*name, value);
            }
            request.call()?
        }
    };
    let retry_after = answer.headers().get("retry-after");
    Ok(Answer {
        status: answer.status().as_u16(),
        retry_after: retry_after.and_then(|v| Some(v.to_str().ok()?.to_owned())),
        body: answer.body_mut().read_to_string()?,
    })
}

fn is_local(host: &str) -> bool {
    let address = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
    host.eq_ignore_ascii_case("localhost") || address.is_ok_and(|a| a.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(base: &str, key: Option<&str>) -> Result<Server> {
        Server::new(base, key.map(str::to_owned), |key| {
            ("x-api-key", key.into())
        })
    }

    #[test]
    fn keys_never_travel_unencrypted() {
        assert!(server("http://example.com/v1", Some("secret")).is_err());
        assert!(server("http://localhost.example.com", Some("secret")).is_err());
        assert!(server("http://localhost@example.com", Some("secret")).is_err());
        assert!(server("https://example.com/v1", Some("secret")).is_ok());
        assert!(server("http://localhost:1234/v1", Some("secret")).is_ok());
        assert!(server("http://192.168.0.5:11434/v1", None).is_ok());
    }

    #[test]
    fn knows_this_pc() {
        for (base, local) in [
            ("http://127.0.0.1:11434/v1", true),
            ("http://[::1]:11434/v1", true),
            ("http://LOCALHOST", true),
            ("https://example.com", false),
        ] {
            assert_eq!(server(base, None).unwrap().is_local(), local, "{base}");
        }
        assert!(server("127.0.0.1:11434", None).is_err());
    }

    fn failure(status: u16, body: &str) -> Failure {
        let server = server("https://example.com", Some("secret")).unwrap();
        let answer = Answer {
            status,
            retry_after: None,
            body: body.into(),
        };
        server.read(answer).expect_err("a failure")
    }

    #[test]
    fn problems_are_explained_without_the_key() {
        for (status, body, expected) in [
            (401, r#"{"error":{"message":"bad key sec***"}}"#, "API key"),
            (402, "", "no credit"),
            (
                429,
                r#"{"error":{"code":"insufficient_quota"}}"#,
                "no credit",
            ),
            (
                404,
                r#"{"error":{"message":"model demo missing"}}"#,
                "model demo missing",
            ),
            (400, r#"{"error":"bad request by secret"}"#, "bad request"),
            (
                400,
                r#"{"error":"demo does not support tools"}"#,
                "choose another",
            ),
            (
                500,
                r#"{"error":"exceeds context size"}"#,
                "start a new task",
            ),
            (200, "<html>", "check the address"),
            (301, "", "HTTP 301"),
        ] {
            let failure = failure(status, body);
            let message = failure.to_string();
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains("sec***") && !message.contains("secret"));
            assert!(pause(&failure).is_none(), "{status} should not be retried");
        }
        assert!(pause(&failure(529, "")).is_some());
        assert!(pause(&failure(200, "{\"choices\": [")).is_some());
        assert!(pause(&failure(200, "")).is_some());
        assert!(pause(&failure(200, r#"{"error":"overloaded"}"#)).is_some());
    }

    #[test]
    fn a_long_wait_is_left_to_the_person() {
        let mut failure = failure(429, "");
        assert_eq!(pause(&failure), Some(USUAL_WAIT));
        failure.wait = Some(Duration::from_secs(31));
        assert_eq!(pause(&failure), None);
    }

    #[test]
    fn an_answer_with_a_note_about_an_error_is_still_an_answer() {
        let server = server("https://example.com", None).unwrap();
        let answer = Answer {
            status: 200,
            retry_after: None,
            body: r#"{"choices":[{}],"error":null}"#.into(),
        };
        assert!(server.read(answer).is_ok());
    }
}
