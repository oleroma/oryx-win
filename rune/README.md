# Oryx (Rune)

Oryx's launcher on [Rune](https://github.com/anomalyco/rune), growing beside the GPUI Oryx so the two
can be compared (plan: thread "Move Oryx from GPUI to Rune", feature #14 Rune). Its own Cargo
workspace: Rune needs patched copies of wgpu-hal, naga, winit and others, which must not reach the
GPUI build.

Step 1, the test build: Alt+Shift+Space shows a see-through launcher window with the input box's
goo, run by the engine's host part (`engine::host`, Oryx's profile) and drawn by the engine's WGSL
look inside Rune's own frame (`src/gfx.rs`, Goo lab's pattern; `src/host.wgsl`, the box's part of
the shader). Typing pushes the liquid at the caret; opening bursts it. Ctrl+W opens a WebView2 page
below the box (the page popup's test). The readout shows fps, the engine's time a frame, the
graphics chip, how soon the window showed after the hotkey and the first start's time; the same go
to `%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log`. Esc or clicking elsewhere hides it; the tray icon's
menu quits it.

Built and installed with Oryx by `.agents/hooks/build` and `install` (to
`%LOCALAPPDATA%\Programs\Oryx (Rune)`, Start menu "Oryx (Rune)").

In the cloud (Linux), from this folder, with output in `../build/rune-target`:

    CARGO_TARGET_DIR=../build/rune-target cargo test         # needs -L to a libxkbcommon.so link
    CARGO_TARGET_DIR=../build/rune-target cargo build --release --features snap
    VK_ICD_FILENAMES=<SwiftShader's vk_swiftshader_icd.json> ../build/rune-target/release/oryx-rune --snap ../build/oryx-rune/snap.png --at 1

The Windows check: `cargo clippy --target x86_64-pc-windows-msvc` with
`CC_x86_64_pc_windows_msvc=clang-cl-18`, `AR_x86_64_pc_windows_msvc=llvm-lib` and a stub
`windows.h` for stacker's one C file in `CFLAGS_x86_64_pc_windows_msvc=/I<dir>`.
