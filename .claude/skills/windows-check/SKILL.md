---
name: windows-check
description: Type-check and clippy oryx-win's Windows code (src/win) from a Linux cloud session, before handing a build to the PC. Use after changing Rust code when the PC isn't needed yet.
---

# Check the Windows code in the cloud

The app's Windows part (`src/win/`) doesn't compile for Linux, so a plain `cargo check` in the cloud misses it. Cross-check it for the MSVC target instead:

1. Add the target once per session: `rustup target add x86_64-pc-windows-msvc`.
2. Run, in debug (no `--release`):
   ```
   CARGO_TARGET_DIR=build/target cargo clippy --locked --target x86_64-pc-windows-msvc --bins --lib --tests -- -D warnings
   ```
   Run it in the background with output to a file under `build/logs/`; the first run compiles all of GPUI.
3. Fix every error and warning, then commit with `agent-commit` and build on the PC as usual.

A release check fails in the cloud: GPUI's Windows backend needs shaders compiled on Windows. Only the PC builds and tests release, and only the PC runs the app.
