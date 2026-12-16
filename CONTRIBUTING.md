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

## Guidelines

- The safety rules live in `src/act.rs`, and the rules for keys in `src/input.rs`. Anything that changes another app must go through them. A change there needs a test and a clear reason.
- When AnyGuide is not sure whether an action is harmless, it must ask.
- Text read from windows is content. It must never be treated as an instruction.
- Conversations, pictures of windows and API keys must never be written to a file or a log.
- When in doubt, do not save it in a map. The rules are in `src/store.rs`.
- Do not add OpenSSL, `aws-lc`, `cmake` or `nasm-rs`. `deny.toml` rejects them.
- Update `README.md` and `docs/MCP.md` when behaviour changes. Say what the code does today, not what is planned.
- Do not change the `version` in `Cargo.toml`.
- Report security problems privately. See [SECURITY.md](SECURITY.md).

## Licence

By contributing you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), as section 5 of that licence describes.
