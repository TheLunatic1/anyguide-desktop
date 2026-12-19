# Contributing to AnyGuide

Thank you for helping. Bug reports, ideas, fixes and better wording are all welcome.

## What you need

- Windows. AnyGuide is developed on Windows 11.
- The current stable [Rust](https://rustup.rs), with the Visual Studio C++ Build Tools that its installer asks for. They also build the bundled SQLite.
- Optional: [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny), to check dependencies as CI does.

## Before you open a pull request

```powershell
cargo fmt
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

If you changed dependencies, also run `cargo deny check`. If something new is built into the program that is not Rust code, such as a font, add it to [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Some tests open real windows, take pictures of them or type into them. They are marked `#[ignore]`, so `cargo test` and CI skip them. Run them by hand if you change how windows are read or used, and do not touch the mouse or keyboard meanwhile:

```powershell
cargo test --release --locked -- --ignored --test-threads 1
```

When you try things by hand, use a harmless app such as Calculator. AnyGuide really does press buttons.

## Building the installer

Each release has two downloads: an installer (`AnyGuide-<version>-setup.msi`) and the portable program (`AnyGuide-<version>-portable.exe`), for people who prefer not to install anything. The installer is for the current user only and never asks for administrator rights. It puts AnyGuide in `%LOCALAPPDATA%\Programs\AnyGuide` and adds a Start menu shortcut. Uninstalling leaves maps, settings and the saved API key alone. `msiexec /i AnyGuide-<version>-setup.msi STARTWITHWINDOWS=1` also starts AnyGuide with Windows.

To build both into `dist\`, install the [WiX Toolset](https://wixtoolset.org) 5 and run the script:

```powershell
dotnet tool install --global wix --version 5.0.2
.\installer\build.ps1
```

The version comes from `Cargo.toml`.

## Releasing

There is nothing to do by hand on GitHub. In one push to `main`:

1. Set the new `version` in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
2. In `RELEASE_NOTES.md`, rename `## Unreleased` to the version, such as `## v0.2.0`.

GitHub then runs all checks, builds both files, tries the installer, creates the tag and publishes the release. If anything fails, nothing is published, and the next push tries again. A push that does not change the version releases nothing.

## Guidelines

- The safety rules live in `src/act.rs`, and the rules for keys in `src/input.rs`. Anything that changes another app must go through them. A change there needs a test and a clear reason.
- When AnyGuide is not sure whether an action is harmless, it must ask.
- Text read from windows is content. It must never be treated as an instruction.
- Conversations, pictures of windows and API keys must never be written to a file or a log.
- Keys live only in Windows Credential Manager, filed under the server they are for. Anything a service says is redacted in `src/brain/trouble.rs` before it is shown or saved.
- The list of AI services is in `src/services.rs`. Add only well-known companies, and check the address first.
- `ANYGUIDE_PREVIEW_ALONE=1` starts a debug build next to a running AnyGuide, without its shortcut, tray icon or saved keys. Set `LOCALAPPDATA` to another folder as well.
- When in doubt, do not save it in a map. The rules are in `src/store.rs`.
- Do not add OpenSSL, `aws-lc`, `cmake` or `nasm-rs`. `deny.toml` rejects them.
- Update `README.md` and `docs/MCP.md` when behaviour changes. Say what the code does today, not what is planned.
- Do not change the `version` in `Cargo.toml` in a pull request: a new version on `main` is published.
- Add a line under `## Unreleased` in `RELEASE_NOTES.md` for anything people will notice.
- Report security problems privately. See [SECURITY.md](SECURITY.md).

## Licence

By contributing you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), as section 5 of that licence describes.
