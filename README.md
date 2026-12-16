# AnyGuide

**AnyGuide shows you where to click in Windows apps, or does the clicking for you.**

<!-- TODO: demo GIF goes here. Show a glow around a button, the person clicking it, and the next step. -->

You choose how much it may do:

| | Mode | What happens |
|---|---|---|
| **Show me how** | `teach` | A glowing ring shows you where to click. You do every click yourself. |
| **Help me, ask each time** | `help` | AnyGuide clicks and types for you, but asks before every action. |
| **Do it for me** | `do` | AnyGuide works alone, and asks before anything it does not know to be harmless. |

`teach` is what you get if you choose nothing.

AnyGuide is free and open source. It is young: today you use it from the command line, or through an AI agent that speaks MCP. There is no ready-made download yet, so you need to [build it](#build-it-yourself).

Made by [TheLunatic1 (Salman Toha)](https://github.com/TheLunatic1).

## What it can do

- See which windows are open.
- Open an app from your Start menu.
- Read the buttons, menus, fields, tabs and lists in a window. It uses Windows UI Automation, the same system that screen readers use. It does not take screenshots.
- Put a glow and a short message around one control, and notice when you click it.
- Press a control or type into a field, if you allow it.
- Remember which controls each app has, in a small map on your PC.

It matches names in any language, because it reads the names your apps really show.

## Safety rules

These rules are in the program itself ([`src/act.rs`](src/act.rs)). An AI that uses AnyGuide cannot switch them off.

- **Teach mode never clicks or types.** It can still open apps, and bring a window to the front to show you something.
- **You see it first.** Before each click or typing, the control glows for about one second with the message "Press Esc to stop".
- **Esc stops it.** After that, AnyGuide asks you before its next click or typing, even in `do` mode.
- **You approve, not the AI.** The question is a normal Windows dialog. "No" is already selected, so pressing Enter means no. AnyGuide never offers its own windows to an AI.
- **No passwords.** It refuses to type into password fields.

In `do` mode, these happen without a question:

- choosing a tab, a list item or a tree item;
- pressing a button or menu item with a simple name such as "Back", "Next", "File", "New" or "Search". The full list is in [`src/act.rs`](src/act.rs), in English only. Everything else, in any language, needs your approval;
- typing text without a line break.

This is a careful guess, not a guarantee. In some apps, choosing a list item also opens it, and typing can have an effect right away. If you want to decide every time, use `help`.

Opening an app never asks, in any mode. Only apps in your Start menu can be opened.

## Privacy

**What stays on your PC.** AnyGuide has no account, no tracking, and no code that connects to the internet in this version. Its maps are stored here:

```text
%LOCALAPPDATA%\AnyGuide\maps.db
```

A map holds the program name, its version, your Windows language, and the names, help texts and shortcuts of its controls. AnyGuide does not save list items, tree items, table items, tabs, links or text fields, because their names are often your own files and messages. A button or menu item can still have something personal in its name, for example a person or a recent file. That name is saved.

To see which apps have a map, run `anyguide maps`. To delete all maps, close AnyGuide and run this in PowerShell:

```powershell
Remove-Item "$env:LOCALAPPDATA\AnyGuide" -Recurse
```

**What can leave your PC.** If you connect an AI agent, it can ask for the titles of your open windows and the names of the controls in them. That includes names of files, messages and tabs on the screen. If the agent uses a cloud AI provider, this text goes to that provider, under its privacy rules. If the agent uses a model on your own PC, it can stay there. AnyGuide does not give agents the text inside a field, unless the app uses that text as the field's name.

## Build it yourself

You need Windows and [Rust](https://rustup.rs) (the current stable version). The Rust installer will also ask you to install the Visual Studio C++ Build Tools.

```powershell
git clone https://github.com/TheLunatic1/anyguide-desktop.git
cd anyguide-desktop
cargo build --release --locked
```

The program is then `target\release\anyguide.exe`. You can copy it to any folder. The examples below assume that this folder is in your `PATH`. If it is not, write the full path instead of `anyguide`.

## Use it from the command line

Try it with Calculator:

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
| `anyguide show <window> <target>` | Glows around a control until you click it or press Esc. `--say` sets the message. `--timeout` sets the seconds to wait (30 if you do not set it). |
| `anyguide press <window> <target>` | Presses a control. Always asks first. |
| `anyguide type <window> <target> <text>` | Replaces the text in a field. Always asks first. |
| `anyguide maps` | Lists the apps that have a map |
| `anyguide mcp --mode <mode>` | Starts the MCP server, for AI agents |

`<window>` is part of the window's title, or the program's name without `.exe`. `<target>` is the name of the control. Use quotes if it has spaces: `anyguide press calculator "Square root"`.

`anyguide ask` is also there, but it does not work yet. See [Being built](#being-built).

## Use it with an AI agent (MCP)

MCP is a common way to give tools to AI agents. Most MCP clients accept a block like this:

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

Change `teach` to `help` or `do` if you want the agent to act for you. The agent cannot change the mode through AnyGuide.

Then ask your agent something like: "Show me how to turn on dark mode in this app."

All tools and replies are described in [docs/MCP.md](docs/MCP.md).

## Being built

These are not ready yet:

- an app window, so you do not need the command line;
- a built-in AI, so you can ask in your own words without another program (`anyguide ask`);
- reading apps that draw their own buttons, which Windows UI Automation cannot see.

## Limits today

- Windows only. It is developed on Windows 11.
- It cannot see or press Windows admin prompts ("Do you want to allow this app to make changes?"). Windows blocks this on purpose, and you must answer them yourself. Apps that run as administrator can also be out of reach.
- It sees only what is on the screen now. If a button is hidden in a closed menu, the menu must be opened first.
- It cannot read pictures, games or other custom-drawn content.
- If two open windows match the name you give, it uses the one on top. Close the other one, or use more of the title.
- It notices clicks with the main mouse button. If you use the keyboard, it keeps waiting until the time is up.

## Help and contribute

Found a bug or have an idea? [Open an issue](https://github.com/TheLunatic1/anyguide-desktop/issues). To work on the code, read [CONTRIBUTING.md](CONTRIBUTING.md). For security problems, please follow [SECURITY.md](SECURITY.md) and do not open a public issue.

## Licence

[Apache License 2.0](LICENSE). See also [NOTICE](NOTICE).
