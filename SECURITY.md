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

- An action that needs approval happens without it, or something other than the person can approve it.
- AnyGuide clicks, types or scrolls in teach mode ("Show me how"), or opens an app there without asking.
- Text in a window, a file or a web page leads an AI to an action that should have needed approval, and AnyGuide does not ask.
- AnyGuide types into a password field.
- An action still happens after the person pressed Stop, or Esc during the warning. Or the next action in that task happens without a question.
- A click, key press or text lands in another window than the one that was named.
- An API key is written to a file, shown, or sent to a server it was not meant for.
- Text from windows goes somewhere the person did not choose.
- A conversation or a picture of a window is written to disk, or a saved map holds something that the [README](README.md#privacy) says is left out.
- A tool opens a file, path or command that is not an app in the Start menu.

If you are not sure, report it privately anyway.

## What AnyGuide does not protect against

- **Other software running as you.** It can click, type and read the screen without AnyGuide. It can also start AnyGuide in any mode, or press "Yes" in its dialog.
- **An AI agent with other powerful tools.** AnyGuide's rules cover only what goes through AnyGuide. An agent that can also run commands or control the mouse can go around them.
- **What an AI does with text it reads.** An AI that uses AnyGuide gets window titles, control names and sometimes all the text in a window. Where that text goes next depends on the AI or agent you choose.
- **Harm from actions that do not need approval.** In `do` mode ("Do it for me") some actions happen without a question. See [the safety rules](README.md#safety-rules) and the [full list](docs/MCP.md#when-approval-is-needed-in-do-mode). Use `teach` or `help` if you want to decide every time.
- **Other programs reading your API key.** Windows Credential Manager protects keys from other Windows users, not from programs that run as you.
