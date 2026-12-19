# Security Policy

AnyGuide can read windows, click and type on your PC, and it can send what it reads to an AI. So security reports are taken seriously. It is young software and has **not** had an independent security audit.

## Supported versions

There are no releases yet. Fixes go to the `main` branch.

## Report a problem privately

Please do not open a public issue with the details.

1. Open the **Security** tab and choose **Report a vulnerability**, or go to <https://github.com/TheLunatic1/anyguide-desktop/security/advisories/new>.
2. If that form is not available, open a public issue that says only that you have a security report and need a private channel.

Please say which version you used, what you did, what happened, and what an attacker could gain. There is no bug bounty and no promised reply time.

## What counts as a security problem

- With the AI inside the app, or with `anyguide mcp --ask`, an action that needs approval happens without it, or something other than the person can approve it.
- AnyGuide clicks, types or scrolls in teach mode ("Show me how"), or the app's own AI opens a program there without asking.
- Text in a window, a file or a web page leads an AI to an action that should have needed approval, and AnyGuide does not ask although it should.
- AnyGuide types into a password field.
- An action still happens after the person pressed Stop, or Esc during the warning. Or the next action in that task happens without a question.
- A click, key press or text lands in another window than the one that was named.
- An API key is written to a file, shown, or sent to a server it was not meant for.
- Text from windows goes somewhere the person did not choose. That includes a backup AI that was not added as one, or an online AI that takes over from one on this PC without permission.
- A step that was already done is done again because another AI took over.
- A conversation or a picture of a window is written to disk, or a saved map holds something that the [README](README.md#privacy) says is left out.
- A tool reads or changes a [protected place](#protections-for-the-whole-pc-tools), or the app's own AI reads a file that holds keys without asking.
- The app's own AI changes, moves or deletes a file, or starts a command or program, without the person's yes.
- `open_app` opens something that is not an app in the Start menu.

If you are not sure, report it privately anyway.

## Who asks the person

- **The AI inside the app:** AnyGuide asks, in a Windows dialog.
- **An AI agent connected over MCP:** the agent asks, with its own yes or no. AnyGuide does not ask again unless the server was started with `--ask`. So an agent that approves its own tools acts without any question. Teach mode, the protected places, the ban on password fields and administrator rights, and Esc work either way. After Esc, AnyGuide itself asks once before the next action.

Where this page says that something asks, it means the app's own AI, or `--ask`.

## Protections for the whole-PC tools

AnyGuide can also work with files, commands, the clipboard and the screen. These rules are in `src/pc/`, and a way around any of them is a security problem.

**Protected places.** No tool reads or changes these, in any mode, even if the person says yes:

- AnyGuide's data folder (`%LOCALAPPDATA%\AnyGuide`) and its own program file. Otherwise an AI could change its own rules.
- The folders where Windows keeps saved passwords and their keys (`Microsoft\Credentials`, `Microsoft\Vault` and `Microsoft\Protect` in your profile).

AnyGuide checks where a path really leads, not how it is written. Links, junctions, hard links and other spellings of the same place are refused too, and so is moving, copying or deleting a folder that contains one.

**Files that hold keys.** Reading a file that often holds keys or passwords asks first, even in "Do it for me". Examples are files in `.ssh` or `.aws`, `.env` files, and `.pem` or `.kdbx` files. The full list is in [docs/MCP.md](docs/MCP.md#when-the-pc-tools-ask). The list goes by names, so a key in a file with an ordinary name is not noticed.

**Commands.** `run_command` runs one PowerShell line.

- A dialog always shows the exact command and folder, in every mode. Commands with hidden characters or more than one line are refused, so what the person sees is what runs.
- It refuses to run when AnyGuide was started as administrator, and it refuses commands that ask for administrator rights.
- It also refuses commands that name a protected place or a saved-password tool, or that hide what they run. **These filters look for words, and a command can disguise them.** They are a help, not a wall. If the person allows a command, it can do anything the person can do, including reaching the protected places. The dialog is the protection.

A problem here is: the dialog shows something else than what runs, a command runs without the dialog, or a command runs with administrator rights. An agent without `--ask` has to show the command itself.

## What AnyGuide does not protect against

- **Other software running as you.** It can click, type and read the screen without AnyGuide. It can also start AnyGuide in any mode, or press "Yes" in its dialog.
- **An AI agent with other powerful tools.** AnyGuide's rules cover only what goes through AnyGuide. An agent that can also run commands or control the mouse can go around them.
- **What an AI does with text it reads.** An AI that uses AnyGuide gets window titles, control names and sometimes all the text in a window. Where that text goes next depends on the AI or agent you choose.
- **What the looking tools show.** In every mode an AI can list running programs and read system facts without a question. Listing folders, finding files and screenshots always ask. In `do` mode it can also read ordinary text files.
- **Harm from actions that do not need approval.** In `do` mode ("Do it for me") some actions happen without a question. See [the safety rules](README.md#safety-rules) and the [full list](docs/MCP.md#when-approval-is-needed-in-do-mode). Use `teach` or `help` if you want to decide every time.
- **Other programs reading your API key.** Windows Credential Manager protects keys from other Windows users, not from programs that run as you.
