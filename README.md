# oryx-win
oryx for windows

## Build

You need [Rust](https://rustup.rs/) and the Visual Studio C++ build tools.
Agents build it with the shared pipeline (`.agents/agent-build pc`, see
`AGENTS.md`): it runs the tests, builds the committed branch in the `build/src`
worktree and puts the newest `oryx-win.exe` in `build\` (ignored by git),
keeping the last 4 builds in `build\builds\<version>-<commit>\`. The repo's own
steps are in `.agents/hooks/` (`quick-test`, `build`, `full-check`). When the
PC is offline, the `fallback.yml` workflow builds the exe on GitHub and saves
it on the run.

## Install and updates

On the PC, the `install` hook puts the exe in `%LOCALAPPDATA%\Programs\Oryx` and adds
Oryx to the Start menu. It never starts or stops Oryx. When Oryx is running, the new
build waits next to it as `oryx-win.exe.new`; Oryx notices it within a few seconds,
once the launcher and the settings window are closed, moves itself aside to
`oryx-win.exe.old`, moves the new build in and restarts hidden in the tray. When Oryx
isn't running, the exe is replaced and the new build runs the next time Oryx starts.
