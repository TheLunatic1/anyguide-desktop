//! AnyGuide: shows you how, or does it for you, anywhere on your desktop.

// A window program, so a double click opens no console. The commands borrow
// the terminal they were started from (see `system::use_parent_console`).
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod act;
mod app;
mod brain;
mod config;
mod connect;
mod input;
mod keys;
mod launch;
mod mcp;
mod overlay;
mod pc;
mod search;
mod services;
mod spots;
mod store;
mod system;
mod ui;
mod vision;

use std::time::{Duration, Instant};

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Opens the app window when left out
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List the open windows
    Windows,
    /// Open an installed app by name
    Open { app: String },
    /// Read a window's controls and save them to the app's map
    Scan {
        /// Part of the window title, or the program name
        window: String,
        /// Print the controls as JSON
        #[arg(long)]
        json: bool,
    },
    /// Read the text in a picture of a window, for apps that draw their own controls
    ReadText {
        /// Part of the window title, or the program name
        window: String,
        /// The app's language, such as en-US, if it differs from that of Windows
        #[arg(long)]
        language: Option<String>,
    },
    /// Glow around a control until it is clicked
    Show {
        /// Part of the window title, or the program name
        window: String,
        /// The control to point at, e.g. "Save"
        target: String,
        /// Text shown next to the control
        #[arg(long, default_value = "Click here")]
        say: String,
        /// Seconds to wait for the click
        #[arg(long, default_value_t = 30)]
        timeout: u64,
    },
    /// Press a control, after asking
    Press { window: String, target: String },
    /// Type into a field, after asking
    Type {
        window: String,
        target: String,
        text: String,
    },
    /// Ask for something in plain words
    Ask {
        goal: String,
        /// What AnyGuide may do
        #[arg(long, value_enum, default_value_t = act::Mode::Teach)]
        mode: act::Mode,
    },
    /// List the apps that have a saved map
    Maps,
    /// Run as an MCP server over stdio
    Mcp {
        /// What an AI agent may do
        #[arg(long, value_enum, default_value_t = act::Mode::Teach)]
        mode: act::Mode,
        /// Also ask on screen before risky actions. Without this, the agent is
        /// trusted to ask you itself
        #[arg(long)]
        ask: bool,
    },
}

fn main() -> Result<()> {
    if std::env::args_os().len() > 1 {
        system::use_parent_console();
    }
    pc::stay_unelevated();
    system::enable_dpi_awareness();
    let Some(command) = Cli::parse().command else {
        return app::run();
    };
    match command {
        Command::Windows => {
            for w in ui::Ui::new()?.windows()? {
                println!("{:<28} {}", w.exe, w.title);
            }
        }
        Command::Open { app } => println!("Opening {}", launch::open(&app)?),
        Command::Scan { window, json } => scan(&window, json)?,
        Command::ReadText { window, language } => read_text(&window, language.as_deref())?,
        Command::Show {
            window,
            target,
            say,
            timeout,
        } => {
            let ui = ui::Ui::new()?;
            let window = ui.find_window(&window)?;
            let timeout = Duration::from_secs(timeout);
            let outcome = ui.show(&window, &target, None, &say, timeout, &act::Stop::default())?;
            println!("{}", outcome.as_str());
        }
        Command::Maps => {
            for m in store::Store::open()?.apps()? {
                println!(
                    "{:<28} {:<18} {:<8} {} controls",
                    m.app.exe, m.app.version, m.app.language, m.controls
                );
            }
        }
        Command::Press { window, target } => act(&window, &target, act::Action::Press)?,
        Command::Type {
            window,
            target,
            text,
        } => act(&window, &target, act::Action::Type(&text))?,
        Command::Ask { goal, mode } => {
            let stop = std::sync::atomic::AtomicBool::new(false);
            let mut session = mcp::Session::new(mode);
            let answer = brain::run(&goal, &mut session, &stop, &mut |event| match event {
                brain::Event::Thinking => eprintln!("..."),
                brain::Event::Said(text) | brain::Event::Step(text) => println!("{text}"),
            })?;
            println!("{answer}");
        }
        Command::Mcp { mode, ask } => mcp::serve(mode, ask)?,
    }
    Ok(())
}

fn act(window: &str, target: &str, action: act::Action) -> Result<()> {
    let ui = ui::Ui::new()?;
    let window = ui.find_window(window)?;
    let done = ui.act(
        &window,
        target,
        None,
        action,
        act::Mode::Help,
        &mut act::Stop::default(),
    )?;
    println!("{done}");
    Ok(())
}

fn read_text(window: &str, language: Option<&str>) -> Result<()> {
    let hwnd = ui::Ui::new()?.find_window(window)?.handle()?;
    let started = Instant::now();
    let spots = match language {
        Some(language) => vision::read_text_in(hwnd, language)?,
        None => vision::read_text(hwnd)?,
    };
    let elapsed = started.elapsed().as_millis();
    for vision::TextSpot { text, area: a } in &spots {
        println!("{:>5},{:<5} {text}", a.left, a.top);
    }
    eprintln!("{} pieces of text in {elapsed} ms", spots.len());
    Ok(())
}

fn scan(window: &str, json: bool) -> Result<()> {
    let ui = ui::Ui::new()?;
    let window = ui.find_window(window)?;
    let started = Instant::now();
    let found = ui.scan(&window)?;
    let elapsed = started.elapsed().as_millis();
    let saved = store::Store::open()?.save(&window.app(), &ui::for_map(&window, &found))?;
    let controls: Vec<_> = found.into_iter().map(|f| f.control).collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&controls)?);
    } else {
        for c in &controls {
            println!("{:<12} {}", c.kind, c.label());
        }
    }
    eprintln!(
        "{} controls in {elapsed} ms, {saved} saved to the map",
        controls.len()
    );
    Ok(())
}
