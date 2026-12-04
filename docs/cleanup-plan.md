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
2. **Complexity limits in full-check** (a Cargo.toml change, but it changes what full-check fails
   on: Olex tests it himself). Turn on `cognitive_complexity` and `too_many_lines` as warnings in
   Cargo.toml `[lints.clippy]` (clippy already runs with `-D warnings`), with loose limits in
   `clippy.toml` so today's code passes, and list the functions closest to them. Allow today's worst
   offenders by name (`#[allow]` with a one-line reason) rather than raising the limits for
   everyone. Keep the lints off for `engine/`.
3. **Split the worst functions,** one area per branch, worst first: the launcher (`render_launcher`,
   `run_item`, `refresh_results`), then `page.rs work`, the settings window (`ai_page`, `hints`),
   then `goo.rs fit` and `mod.rs run`. Add tests first where a function has none (pure logic first;
   drawing code can't be unit tested, so split it without changing what it draws). After each,
   remove its `#[allow]` and lower the limits.
4. **Split the huge files** by responsibility while doing step 3 (no file over ~1,500 lines):
   `launcher.rs` first.
5. **Style pass** per area, alongside step 3: named constants for bare numbers (sizes, colours,
   timings), `match` for nested ifs, early returns. Don't churn code you aren't otherwise touching.
