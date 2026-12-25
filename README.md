# oryx-win

Oryx for Windows: a keyboard launcher in the tray, a port of the Android launcher Oryx
(`oleroma/oryx`). Alt+Space (or the hotkey set in Settings) shows it; Esc hides it, and
so does a click elsewhere unless Settings > Look says otherwise.

## What it does

- **Search.** Typing finds apps from the Start menu (by name or initials, ranked by how
  often they're opened), Windows Settings pages and Control Panel tools, and, when
  **Shortcuts** is on, Windows buttons such as Lock, Sleep, Play/Pause and volume. With
  an embedding model in Settings > AI, it also finds things by meaning ("change my
  wallpaper" finds Background).
- **Answers as you type.** Math (`12*3+4`, `200*15%`, `√16`), unit conversions (`5 km in mi`,
  `70f to c`) and, when on, currencies (`20 usd eur`, rates fetched at most once a day).
  `!` runs a command hidden in your shell (`!git pull`), with its output in `commands.log`.
- **The deck.** Rows of items above the input that take the typed text somewhere: apps
  (through their own links or command lines, never by pasting), websites, Terminal, Copy,
  Share, saved Text, Timer (`10m tea`), Settings pages, Screenshot and Ask. Tab moves
  through the items that take text. The deck is edited in Settings > Deck. A running timer goes
  on after a restart, and one that ended meanwhile says so.
- **Answer popup.** Right below the input: a website item's results as a page (phone pages
  in a narrow popup), an article from the offline sources, or the local model's answer.
  The popup keeps no sign-ins: cookies and what sites stored are cleared once each time Oryx
  starts, so sites ask about cookies again then. A page waits for typing to pause (Settings > General, 0.3 s
  unless set) before it loads the new text.
- **Answer window.** A conversation with the local model, with follow-up questions, Deep
  answers that read many sources in the background, and a searchable history saved as
  Markdown. An answer that was stopped or broke off is kept as far as it got, and says why.
- **Local AI.** Oryx talks to `llama-server` (llama.cpp) over the OpenAI-style API, starts it
  when needed, keeps llama.cpp up to date and downloads models. The server keeps running
  after Oryx quits, so other apps can use the same models; web pages open in a browser can't
  (with a llama.cpp that has `--cors-origins`). Settings > AI picks a Popup and
  an Answer window model, each with its own GPU placement.
- **Offline sources.** Kiwix ZIM files (Wikipedia, medical, dictionaries, recipes, Q&A)
  downloaded in Settings > Sources and served by `kiwix-serve`, searched for answers.
- **Shortcut remaps.** Global key remaps such as Alt+J → Down, per program or everywhere,
  and shortcuts that open or bring forward an app. Tapping the hotkey's key a few times with
  its modifier held opens Settings.
- **The goo.** The chosen tab's frame holds swipely's liquid, run by the shared engine
  (`engine/`) and drawn on the integrated GPU when there is one, with its click sounds. The
  engine's Performance level (Settings → Animation → Performance) sets its frame rate, liquid
  steps, Cell size, most cells and sparkles; with Power at Follow system it follows Windows' power mode.
- **A new engine without a new Oryx.** Settings → Animation → "Update engine" downloads the newest
  engine modules published, checks its signature and puts it next to Oryx (Rune) as `engine.dll`
  (modules' `engine/dev.sh oryx-win` puts one there by hand). Oryx goes over to it within a second,
  while it runs: the liquid, its look, the tab's motion, the click sounds, the frame-rate governor
  and the settings on the Animation page are all the file's. The liquid starts again from calm.
  Oryx runs the engine it was built with when there is no file, when the file is older than Oryx,
  when the file fails, and when Oryx ended right after taking it twice in a row; the engine debug
  line says which one runs, and why.

## Settings

Double-clicking the tray icon opens Settings, as does "Oryx settings" in search. Every change is
saved at once. Pages:

| Page | What's on it |
|---|---|
| General | Hotkey, start at login, tray double-click, the shell for `!`, Amazon store |
| Search | Shortcuts, Google suggestions, the "Search Settings for" row, currency conversion, rescan apps |
| Keyboard | Shortcut remaps, hotkey taps |
| AI | Server, models folder and downloads, Popup and Answer window models and GPU placement, memory, search by meaning, answers as you type, the instruction |
| Sources | Offline sources: your books, the Kiwix library, whether answers use them |
| Look | Theme, deck labels, the answer popup, how the launcher moves and closes, corners, gaps, glow |
| Animation | The liquid as Goo lab sets it: a tab for each of the engine's categories (Liquid; Sparkles; Base liquid; Pouring; Glow; Body; Skin; Light; Gel body, the tab's as Swipely's dot's; Moving; Surface; Shallows, whose Margin the tab's icon and label lie out to as the typed text does; Performance: Power, Follow system or a level, and each level's frame rate, liquid steps, Cell size in px, most cells and sparkles), what a setting comes to beside it where that isn't its number (Finger width, Pour width and Snap swirl size in px, bigger cells), which engine runs and "Update engine", the engine debug line. Settings that do nothing on a liquid layer (Cling, Colour mixing) aren't shown |
| Files | Open the settings or logs folder, export settings |
| Deck | The deck editor: each item's type, name, icon, what it opens and what happens to the text |

## Oryx (Rune)

A second launcher, growing beside this one so the two can be compared: the same search, deck,
answers as you type, Ask items, page popup and calculator, on the same library and the same
settings file, drawn on the graphics card with the goo. Ctrl+Alt+Space shows it, or the hotkey
set in its Settings → General (`runeHotkey`). Settings → General says what closes it (`stayOpen`: a
click elsewhere or Esc, Esc, or only the hotkey) and what Esc closes (`escCloses`: the popup
first, then the launcher; both at once; or only the popup). Its Settings
has General, Search, AI, Look and Deck for now; the rest stays in this Oryx's Settings. Builds
make and install only Oryx (Rune) now (Start menu "Oryx (Rune)"), not this Oryx; it logs to
`%LOCALAPPDATA%\Oryx (Rune)\oryx-rune.log`. More in [`rune/README.md`](rune/README.md).

## Files

- Settings: `%APPDATA%\Oryx\config.json`, one hand-editable JSON file; unknown fields are kept. While it
  doesn't read (a slip in an edit), Oryx keeps the settings it had, says so, and saves nothing over it.
- Answers and running timers: `%LOCALAPPDATA%\Oryx\answers.json` and `timers.json`.
- Log: `%LOCALAPPDATA%\Oryx\logs\oryx.log` (restarted past 1 MB), commands in `commands.log` beside it.
- Caches (apps, icons, rates, meaning vectors): `%LOCALAPPDATA%\Oryx\cache\`.
- Models: `D:\models` when there's a D: drive, else `%USERPROFILE%\models`, unless set in Settings > AI.

## Build

You need [Rust](https://rustup.rs/) and the Visual Studio C++ build tools.
Builds run on the PC in Git Bash, with `bash .agents/agent-build pc <branch>`
from `D:\dev\oryx-win` ([How builds run on Windows](.agents/docs/building.md)
explains the steps every repo shares): it runs the tests, builds the committed branch and puts
the newest `oryx-win.exe` in `build\` (ignored by git), keeping the last 4
builds in `build\builds\<version>-<commit>\`. The repo's own steps are in
`.agents/hooks/` (`quick-test`, `build`, `full-check`). When the PC is offline
the build waits for it; the `fallback.yml` workflow builds on GitHub only when
Olex asks for CI.

## Install and updates

On the PC, the `install` hook puts the exe in `%LOCALAPPDATA%\Programs\Oryx` and adds
Oryx to the Start menu. It never starts or stops Oryx. When Oryx is running, the new
build waits next to it as `oryx-win.exe.new`; Oryx notices it within a few seconds,
once the launcher and the settings window are closed, moves itself aside to
`oryx-win.exe.old`, moves the new build in and restarts hidden in the tray. When Oryx
isn't running, the exe is replaced and the new build runs the next time Oryx starts.
