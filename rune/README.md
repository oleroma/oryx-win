# Oryx (Rune)

Oryx's launcher on [Rune](https://github.com/anomalyco/rune), growing beside the GPUI Oryx so the two
can be compared (plan: thread "Move Oryx from GPUI to Rune", feature #14 Rune). Its own Cargo
workspace: Rune needs patched copies of wgpu-hal, naga, winit and others, which must not reach the
GPUI build.

The launcher, on Ctrl+Alt+Space unless Settings → General sets another hotkey: the same search, deck, answers as you
type, Ask items, page popup and calculator as the GPUI Oryx's, on Oryx's own library (`oryx_win`,
its platform-neutral parts and the Windows ones that draw nothing). The input's well, the tab up to
the chosen pill and the glow are one shape drawn on the graphics card with the goo
(`src/frame.rs`, `src/host.wgsl`, `src/gfx.rs`); the tab's body is Oryx's own spring
(`oryx_win::spring`). Frames follow Oryx's frame-rate brake (`oryx_win::frame_gov`). Hiding cloaks
the window and draws its next frame out of sight, so the hotkey only lifts the cloak
(`src/window.rs`). The tray icon opens it, Settings and Answers, rescans apps and quits.

- `src/launcher/`: what each key, click and answer does (the GPUI Oryx's rules).
- `src/view/`: how it looks; `src/answers.rs`: the answer page; `src/settings/`: Settings.
- `src/store.rs`: the settings file, shared with the GPUI Oryx (a change in one shows in the other).

Settings here has General, Search, AI, Look and Deck; remaps, hotkey taps, start at login, source
downloads, the Animation page and per-item models stay in the GPUI Oryx's Settings for now. Sharing
copies the text instead. `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log` keeps how soon the launcher
showed after the hotkey, the start's time and the graphics chip (Windows' per-app graphics setting
picks it, `src/gpu.rs`).

Built and installed with Oryx by `.agents/hooks/build` and `install` (to
`%LOCALAPPDATA%\Programs\Oryx (Rune)`, Start menu "Oryx (Rune)").

In the cloud (Linux), from this folder, with output in `../build/rune-target`:

    CARGO_TARGET_DIR=../build/rune-target cargo test         # needs -L to a libxkbcommon.so link

The Windows check: `cargo clippy --target x86_64-pc-windows-msvc` with
`CC_x86_64_pc_windows_msvc=clang-cl-18`, `AR_x86_64_pc_windows_msvc=llvm-lib` and a stub
`windows.h` for stacker's one C file in `CFLAGS_x86_64_pc_windows_msvc=/I<dir>`.
