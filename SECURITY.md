# Security Policy

AnyGuide can read windows and press buttons on your PC, so security reports are taken seriously. It is young software and has **not** had an independent security audit.

## Supported versions

There are no releases yet. Fixes go to the `main` branch.

## Report a problem privately

Please do not open a public issue with the details.

1. Open the **Security** tab and choose **Report a vulnerability**, or go to <https://github.com/TheLunatic1/anyguide-desktop/security/advisories/new>.
2. If that form is not available, open a public issue that says only that you have a security report and need a private channel.

Please say which version you used, what you did, what happened, and what an attacker could gain. There is no bug bounty and no promised reply time.

## What counts as a security problem

- An action that needs approval happens without it, or something other than the person can approve it.
- AnyGuide clicks or types in teach mode.
- Text in a window, a file or a web page leads an AI to an action that should have needed approval, and AnyGuide does not ask.
- AnyGuide types into a password field.
- An action continues after the person pressed Esc during the warning.
- Text from windows goes somewhere the person did not choose, or personal content is written to a saved map where the [README](README.md#privacy) says it is not.
- A tool opens a file, path or command that is not an app in the Start menu.

If you are not sure, report it privately anyway.

## What AnyGuide does not protect against

- **Other software running as you.** It can click, type and read the screen without AnyGuide. It can also start AnyGuide in any mode, or press "Yes" in its dialog.
- **An AI agent with other powerful tools.** AnyGuide's rules cover only what goes through AnyGuide. An agent that can also run commands or control the mouse can go around them.
- **What an AI does with text it reads.** An agent that uses AnyGuide can read window titles and control names. Where that text goes next depends on the agent you connect.
- **Harm from actions that do not need approval.** In `do` mode some actions happen without a question. See [the safety rules](README.md#safety-rules). Use `teach` or `help` if you want to decide every time.
