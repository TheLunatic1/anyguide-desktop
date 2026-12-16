//! Talks JSON to an AI provider and explains problems in plain words.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use ureq::http::Uri;
use ureq::tls::TlsConfig;

use super::shorten;

/// Long, because a local model may first have to load from disk.
const ANSWER_TIME: Duration = Duration::from_secs(300);
const CONNECT_TIME: Duration = Duration::from_secs(10);
const LONGEST_WAIT: u64 = 30;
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
    base: String,
    headers: Vec<(&'static str, String)>,
    key: Option<String>,
    local: bool,
    agent: ureq::Agent,
}

struct Answer {
    status: u16,
    retry_after: Option<u64>,
    body: String,
}

/// Why an attempt failed, and how long to wait if trying again may help.
pub struct Failure {
    pub error: anyhow::Error,
    pub retry: Option<Duration>,
    /// Nothing if the server could not be asked at all.
    pub status: Option<u16>,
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

    pub fn base(&self) -> &str {
        &self.base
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

    /// Asks once. The outer error means stop was pressed.
    pub fn try_get(&self, path: &str, stop: &AtomicBool) -> Result<Result<Value, Failure>> {
        self.attempt(path, None, stop)
    }

    /// Asks once. The outer error means stop was pressed.
    pub fn try_post(
        &self,
        path: &str,
        body: &Value,
        stop: &AtomicBool,
    ) -> Result<Result<Value, Failure>> {
        self.attempt(path, Some(body.to_string()), stop)
    }

    pub fn get(&self, path: &str, stop: &AtomicBool) -> Result<Value> {
        self.send(path, None, stop)
    }

    pub fn post(&self, path: &str, body: &Value, stop: &AtomicBool) -> Result<Value> {
        self.send(path, Some(body.to_string()), stop)
    }

    /// Tries once more if the problem looks temporary.
    fn send(&self, path: &str, body: Option<String>, stop: &AtomicBool) -> Result<Value> {
        let failure = match self.attempt(path, body.clone(), stop)? {
            Ok(value) => return Ok(value),
            Err(failure) => failure,
        };
        let Some(wait) = failure.retry else {
            return Err(failure.error);
        };
        let started = Instant::now();
        while started.elapsed() < wait {
            if stop.load(Ordering::Relaxed) {
                bail!(Stopped);
            }
            thread::sleep(TICK);
        }
        self.attempt(path, body, stop)?.map_err(|f| f.error)
    }

    /// The outer error means stop was pressed; the inner one is a failure.
    fn attempt(
        &self,
        path: &str,
        body: Option<String>,
        stop: &AtomicBool,
    ) -> Result<Result<Value, Failure>> {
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
                Ok(Ok(answer)) => return Ok(self.read(answer)),
                Ok(Err(error)) => return Ok(Err(self.explain(error))),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => bail!("the request to the AI model failed"),
            }
        }
    }

    fn read(&self, answer: Answer) -> Result<Value, Failure> {
        let body = serde_json::from_str::<Value>(&answer.body);
        if answer.status == 200 {
            return body.map_err(|_| Failure {
                error: anyhow!(
                    "the server at {} did not answer like an AI model; check the address",
                    self.base
                ),
                retry: None,
                status: Some(200),
            });
        }
        let body = body.unwrap_or_default();
        let error = &body["error"];
        let detail = error["message"].as_str().or(error.as_str()).unwrap_or("");
        // Some servers repeat the key when they reject it.
        let detail = match &self.key {
            Some(key) => detail.replace(key.as_str(), "[key]"),
            None => detail.into(),
        };
        let no_credit = answer.status == 402 || error["code"] == "insufficient_quota";
        // Servers report this with different statuses, but always name it.
        let too_long = answer.status == 413
            || (answer.status != 401 && detail.to_lowercase().contains("context"));
        let problem = match answer.status {
            _ if no_credit => {
                "your AI account has no credit left; add some, or use a free local model".into()
            }
            400 if detail.contains("support tool") => {
                "this AI model cannot use tools, which AnyGuide needs; choose another one in the \
                 settings"
                    .into()
            }
            _ if too_long => {
                "there is too much text for this AI model; start a new task, or raise the \
                 context length if the model runs on your PC"
                    .into()
            }
            401 if self.key.is_none() => {
                "this AI service needs an API key; add it in the settings".into()
            }
            401 => "the AI service did not accept your API key; enter it again".into(),
            403 => "your API key is not allowed to do this".into(),
            404 => "the AI server does not know this model or address; check the settings".into(),
            429 => "the AI service is getting too many requests, or your limit is reached; try \
                    again later"
                .into(),
            500.. => "the AI service has a problem right now; try again later".into(),
            status => format!("the AI service refused the request (HTTP {status})"),
        };
        // For a rejected key the reply adds nothing, and may show part of it.
        let error = match detail.trim() {
            detail if !detail.is_empty() && answer.status != 401 => {
                anyhow!("{problem} ({})", shorten(detail, 300))
            }
            _ => anyhow!(problem),
        };
        let temporary =
            !no_credit && !too_long && matches!(answer.status, 408 | 429 | 500 | 502..=504 | 529);
        let wait = Duration::from_secs(answer.retry_after.unwrap_or(2).min(LONGEST_WAIT));
        Err(Failure {
            error,
            retry: temporary.then_some(wait),
            status: Some(answer.status),
        })
    }

    fn explain(&self, error: ureq::Error) -> Failure {
        use ureq::{Error, Timeout};
        let unreachable = match &error {
            Error::HostNotFound | Error::ConnectionFailed => true,
            Error::Timeout(Timeout::Connect | Timeout::Resolve) => true,
            Error::Io(e) => e.kind() == io::ErrorKind::ConnectionRefused,
            _ => false,
        };
        let message = if unreachable && self.local {
            format!(
                "no AI model is running at {}. Start Ollama or LM Studio and try again, or \
                 choose another AI in the settings. Ollama is free: https://ollama.com",
                self.base
            )
        } else if unreachable {
            format!(
                "could not reach {}; check your internet connection",
                self.base
            )
        } else if matches!(error, Error::Timeout(_)) {
            "the AI model took too long to answer; try again, or use a smaller model".into()
        } else {
            format!("the connection to the AI model failed ({error})")
        };
        let dropped = matches!(error, Error::Io(_)) && !unreachable;
        Failure {
            error: anyhow!(message),
            retry: dropped.then_some(Duration::from_secs(1)),
            status: None,
        }
    }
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
        retry_after: retry_after.and_then(|v| v.to_str().ok()?.parse().ok()),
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
            let message = failure.error.to_string();
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains("sec***") && !message.contains("secret"));
            assert!(failure.retry.is_none(), "{status} should not be retried");
        }
        assert!(failure(529, "").retry.is_some());
    }
}
