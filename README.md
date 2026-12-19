<div align="center">

<img src="assets/logo.svg" width="96" alt="AnyGuide logo" />

# AnyGuide

**Shows you where to click in any Windows app, or does the clicking for you. Say what you want to do in your own words, and a glowing ring points the way.**

*Made by [TheLunatic1 (Salman Toha)](https://github.com/TheLunatic1)* · **v0.1.0** · Apache-2.0

<p>
  <a href="https://github.com/TheLunatic1/anyguide-desktop/releases"><img src="https://img.shields.io/github/v/release/TheLunatic1/anyguide-desktop?style=flat-square&color=ffb400" alt="Latest Release" /></a>
  <a href="https://github.com/TheLunatic1/anyguide-desktop/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/TheLunatic1/anyguide-desktop/ci.yml?branch=main&style=flat-square&label=CI" alt="CI Status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-10b981?style=flat-square" alt="Apache-2.0 License" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows-3b82f6?style=flat-square" alt="Windows" />
</p>

<img src="docs/demo.gif" alt="AnyGuide demo: the person types 'Save this letter as a PDF', picks Show me how, and an amber ring points at the Export as PDF button" width="880" />

</div>

---

> **This is an early version.** So far, the built-in AI has been tested only with simulated models, not with real ones. Expect mistakes, and use "Show me how" or "Help me" for anything important.

---

## Table of Contents

1. [Features](#features)
2. [Installation & Downloads](#installation--downloads)
3. [How to Start](#how-to-start)
4. [Safety Rules](#safety-rules)
5. [Privacy](#privacy)
6. [Limits Today](#limits-today)
7. [Building from Source](#building-from-source)
8. [For Developers: Command Line](#for-developers-command-line)
9. [For Developers: AI Agents (MCP)](#for-developers-ai-agents-mcp)
10. [Contributing & License](#contributing--license)

---

## Features

### Three modes: you choose how much it may do

| Mode | What happens |
|---|---|
| **Show me how** | A glowing ring shows you where to click. You do every click yourself. |
| **Help me, ask each time** | AnyGuide clicks and types for you, but asks before every action. |
| **Do it for me** | AnyGuide works alone, and asks before anything it does not know to be harmless. |

AnyGuide always starts in "Show me how".

### Works with any app, in your language
- Say what you want in your own words, in any language your AI understands. AnyGuide reads apps in whatever language Windows uses.
- **Free and open source.** It can work with a free AI that runs on your own PC, with no account.

### What it can do
- See which windows are open, and open an app from your Start menu.
- Read the buttons, menus, fields, tabs and lists in a window. It uses Windows UI Automation, the same system that screen readers use.
- Read the text in apps that draw their own buttons. It takes a picture of that one window and uses the text recognition built into Windows.
- Look at a picture of a window or the screen, if your AI can see pictures and you say yes. This helps with drawings, icons without a name and how something looks.
- Put a glow and a short message around one thing, and notice when you click it.
- If you allow it: click, right-click, double-click, type, press keys and scroll.
- Work with the rest of your PC: list and find files, read and write text files, move, copy and delete (to the Recycle Bin), open files and web pages, close apps, use the clipboard, and run a PowerShell command.

---

## Installation & Downloads

Ready-made downloads for **Windows (x64)** are on [GitHub Releases](https://github.com/TheLunatic1/anyguide-desktop/releases). Each release has two files. Pick one:

| File | What it is |
|---|---|
| `AnyGuide-<version>-setup.msi` | **Installer.** Adds AnyGuide to your Start menu. You do not need administrator rights. |
| `AnyGuide-<version>-portable.exe` | **Standalone.** Nothing to install: save it in any folder and double-click it. |

Both are the same program. Use the installer if you want a Start menu entry; use the portable file if you prefer to keep things simple or cannot install programs.

---

## How to Start

1. **Open AnyGuide.** Start it from the Start menu if you installed it, or double-click the portable `.exe`.
2. **Choose an AI** in the settings. Every service is shown by name.
   - **A free AI on this PC.** Install [Ollama](https://ollama.com), then run `ollama pull qwen3` in a terminal to download a model. You need no account. A PC with little memory may be slow.
   - **Another program on this PC:** LM Studio, or [FreeLLMAPI](https://github.com/tashfeenahmed/freellmapi), which passes your text on to online services.
   - **An online service.** Press **Get a key**, sign in on the page that opens, then paste the key in AnyGuide. AnyGuide checks it and shows "Working". Some can be tried for free, with limits that the service sets: Google Gemini, Groq, Cerebras, Mistral, OpenRouter, NVIDIA, Cohere, Hugging Face, Z.ai and Ollama Cloud. Others cost money: OpenAI, Anthropic, DeepSeek, xAI, Together, Fireworks, Moonshot, Qwen and SiliconFlow.
   - **Another server** that works like OpenAI's. Type its address.

   **Test** sends one very short question, to see if everything works.
3. **Say what you want to do.** For example: "make the text bigger".
4. **Choose a mode** and press **Start**.

The window makes room for a small strip that shows each step. When AnyGuide is done or has a question, you can reply there.

**To stop:** press **Stop** on the strip, or **Ctrl+Shift+F1**. If something is glowing, **Esc** also works.

**Ctrl+Shift+F1** also opens and hides the AnyGuide window at any time. If another app already uses these keys, AnyGuide picks other ones and shows them at the bottom of its window. When you close the window, AnyGuide stays next to the clock. Right-click its icon there to quit.

### If an AI stops working

- **Keys.** The **Keys** screen shows every key, how it is doing, and the reason if something is wrong. You can add several keys for one service. If one reaches its limit, AnyGuide goes on with the next. A key that the service does not accept three times in a row is switched off, and AnyGuide tells you. Some services have no free way to check a key, and AnyGuide says so.
- **Backup AIs.** You can choose other services that take over when yours reaches a limit or stops working. There are none until you add one. The backup gets a short summary of what was asked and done, and goes on from there. The list of steps tells you when this happens.

---

## Safety Rules

These rules are in the program itself, mostly in [`src/act.rs`](src/act.rs). An AI cannot switch them off. Where they say AnyGuide asks, that is for the AI inside the app. An [agent connected over MCP](#for-developers-ai-agents-mcp) asks you itself.

- **"Show me how" never clicks or types.** It can bring a window to the front, and it can open an app if you say yes.
- **You see it first.** Before each click, key press, typing or scrolling, AnyGuide shows for about one second what it will do.
- **Stop means stop.** After Stop or Esc, AnyGuide asks you before its next action in that task, even in "Do it for me".
- **You approve, not the AI.** The question is a normal Windows dialog. "No" is already selected, so pressing Enter means no. AnyGuide never lets an AI see or press its own windows.
- **No passwords.** It refuses to type into password fields.
- **Some places are closed.** AnyGuide never reads or changes its own settings and program, or the folders where Windows keeps saved passwords.
- **A command always asks.** Before a PowerShell command runs, you see the exact command, in every mode. AnyGuide never asks for administrator rights.

### What "Do it for me" does without asking

In "Do it for me", AnyGuide does these **without asking**:

- open an app from the Start menu;
- open a menu or a drop-down list;
- select a tab, a list item or a tree item, if this does not open it;
- right-click a tab, a list item or a tree item;
- press "Minimize", "Maximize", "Zoom in" or "Zoom out";
- scroll;
- type into an **empty** field, if the text has no line break or tab;
- press keys that only move around, copy or search, such as Tab, the arrow keys and Ctrl+F. It first looks where the cursor is: on a slider or a list of choices, an arrow key changes something, so there it asks. In a terminal it always asks;
- look at running programs and facts about the PC, read text files, and open ordinary files and folders.

It asks before everything else, for example other buttons, check boxes, links, double-clicks, Enter, replacing text that is already in a field, clicking text it read from a picture, changing or deleting files, files that often hold keys, the clipboard, web pages, programs and commands.

In "Show me how" and "Help me", it also asks before it reads a file. In every mode it asks before it looks at folder and file names or takes a picture of the screen.

This is careful, but it is not a guarantee. In some apps, typing has an effect right away. If you want to decide every time, use "Help me, ask each time".

---

## Privacy

AnyGuide has no account and no tracking. It connects only to the AI you choose.

### What the AI gets

While AnyGuide works, it can read the windows you have open: their titles, the names of buttons, files, messages and tabs, and sometimes all the text in a picture of a window. It can also look at the names of your files and folders and of running programs, and read text files as the safety rules allow. If your AI can see pictures, it can also ask to look at a window or the whole screen. AnyGuide asks you every time, in every mode, and the picture goes to your AI only if you say yes. It shows everything that is visible there, so close private things first. Pictures are never saved. What AnyGuide reads, your request and the conversation go to your AI:

- **A model on this PC:** the text stays on your PC. Ollama also offers models that run online. AnyGuide checks the model you chose, and the settings screen tells you if what it reads stays on this PC, goes over the internet, or if AnyGuide cannot tell. AnyGuide never picks an online model by itself.
- **FreeLLMAPI:** it runs on this PC, but sends the text on to online services.
- **An online service:** the text goes to that service, under its privacy rules. Some services may use what you send to a free account to train their AI, so read their rules first.
- **Another server address you typed:** the text goes to that server.
- **Backup AIs:** if one takes over, the text goes to it too. If your AI runs on this PC, no online AI takes over unless you turn that on under **Backup AIs**.

When you add a key, look at your keys or press **Check now**, AnyGuide asks the service if it knows the key. Nothing from your PC is sent with that.

Close windows with private things before you start, if you do not want the AI to see them.

### What is saved on your PC

| What | Where |
|---|---|
| Settings: which AIs, models and server addresses | `%LOCALAPPDATA%\AnyGuide\config.json` |
| What is known about each key: its name, if it works, and why not. Never the key | `%LOCALAPPDATA%\AnyGuide\keys.json` |
| Maps: which controls each app has | `%LOCALAPPDATA%\AnyGuide\maps.db` |
| That you have seen the welcome screen | `%LOCALAPPDATA%\AnyGuide\welcomed` |
| API keys | Windows Credential Manager, not in a file |

### Conversations and maps

**Conversations are not saved.** They are in memory only, and are gone when you press "New task" or quit.

**Maps** are meant to hold only what is the same for everyone who uses an app: the program name and version, your Windows language, and the names, help texts and shortcuts of buttons and menus. AnyGuide leaves out:

- list items, tree items, table rows, tabs, links and text fields;
- everything inside a page, a list or a document;
- names with numbers, file names, quotes, `@`, your Windows user name, or part of the window's title;
- controls that have no internal id, because these are often made from your content;
- text read from a picture;
- Windows itself, such as File Explorer, the taskbar and the Start menu.

No filter is perfect, so a personal word could still get through. The list of programs also shows which apps you used AnyGuide with. To see it, run `anyguide maps`.

### Deleting everything

Remove your keys on AnyGuide's **Keys** screen, quit AnyGuide, and run this in PowerShell:

```powershell
Remove-Item "$env:LOCALAPPDATA\AnyGuide" -Recurse
```

---

## Limits Today

- **Windows only.** It is developed on Windows 11. An Android version is planned, but does not exist yet.
- **Admin prompts are off-limits.** Windows hides them from other apps on purpose, so you must answer them yourself. Apps that run as administrator can also be out of reach.
- **Apps that draw their own buttons:**
  - Windows text recognition does not support every language. Bangla is one that is missing. AnyGuide then tries another language, usually English.
  - Icons without text cannot be found.
  - The text can be read wrongly, and AnyGuide cannot type into these apps' fields.
- **The AnyGuide window does not work with screen readers yet.** You can use it with the keyboard.
- It sees only what is on the screen now. A button in a closed menu appears after the menu is opened.
- It notices clicks with the main mouse button. If you use the keyboard for a step, it keeps waiting until the time is up.

---

## Building from Source

You need Windows and the current stable [Rust](https://rustup.rs). The Rust installer will also ask you to install the Visual Studio C++ Build Tools.

```powershell
git clone https://github.com/TheLunatic1/anyguide-desktop.git
cd anyguide-desktop
cargo build --release --locked
```

The program is then `target\release\anyguide.exe`. You can copy it to any folder.

### Build & Test Commands

```powershell
# Formatting (CI fails on unformatted code)
cargo fmt --check

# Strict lint check
cargo clippy --locked --all-targets -- -D warnings

# Run all tests
cargo test --locked
```

---

## For Developers: Command Line

Without a command, `anyguide` opens the window. With a command, it works in the terminal. The examples assume that its folder is in your `PATH`.

```powershell
anyguide open calculator
anyguide scan calculator
anyguide show calculator Five --say "Press 5"
```

| Command | What it does |
|---|---|
| `anyguide windows` | Lists the open windows |
| `anyguide open <app>` | Opens an app from the Start menu |
| `anyguide scan <window>` | Lists the controls in a window and saves them to its map. Add `--json` for JSON. |
| `anyguide read-text <window>` | Reads the text in a picture of a window. `--language en-US` sets the language. |
| `anyguide show <window> <target>` | Glows around a control until you click it or press Esc. `--say` sets the message. `--timeout` sets the seconds to wait (30 if you do not set it). |
| `anyguide press <window> <target>` | Presses a control. Always asks first. |
| `anyguide type <window> <target> <text>` | Replaces the text in a field. Always asks first. |
| `anyguide ask <goal>` | Works on a request with the AI from your settings. `--mode` can be `teach`, `help` or `do`. |
| `anyguide maps` | Lists the apps that have a map |
| `anyguide mcp` | Starts the MCP server, for AI agents |

`<window>` is part of the window's title, or the program's name. `<target>` is the name of the control. Use quotes if it has spaces: `anyguide press calculator "Square root"`.

---

## For Developers: AI Agents (MCP)

MCP is a common way to give tools to AI agents. With it, your own agent can use AnyGuide. The agent asks you before it uses a tool, so AnyGuide does not ask a second time. Make sure your agent does ask, or add `"--ask"` to the `args` to let AnyGuide ask too.

**The easy way:** open AnyGuide, go to Settings, then **Connect AI apps (MCP)** at the top. Choose whether apps may only show you things or also act for you, and click **Connect** next to your app. It knows Antigravity, Claude Code, Claude Desktop, Codex, Cursor, Gemini CLI, LM Studio, VS Code and Windsurf; for any other app, use **Choose its settings file** or **Copy setup**. Then restart that app. Your other settings in that file stay as they are, and a copy from before is kept next to it, ending in `.before-anyguide`.

**By hand:** most MCP clients accept a block like this:

```json
{
  "mcpServers": {
    "anyguide": {
      "command": "C:\\Tools\\AnyGuide\\anyguide.exe",
      "args": ["mcp", "--mode", "teach"]
    }
  }
}
```

Put it wherever your own client keeps its MCP settings, and change the path to where your `anyguide.exe` is. Keep the double backslashes. Then restart the client.

`teach` is "Show me how". Use `help` for "Help me, ask each time", or `do` for "Do it for me". The agent cannot change the mode through AnyGuide.

All tools and replies are described in [docs/MCP.md](docs/MCP.md).

---

## Contributing & License

Found a bug or have an idea? [Open an issue](https://github.com/TheLunatic1/anyguide-desktop/issues). To work on the code, read [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md). Report security problems privately as described in [`SECURITY.md`](SECURITY.md), not in public issues.

AnyGuide is licensed under the [Apache License 2.0](LICENSE); see [`NOTICE`](NOTICE). Third-party components are listed in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).

Made by [Salman Toha (TheLunatic1)](https://github.com/TheLunatic1).
