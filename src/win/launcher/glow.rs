//! The glow, the liquid's frame-time governor and what lies on the liquid.

use super::*;

impl Launcher {
    /// Notes the glow for this frame and keeps frames coming with the display's own while it
    /// shows; they stop once it's off.
    pub(super) fn tick_glow(&mut self, glow: Glow, window: &mut Window) {
        if std::mem::discriminant(&glow) != std::mem::discriminant(&self.glow.glow_now) {
            // Ending to Off needs no easing: the fade has already gone to nothing.
            self.glow.glow_was = if matches!(glow, Glow::Off) { Glow::Off } else { self.glow.glow_now };
            self.glow.glow_changed = std::time::Instant::now();
        }
        self.glow.glow_now = glow;
        // The goo in the tab's frame is never quite still: it moves on all the while the
        // launcher shows, in the glow's own steps, so it's drawn no more often than that.
        match glow {
            Glow::Writing => self.goo.keep_stirred(0.35),
            Glow::Waiting => self.goo.keep_stirred(0.15),
            _ => {}
        }
        if self.liquid.goo_secs > 3600.0 {
            // Kept small, so its steps stay exact however long Oryx runs.
            self.liquid.goo_since = std::time::Instant::now();
            self.liquid.goo_secs = 0.0;
        }
        // The liquid steps on its own thread; it's drawn anew at its Frame rate while it runs
        // fast, so a shake or a swirl is smooth, and no more than the glow while it only drifts.
        self.goo.keep_alive();
        let fps = self.goo.physics().fps.max(GLOW_RATE);
        let rate = if self.liquid.goo_shown.quick > GOO_QUICK { fps } else { GLOW_RATE };
        let secs = (self.liquid.goo_since.elapsed().as_secs_f32() * rate).floor() / rate;
        let newest = self.goo.field();
        // A new grid (the frame grew or shrank) is taken at once, so the liquid fits its frame.
        let regrid = (newest.width, newest.height, newest.cell)
            != (self.liquid.goo_shown.width, self.liquid.goo_shown.height, self.liquid.goo_shown.cell);
        if secs > self.liquid.goo_secs || regrid {
            self.liquid.goo_shown = newest;
            self.liquid.goo_secs = secs;
            // The sound follows how the liquid churns (a click held on by its eddies).
            let [energy, fx, fy, curl, shear] = self.liquid.goo_shown.churn;
            self.sound.liquid(energy, (fx, fy), curl, shear);
            self.governor_frame(rate >= fps);
        }
        window.request_animation_frame();
        if glow == Glow::Off {
            self.glow.glow_running = false;
            return;
        }
        if !std::mem::replace(&mut self.glow.glow_running, true) {
            self.glow.glow_since = std::time::Instant::now();
        }
    }

    /// The Animation settings `physics` as the frame-time governor lets them run now: its frame
    /// rate, liquid cells, liquid rate, sparkles and rim lobes (see `oryx_win::frame_gov`).
    pub(super) fn governed(&mut self, mut physics: oryx_win::goo::Physics) -> oryx_win::goo::Physics {
        let (power, screen_hz) = self.gov.power_watch.now(self.hwnd());
        // The grid this PC runs at, picked from the liquid's measured steps (once they are): the
        // finest level at or under Liquid detail that fits the frame. The governor only ever
        // brakes it one level lower.
        // Picked again only when those settings change, not as the frame grows or shrinks.
        // Each power mode's quality: Oryx's defaults, or what Settings → Animation sets for it.
        let (fps, detail, rate) = oryx_win::goo::quality_for(&physics, power.mode());
        let mode = fps.map_or(power.mode(), engine::governor::Mode::Custom);
        let detail = detail.round() as i32;
        let rate = rate.round() as i32;
        let key = (detail, rate, power, screen_hz, fps.unwrap_or(0));
        let cells = match self.liquid.goo_cells {
            Some((k, cells)) if k == key => cells,
            _ if self.goo.step_ms(engine::governor::CELLS[0]).is_some() => {
                let goo = &self.goo;
                let cells =
                    engine::governor::pick_cells(mode, screen_hz, detail, rate, |c| goo.step_ms(c).unwrap_or(f32::MAX));
                log::info!(
                    "Goo grid: {cells} cells (Liquid detail {detail}, rate {rate}, {power:?}, {mode:?}, {screen_hz} Hz)"
                );
                self.liquid.goo_cells = Some((key, cells));
                cells
            }
            _ => detail,
        };
        let base = engine::governor::Base {
            liquid_cells: cells,
            liquid_hz: rate,
            sparkles: 1.0,
            rim_lobes: oryx_win::spring::RIM_LOBES,
        };
        self.gov.frame_gov.set(power, fps, screen_hz, base);
        let plan = self.gov.frame_gov.plan();
        physics.fps = plan.fps as f32;
        physics.rate = plan.liquid_hz as f32;
        // The grid stays at the level picked for this PC: a busy PC slows the frame rate only, it
        // never makes the liquid coarser (Olex: no busy-PC brake).
        physics.detail = cells as f32;
        physics.sparkle_count = (physics.sparkle_count * plan.sparkles).round();
        self.liquid.tab_spring.set_rim_lobes(plan.rim_lobes);
        physics
    }

    /// The goo drew a new frame: at the governor's rate when `animated` (it moves fast), else at
    /// the glow's slow drift, which the governor doesn't judge. Its record is written at most
    /// once a second.
    pub(super) fn governor_frame(&mut self, animated: bool) {
        let work = self.gov.render_ms + crate::win::shape::take_goo_ms();
        let liquid = self.goo.take_work_ms();
        if !animated {
            self.gov.frame_gov.pause();
            return;
        }
        let now = self.gov.gov_clock.elapsed().as_secs_f64() * 1000.0;
        self.gov.frame_gov.frame(now, work, liquid);
        if self.gov.gov_written.elapsed() >= std::time::Duration::from_secs(1)
            && let Some(csv) = self.gov.frame_gov.recorder.take_csv()
        {
            self.gov.gov_written = std::time::Instant::now();
            std::thread::spawn(move || {
                let path = crate::win::paths::engine_frames();
                if let Some(dir) = path.parent() {
                    _ = std::fs::create_dir_all(dir);
                }
                _ = std::fs::write(path, csv);
            });
        }
    }

    /// The engine's debug line (Settings → Animation → Debug), over the input's top left.
    pub(super) fn engine_debug_line(&self, cx: &App) -> Option<gpui::AnyElement> {
        if !Store::get(cx).config.engine_debug() {
            return None;
        }
        let now = self.gov.gov_clock.elapsed().as_secs_f64() * 1000.0;
        let mut text = format!("{}   {}", self.gov.frame_gov.line(), self.gov.frame_gov.recorder.countdown(now));
        // What the last look at tune.json found, once there is a file.
        let tune = engine::tune::status();
        if !tune.is_empty() && !tune.contains("no file") {
            text = format!("{text}   {tune}");
        }
        // Which engine runs: the built-in one, or engine.dll (engine::link).
        text = format!("{text}   {}", engine::link::status());
        Some(
            div()
                .absolute()
                .left(px(self.outline.left + 14.0))
                .top(px(self.outline.top - self.root_y() + 2.0))
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        )
    }

    /// What the glow in the panel shows now.
    pub(super) fn glow(&self) -> Glow {
        let glow = self.answer_glow();
        // A pinned item glows all the time it's chosen, under any answer's own light.
        let glow = if glow == Glow::Off && self.pinning.pinned { Glow::Pinned } else { glow };
        // Any chosen item's tab glows white all the while it's chosen; a pinned one in rainbow.
        let glow = if glow == Glow::Off && self.chip.is_some() { Glow::Chosen } else { glow };
        match self.pulse_at {
            Some(at)
                if at.elapsed() < PULSE
                    && matches!(glow, Glow::Off | Glow::Ending(_) | Glow::Pinned | Glow::Chosen) =>
            {
                Glow::Pulse(at)
            }
            _ => glow,
        }
    }

    /// The glow of the answer, under the pulse.
    pub(super) fn answer_glow(&self) -> Glow {
        let ending = |at: Option<std::time::Instant>| match at {
            Some(at) if at.elapsed() < GLOW_END => Glow::Ending(at),
            _ => Glow::Off,
        };
        if let Some(reply) = &self.reply {
            return if !reply.done && reply.text.is_empty() {
                Glow::Waiting
            } else if !reply.done {
                Glow::Writing
            } else {
                ending(reply.done_at)
            };
        }
        match &self.card {
            Some(card) if card.phase == CardPhase::Waiting => Glow::Waiting,
            Some(card) if card.phase == CardPhase::Writing => Glow::Writing,
            Some(card) if !card.text.is_empty() || !card.passages.is_empty() => ending(card.phase.done_at()),
            _ if self.page.is_some() && crate::win::page::loading() => Glow::Waiting,
            _ => Glow::Off,
        }
    }

    /// What lies on the liquid, for Shallows, in DIPs in the frame's box: the letters typed (as
    /// the input lays them out) and the chosen tab's icon and label (as the deck sets them in
    /// its pill). `from_window` and `from_tab` are where the box's top left is in the window's
    /// and in the tab's own places. None while Shallows is off.
    pub(super) fn shallow_marks(
        &self,
        from_window: (f32, f32),
        from_tab: (f32, f32),
        window: &Window,
        cx: &App,
    ) -> Vec<oryx_win::shallows::Mark> {
        use oryx_win::shallows::{Mark, glyph};
        let mut marks = Vec::new();
        if self.goo.physics().shallow >= 1.0 {
            return marks;
        }
        let input = self.input.read(cx);
        if let Some((_, line)) = input.cursor_layout() {
            let size = f32::from(line) * INPUT_GLYPH_EM;
            let text = input.value();
            for (at, ch) in text.char_indices().take(SHALLOW_MOST_LETTERS) {
                if ch.is_whitespace() {
                    continue;
                }
                let Some(b) = input.range_to_bounds(&(at..at + ch.len_utf8())) else { continue };
                let (left, right) = (f32::from(b.left()) - from_window.0, f32::from(b.right()) - from_window.0);
                let middle = f32::from(b.center().y) - from_window.1;
                marks.extend(glyph(ch, left, right, middle, size));
            }
        }
        if let Some((left, right, top)) = self.deck_spots.tab_at.get() {
            let label = self.chip_item().map_or(SEARCH_LABEL, |item| item.label.as_str());
            let look = self.deck_look;
            let middle = top + (look.cell_height() - PILL_GAP) / 2.0 - from_tab.1;
            let icon = left + look.room - PILL_GAP / 2.0 - from_tab.0;
            let half = look.tile / 2.0;
            marks.push(Mark {
                left: icon,
                top: middle - half,
                right: icon + look.tile,
                bottom: middle + half,
                round: look.tile_round(),
            });
            if look.labels {
                let text = cx.text_system();
                let font = text.resolve_font(&gpui::font(cx.theme().font_family.clone()));
                let size = window.rem_size() * 0.875;
                let end = right - (look.room - PILL_GAP / 2.0) - from_tab.0;
                let mut x = icon + look.tile + look.room;
                for ch in label.chars() {
                    let advance = text.advance(font, size, ch).map_or(f32::from(size) * 0.55, |a| f32::from(a.width));
                    if x + advance > end {
                        break;
                    }
                    marks.extend(glyph(ch, x, x + advance, middle, f32::from(size)));
                    x += advance;
                }
            }
        }
        marks
    }

    /// The colour of the chosen item's icon, for the glow's light, so it shows on white pages
    /// too. None while there's no chip, its icon hasn't loaded, or it has no colour.
    pub(super) fn chip_tint(&mut self, cx: &App) -> Option<[f32; 3]> {
        use oryx_win::glow::icon_tint;
        let item = self.chip_item()?.clone();
        let store = Store::get(cx);
        let decoded = |image: &gpui::Image| -> Option<[f32; 3]> {
            let format = image::ImageFormat::from_extension(image.format.extension())?;
            let pixels = image::load_from_memory_with_format(&image.bytes, format).ok()?.into_rgba8();
            icon_tint(pixels.pixels().map(|p| p.0))
        };
        // Where the icon shows from, in the order the deck draws it.
        let file = deck::icon_file(&item).filter(|path| store.file_icons.contains_key(*path));
        let app = deck::icon_app(&item).filter(|id| self.icons.contains_key(*id));
        let host = deck::site_host(&item).or_else(|| ai::ask_badge(&item, &store.config).map(|(h, _)| h.to_string()));
        let key = match (file, app, &host) {
            (Some(path), _, _) => format!("file:{path}"),
            (None, Some(id), _) => format!("app:{id}"),
            (None, None, Some(host)) if self.site_icons.contains_key(host) => format!("site:{host}"),
            _ => return None,
        };
        if let Some(&tint) = self.tints.get(&key) {
            return tint;
        }
        let tint = match (file, app, &host) {
            (Some(path), _, _) => decoded(store.file_icons.get(path)?),
            (None, Some(id), _) => {
                let image = self.icons.get(id)?;
                icon_tint(image.as_bytes(0)?.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0], p[3]]))
            }
            (None, None, Some(host)) => decoded(self.site_icons.get(host)?),
            _ => None,
        };
        // Kept even when there's no colour, so a grey icon isn't looked at every frame.
        self.tints.insert(key, tint);
        tint
    }
}

/// Draws the launcher again once `wait` has passed, so a fading glow ends on time.
pub(super) fn redraw_after(wait: Duration, cx: &mut Context<Launcher>) {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(wait).await;
        _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

/// The glow's light at this frame, `secs` since it began, in `style`. The waiting light and
/// the pulse take the colour `tint` when there is one, else they're white.
pub fn glow_layers(
    glow: Glow,
    secs: f32,
    style: oryx_win::glow::Style,
    tint: Option<[f32; 3]>,
) -> Vec<oryx_win::glow::Layer> {
    use oryx_win::glow::{Light, fading, layers};
    let light = |light, strength| layers(light, secs, strength, style);
    match glow {
        Glow::Off => Vec::new(),
        // Something being worked on (a model loading, an answer on its way, a page loading)
        // glows rainbow; white is only for which item is chosen.
        Glow::Waiting => light(Light::Writing, WORKING_GLOW),
        Glow::Writing => light(Light::Writing, 1.0),
        Glow::Pinned => light(Light::Writing, PIN_GLOW),
        Glow::Chosen => light(Light::Waiting(None), CHOSEN_GLOW),
        Glow::Ending(at) => light(Light::Writing, fading(glow_secs(at) / GLOW_END.as_secs_f32())),
        Glow::Pulse(at) => {
            // Up quickly, then dies away.
            let t = (glow_secs(at) / PULSE.as_secs_f32()).clamp(0.0, 1.0);
            let strength = if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
            light(Light::Waiting(tint), strength * strength.max(0.0))
        }
    }
}

/// The seconds since `since`, in the glow's steps.
pub(super) fn glow_secs(since: std::time::Instant) -> f32 {
    (since.elapsed().as_secs_f32() * GLOW_RATE).floor() / GLOW_RATE
}

/// Light shining inward from the rim of a panel with corners of `radii` (top-left, top-right,
/// bottom-right, bottom-left): a layer over the
/// panel, its size and shape, that takes no clicks or wheel turns, so what's under it works.
pub fn inner_light(layers: &[oryx_win::glow::Layer], radii: [f32; 4]) -> gpui::AnyElement {
    let shadows = layers
        .iter()
        .map(|l| gpui::BoxShadow {
            color: gpui::Rgba { r: l.color[0], g: l.color[1], b: l.color[2], a: l.color[3] }.into(),
            offset: gpui::point(px(l.offset[0]), px(l.offset[1])),
            blur_radius: px(l.blur),
            spread_radius: px(l.spread),
            inset: true,
        })
        .collect::<Vec<_>>();
    div()
        .absolute()
        .inset_0()
        .rounded_tl(px(radii[0]))
        .rounded_tr(px(radii[1]))
        .rounded_br(px(radii[2]))
        .rounded_bl(px(radii[3]))
        .when(!shadows.is_empty(), |this| this.shadow(shadows))
        .into_any_element()
}

/// The main panel with its glow shining in from its rim, as it is at this frame.
pub(super) fn panel_with_glow(
    panel: gpui::Stateful<gpui::Div>,
    glow: GlowFrame,
    radii: [f32; 4],
    shade: gpui::AnyElement,
    measure: gpui::AnyElement,
) -> gpui::AnyElement {
    div().flex_none().relative().child(panel).child(shade).child(glow.light(radii)).child(measure).into_any_element()
}
