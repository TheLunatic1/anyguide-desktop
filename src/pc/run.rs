//! Running a command, and opening things with the program Windows uses for them.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::{AssocIsDangerous, IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use super::files::Guard;
use crate::act::Stop;

/// More than this nobody can judge in a dialog.
const MAX_COMMAND: usize = 2000;
/// In bytes, for each of output and errors.
const MAX_OUTPUT: usize = 8000;
pub const MAX_SECONDS: u64 = 300;

/// Makes Windows start programs with the person's own rights instead of
/// asking to run them as administrator.
const AS_INVOKER: (&str, &str) = ("__COMPAT_LAYER", "RunAsInvoker");

const NEEDS_ADMIN: &[&str] = &["runas", "sudo"];
const SAVED_PASSWORDS: &[&str] = &[
    "anyguide",
    r"microsoft\credentials",
    r"microsoft\protect",
    r"microsoft\vault",
    "cmdkey",
    "vaultcmd",
    "credentialmanager",
    "passwordvault",
    "credread",
    "protecteddata",
];
/// Ways to run text that the dialog would not show.
const HIDDEN: &[&str] = &["encodedcommand", "-enc ", "-ec ", "frombase64string"];

/// For the whole program, once, before it has other threads.
pub fn stay_unelevated() {
    // Safe only while nothing else reads the environment, hence at the start.
    unsafe { std::env::set_var(AS_INVOKER.0, AS_INVOKER.1) };
}

/// Tests skip this check, because test machines such as CI often run as
/// administrator; the check itself is one Windows call.
fn runs_as_admin() -> bool {
    !cfg!(test) && unsafe { IsUserAnAdmin() }.as_bool()
}

/// Refuses what must not run even if the person says yes, because they could
/// not know what it does. Words can be disguised, so this is a help, not a
/// wall: the dialog showing the exact command is what protects.
pub fn check_command(command: &str, guard: &Guard) -> Result<()> {
    super::check_plain(command)?;
    if command.chars().count() > MAX_COMMAND {
        bail!("the command is longer than {MAX_COMMAND} characters; run it in smaller steps");
    }
    if runs_as_admin() {
        bail!(
            "AnyGuide was started as administrator, and it never runs commands with those rights"
        );
    }
    let text = command.to_lowercase().replace('/', "\\");
    let has = |words: &[&str]| words.iter().any(|word| has_word(&text, word));
    if has(NEEDS_ADMIN) {
        bail!(
            "this asks for administrator rights, which AnyGuide never does. Tell the person \
             how to do this step themselves"
        );
    }
    if has(SAVED_PASSWORDS) || guard.is_named_in(&text) {
        bail!("this names AnyGuide's own files or saved passwords, which AnyGuide does not touch");
    }
    if has(HIDDEN) {
        bail!("this hides what it runs, so the person cannot judge it; write the command openly");
    }
    Ok(())
}

/// Whether the word is there by itself, not as part of a longer one, so that
/// "pseudo" and "anyguide-desktop" pass.
fn has_word(text: &str, word: &str) -> bool {
    let joins = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        // Words that end in a sign, such as "-enc ", bring their own border.
        let open_end = word.ends_with(char::is_alphanumeric) && after.is_some_and(joins);
        !before.is_some_and(char::is_alphanumeric) && !open_end
    })
}

/// Runs one line in PowerShell and returns what it printed.
pub fn run(command: &str, folder: &Path, timeout: Duration, stop: &mut Stop) -> Result<String> {
    if !folder.is_dir() {
        bail!("\"{}\" is not a folder", folder.display());
    }
    let script = format!(
        "$ProgressPreference='SilentlyContinue';\
         [Console]::OutputEncoding=[Text.Encoding]::UTF8;{command}"
    );
    // Encoded, so that no quote or sign in it is read differently on the way.
    let wide: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut child = Command::new(powershell())
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(super::base64(&wide))
        .current_dir(folder)
        .env(AS_INVOKER.0, AS_INVOKER.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .context("PowerShell could not be started")?;
    // Whatever the command starts is in the job too, so all of it can be ended.
    let job = Job::around(&child);
    let output = collect(child.stdout.take().expect("piped"));
    let errors = collect(child.stderr.take().expect("piped"));

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let late = started.elapsed() > timeout;
        if late || stop.requested() {
            job.end();
            let _ = child.kill();
            let _ = child.wait();
            if !late {
                return Err(stop.stopped());
            }
            bail!(
                "the command did not finish in {} seconds and was ended. Until then:\n{}",
                timeout.as_secs(),
                printed(&output, &errors)
            );
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    // A program left running may keep the output open for ever.
    let waiting = Instant::now();
    let finished = || output.lock().unwrap().done && errors.lock().unwrap().done;
    while !finished() && waiting.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let code = status.code().unwrap_or(-1);
    Ok(format!("Exit code {code}.\n{}", printed(&output, &errors)))
}

/// The one that comes with Windows, not whatever else has that name.
fn powershell() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

#[derive(Default)]
struct Printed {
    kept: Vec<u8>,
    total: usize,
    done: bool,
}

/// Reads to the end, so the command never waits for its reader, but keeps
/// only the start.
fn collect(mut pipe: impl Read + Send + 'static) -> Arc<Mutex<Printed>> {
    let printed = Arc::new(Mutex::new(Printed::default()));
    let shared = printed.clone();
    std::thread::spawn(move || {
        let mut piece = [0u8; 4096];
        loop {
            let count = pipe.read(&mut piece).unwrap_or(0);
            let mut printed = shared.lock().unwrap();
            if count == 0 {
                printed.done = true;
                return;
            }
            let room = MAX_OUTPUT.saturating_sub(printed.kept.len());
            printed.kept.extend(&piece[..count.min(room)]);
            printed.total += count;
        }
    });
    printed
}

fn printed(output: &Mutex<Printed>, errors: &Mutex<Printed>) -> String {
    let show = |printed: &Mutex<Printed>| {
        let printed = printed.lock().unwrap();
        let mut text = String::from_utf8_lossy(&printed.kept).trim().to_string();
        if printed.total > printed.kept.len() {
            let (kept, total) = (printed.kept.len(), printed.total);
            text += &format!("\n[Cut off: these are the first {kept} of {total} bytes.]");
        }
        text
    };
    match (show(output), show(errors)) {
        (output, errors) if errors.is_empty() => output,
        (output, errors) => format!("{output}\nErrors:\n{errors}"),
    }
}

struct Job(Option<HANDLE>);

impl Job {
    fn around(child: &std::process::Child) -> Self {
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok();
        let process = HANDLE(child.as_raw_handle());
        Self(job.filter(|job| unsafe { AssignProcessToJobObject(*job, process) }.is_ok()))
    }

    fn end(&self) {
        if let Some(job) = self.0 {
            let _ = unsafe { TerminateJobObject(job, 1) };
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // Closing it ends nothing: an app the command opened stays open.
        if let Some(job) = self.0 {
            let _ = unsafe { CloseHandle(job) };
        }
    }
}

pub enum Target {
    Page(String),
    Path(PathBuf),
}

impl Target {
    pub fn parse(text: &str, guard: &Guard) -> Result<Self> {
        let text = text.trim();
        let Some((scheme, rest)) = text.split_once("://") else {
            return Ok(Self::Path(guard.resolve(text)?));
        };
        super::check_plain(text)?;
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // A name before @ makes an address look like another site.
        let odd = text.contains([' ', '"', '\'', '`', '\\']) || host.contains('@');
        if !scheme.eq_ignore_ascii_case("https") || host.is_empty() || odd || text.len() > 2000 {
            bail!("only files, folders and plain https:// addresses can be opened, not \"{text}\"");
        }
        Ok(Self::Page(text.into()))
    }

    /// Whether opening it can do more than show it, as Windows itself judges
    /// when it warns about a downloaded file.
    pub fn can_run(&self) -> bool {
        let Self::Path(path) = self else {
            return true;
        };
        let kind = path.extension().filter(|_| !path.is_dir());
        kind.is_some_and(|kind| {
            let kind = HSTRING::from(format!(".{}", kind.to_string_lossy()));
            unsafe { AssocIsDangerous(&kind) }.as_bool()
        })
    }

    pub fn open(&self) -> Result<String> {
        let (what, folder) = match self {
            Self::Page(address) => (address.clone(), HSTRING::new()),
            Self::Path(path) if !path.exists() => bail!("\"{}\" does not exist", path.display()),
            Self::Path(path) => {
                let folder = path.parent().unwrap_or(path);
                (
                    path.display().to_string(),
                    HSTRING::from(folder.as_os_str()),
                )
            }
        };
        let (none, show) = (PCWSTR::null(), SW_SHOWNORMAL);
        let result =
            unsafe { ShellExecuteW(None, none, &HSTRING::from(&what), none, &folder, show) };
        // Windows answers with a number, and up to 32 they mean it failed.
        match result.0 as usize {
            33.. => Ok(format!("Opened {what}")),
            5 => bail!("Windows refused to open \"{what}\". {}", super::NO_ADMIN),
            31 => bail!("no program on this PC opens files like \"{what}\""),
            code => bail!("Windows could not open \"{what}\" (error {code})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::tests::Temp;
    use super::*;

    fn output(command: &str, temp: &Temp, seconds: u64) -> Result<String> {
        let timeout = Duration::from_secs(seconds);
        run(command, &temp.0, timeout, &mut Stop::default())
    }

    #[test]
    fn a_command_runs_in_its_folder_and_returns_what_it_printed() {
        let temp = Temp::new();
        let printed = output(
            "(Get-Location).Path; 'a \"quoted\" & <odd> $word'",
            &temp,
            30,
        );
        let printed = printed.unwrap();
        assert!(printed.starts_with("Exit code 0.\n"), "{printed}");
        assert!(printed.contains(&temp.0.display().to_string()), "{printed}");
        assert!(printed.contains("a \"quoted\" & <odd> $word"), "{printed}");

        let failed = output("Write-Error 'went wrong'; exit 3", &temp, 30).unwrap();
        assert!(failed.starts_with("Exit code 3.") && failed.contains("went wrong"));
    }

    #[test]
    fn a_command_gets_no_input_and_cannot_ask_for_any() {
        let temp = Temp::new();
        let printed = output("$typed = Read-Host 'Name'; \"got [$typed]\"", &temp, 30).unwrap();
        assert!(
            !printed.contains("got [") || printed.contains("got []"),
            "{printed}"
        );
    }

    #[test]
    fn long_output_is_cut_off_and_says_so() {
        let temp = Temp::new();
        let printed = output("'x' * 30000", &temp, 30).unwrap();
        assert!(printed.len() < MAX_OUTPUT + 200, "{}", printed.len());
        assert!(
            printed.contains("[Cut off: these are the first 8000 of 3000"),
            "{printed}"
        );
    }

    #[test]
    fn a_command_that_takes_too_long_is_ended_with_all_it_started() {
        let temp = Temp::new();
        let started = Instant::now();
        // The inner one would write the file after the outer one was ended. The
        // time is generous because PowerShell can take seconds to start on a
        // busy PC.
        let command = "'begun'; Start-Process powershell -WindowStyle Hidden -ArgumentList \
                       '-NoProfile','-Command','Start-Sleep 12; Set-Content late.txt 1'; \
                       Start-Sleep 60";
        let refused = output(command, &temp, 10).unwrap_err().to_string();
        assert!(
            refused.contains("did not finish in 10 seconds"),
            "{refused}"
        );
        assert!(refused.contains("begun"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_secs(6));
        assert!(
            !temp.0.join("late.txt").exists(),
            "something it started lived on"
        );
    }

    #[test]
    fn stop_ends_a_running_command() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let temp = Temp::new();
        let button = Arc::new(AtomicBool::new(false));
        let mut stop = Stop::default();
        stop.listen_to(button.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            button.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let refused = run(
            "Start-Sleep 60",
            &temp.0,
            Duration::from_secs(90),
            &mut stop,
        );
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("the person stopped this")
        );
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn commands_for_admin_rights_or_protected_places_are_refused() {
        let temp = Temp::new();
        let guard = Guard::of([temp.0.join("Own")]);
        let own = temp.path("own").to_uppercase().replace('\\', "/");
        for command in [
            "Start-Process cmd -Verb RunAs".to_string(),
            "sudo netsh winsock reset".into(),
            r"Get-Content $env:LOCALAPPDATA\AnyGuide\config.json".into(),
            r"dir $env:APPDATA\Microsoft\Credentials".into(),
            "cmdkey /list".into(),
            "[Windows.Security.Credentials.PasswordVault]::new().RetrieveAll()".into(),
            "powershell -EncodedCommand ZABpAHIA".into(),
            format!("type {own}/rules.json"),
            "echo one\necho two".into(),
            "echo \u{202e}dne".into(),
            format!("echo {}", "x".repeat(MAX_COMMAND)),
        ] {
            assert!(
                check_command(&command, &guard).is_err(),
                "{command} got through"
            );
        }
        for harmless in [
            "Get-ChildItem | Sort-Object Length",
            "Get-Content pseudocode.txt",
            r"Get-ChildItem C:\dev\anyguide-desktop\src",
        ] {
            assert!(check_command(harmless, &guard).is_ok(), "{harmless}");
        }
    }

    #[test]
    fn only_plain_https_addresses_and_real_paths_can_be_opened() {
        let temp = Temp::new();
        let guard = Guard::of([temp.0.join("Own")]);
        for refused in [
            "http://example.com",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings://privacy",
            "https://",
            "https://bank.example@evil.example/",
            "https://example.com/a b",
            "https://example.com/\" & calc",
            "shell:startup",
            "calc.exe",
            &temp.path("Own\\rules.json"),
        ] {
            assert!(
                Target::parse(refused, &guard).is_err(),
                "{refused} got through"
            );
        }
        let page = Target::parse("https://example.com/a?b=1#c", &guard).unwrap();
        assert!(
            matches!(page, Target::Page(_)) && page.can_run(),
            "pages always ask"
        );
    }

    #[test]
    fn windows_says_what_can_run() {
        let temp = Temp::new();
        let guard = Guard::of([]);
        let can_run = |name: &str| {
            let target = Target::parse(&temp.path(name), &guard).unwrap();
            target.can_run()
        };
        for name in [
            "a.exe", "a.bat", "a.cmd", "a.msi", "a.lnk", "a.vbs", "a.js", "a.scr", "A.EXE",
        ] {
            assert!(can_run(name), "{name}");
        }
        for name in ["a.txt", "a.png", "a.pdf", "a.docx", "a.mp3", "folder", "a"] {
            assert!(!can_run(name), "{name}");
        }
        std::fs::create_dir(temp.0.join("looks like.exe")).unwrap();
        assert!(!can_run("looks like.exe"), "a folder only opens");
    }
}
