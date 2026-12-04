# Code cleanup plan

Bring oryx-win up to the shared code rules: AGENTS.md step 2 (read `.agents/docs/style.md` before
writing code, every bug fix adds a test, scratch files go in `build/`) and complexity limits in the
full checks. One feature branch per step. Refactors only: behaviour doesn't change, and the tests
pass before and after. Show Olex each step's plan before starting it, and tick steps off here as they merge.

`engine/` is a copy of the shared engine from `oleroma/modules`: leave it alone here. Its cleanup
is in modules' own plan and arrives through the engine sync PRs. The numbers below leave it out.

## Where it stands (audit of main, 2026-12-04)
- Stray files: none. Nothing built or scratch is committed.
- Complexity (Rust, app code only): 1,688 functions; 19 over 100 lines, 13 with CCN over 25,
  31 with more than 6 parameters. Worst: `render_launcher` (`launcher.rs`, 877 lines, CCN 65),
  `hints` (`settings.rs`, 109 lines, CCN 103, probably one big `match`), `work` (`page.rs`,
  275 lines, CCN 63), `fit` (`goo.rs`, 180 lines, CCN 41), `run_item` (`launcher.rs`, CCN 35),
  `run` (`mod.rs`, 187 lines, CCN 35), `ai_page` (`settings_window.rs`, 270 lines).
- Huge files: `launcher.rs` 5,688 lines, `settings_window.rs` 3,229, `goo.rs` 3,149, `page.rs`
  1,540, `raster.rs` 1,459, `ai.rs` 1,236.
- Style: about 770 lines with bare numbers, 35 ifs nested 6+ levels.
- Tests: 278 `#[test]`s, all inside the code files (no separate test files). Only 1 of 15 fix
  commits since October added a test.
- Nothing was run: the app builds only on Windows (GPUI needs `fxc.exe`). full-check already runs
  `cargo clippy --all-targets -D warnings` and the tests. Run them on the PC first.

## Plan
1. ✅ **Baseline.** Run quick-test and full-check on the PC on main and note the result (test count
   too), so later steps can show nothing broke.
   Result (PC, main at 882194d, 2026-12-04): all pass, 0 clippy warnings.
   - quick-test (`cargo test --lib`): 236 passed, 0 failed, 2 ignored.
   - full-check: clippy clean; `cargo test --bins` 4 passed; `rune` clippy clean and 5 passed.
   - Total 245 passed + 2 ignored = all 247 `#[test]`s in `src/` and `rune/`.
   - Full-check took about a minute (light build, warm caches).
2. ✅ **Complexity limits in full-check** (a Cargo.toml change, but it changes what full-check fails
   on: Olex tests it himself). Turn on `cognitive_complexity` and `too_many_lines` as warnings in
   Cargo.toml `[lints.clippy]` (clippy already runs with `-D warnings`), with loose limits in
   `clippy.toml` so today's code passes, and list the functions closest to them. Allow today's worst
   offenders by name (`#[allow]` with a one-line reason) rather than raising the limits for
   everyone. Keep the lints off for `engine/`.
   Done (2026-12-04): limits are cognitive complexity 20 and 100 lines (clippy's own count:
   code lines only, no blanks or comments). These 30 functions carry `#[expect]` until step 3 splits
   them (`expect`, not `allow`, so clippy fails once one is split and the line is left behind):
   - `launcher.rs`: `render_launcher` (772 lines, complexity 30), `render_deck` (207), `new` (170),
     `finish_show` (116)
   - `settings_window.rs`: `ai_page` (264), `sources_page` (261), `item_editor` (196),
     `look_page` (173), `deck_board` (148), `new` (101)
   - `page.rs`: `work` (262 lines, complexity 26), `make` (111)
   - ~~`goo.rs`: `fit` (161 lines, complexity 31), `flow_step` (144), `make_field` (107)~~ split
   - `mod.rs`: `run` (170); `settings.rs`: `hints` (107); `sys/ai.rs`: `try_ask` (105)
   - `rune/`: `view.rs` `lay_out` (268 lines, complexity 27), `settings/sources.rs` `ai` (206) and
     `sources` (180), `settings/deck.rs` `editor` (209) and `board` (112), `settings/pages.rs`
     `look` (197) and `remap_table` (115), `gfx.rs` `upload` (148), `answers.rs` `view` (115),
     `main.rs` `run` (114), `launcher.rs` `State::new` (102) and `poll` (101)
   Closest under the limits: complexity `converts` (units.rs, 20), a test in ai.rs (19), `find`
   (kiwix.rs, 18), `refresh_results` (17), `math` (calc.rs, 16); lines `run_item` (99),
   `memory_items` and `main_model_items` (settings_window.rs, 96 and 95), `fields` (shape.rs, 93).
3. **Split the worst functions,** one area per branch, worst first: the launcher (`render_launcher`,
   `run_item`, `refresh_results`), then `page.rs work`, the settings window (`ai_page`, `hints`),
   then `goo.rs fit` and `mod.rs run`. Add tests first where a function has none (pure logic first;
   drawing code can't be unit tested, so split it without changing what it draws). After each,
   remove its `#[allow]` and lower the limits.
   Order (Olex 2026-12-04): code both Oryx versions share first (the goo, then the page popup and
   AI), then Rune's own, and the GPUI-only functions last, or never if GPUI Oryx is removed first.
   - ✅ The goo (`goo.rs`): `fit`, `flow_step` and `make_field` split into named steps, with two
     new tests for `fit` (growing keeps the liquid in place, outside the shape is wall). A
     single-threaded run through moves, resizes, a reshape and typing gave the same state to the
     last bit before and after.
   - ✅ The page popup and AI: `page.rs` `work` is one small function per ask, `make` hands its
     four page handlers to named functions, `ai.rs` `try_ask` is picking the model, gathering
     the sources and streaming the answer, and `settings.rs` `hints` is a table. New tests: the
     preconnect page and the hints table (each names a real page, once).
   - ✅ Rune (PR #104): `view.rs` `lay_out` is the rim, the deck's rows and its pills; `run`,
     `State::new`, `poll`, `upload` and the answers view hand their parts to named functions;
     the settings pages (`ai`, `sources`, `editor`, `board`, `look`, `remap_table`) build each
     group in its own function. New test: `column_tops`.
   - ✅ GPUI Oryx (PR #104): `run` is a `Listener` for the shell's events; the settings window's
     pages build each group in its own function; the launcher's ~100 fields are grouped
     (`Drags`, `Hold`, `Pinning`, `PromptFit`, `DeckSpots`, `Liquid`, `Governor`, `GlowClock`) so
     `new` fits, and `render_launcher` is the frame's geometry, the input's frame and its liquid,
     the handles, the results and the panel, each made by its own function in the same order.
   No `#[expect]` for these limits is left anywhere.
4. ✅ **Split the huge files** by responsibility while doing step 3 (no file over ~1,500 lines):
   `src/win/launcher/` (deck_pills, drag, glow, layout, render, replies, results),
   `src/win/settings_window/` (one file per big page), `src/goo/` (physics, sim, grid, runner,
   tests), `rune/src/view/` (layout, parts, drag) and `rune/src/launcher/` (deck_pills, glow,
   replies, results). The longest left: `sys/page.rs` (1,607), `win/launcher/mod.rs` (1,467).
5. **Style pass** per area, alongside step 3: named constants for bare numbers (sizes, colours,
   timings), `match` for nested ifs, early returns. Don't churn code you aren't otherwise touching.
