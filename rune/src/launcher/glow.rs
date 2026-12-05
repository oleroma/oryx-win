//! The glow, the liquid's frame-time governor and the frame record.

use super::*;

impl State {
    // ---- frames ----------------------------------------------------------------------------------

    /// The glow for what's going on now.
    pub(super) fn glow_now(&self) -> Glow {
        let config = &self.store.config;
        let working = |done_at: Option<Instant>, busy: bool, writing: bool| match done_at {
            Some(at) if at.elapsed() < GLOW_END => Some(Glow::Ending(at)),
            Some(_) => None,
            None if writing => Some(Glow::Writing),
            None if busy => Some(Glow::Waiting),
            None => None,
        };
        if let Some(reply) = &self.reply
            && let Some(glow) = working(reply.done_at, !reply.done, !reply.text.is_empty())
        {
            return glow;
        }
        if self.card_shows()
            && let Some(card) = &self.card
            && let Some(glow) = working(card.phase.done_at(), card.phase == CardPhase::Waiting, !card.text.is_empty())
        {
            return glow;
        }
        if self.page.is_some() && page::loading() {
            return Glow::Waiting;
        }
        if let Some(at) = self.pulse_at
            && at.elapsed() < Duration::from_millis(650)
        {
            return Glow::Pulse(at);
        }
        // A pinned item glows all the time it's chosen.
        if self.pinned {
            return Glow::Pinned;
        }
        if self.chip.is_some() && config.glow_style().brightness > 0.0 {
            return Glow::Chosen;
        }
        Glow::Off
    }

    /// The colour of an item's icon, for the glow and the colour poured in on choosing it.
    pub(super) fn tint_of(&mut self, id: &str) -> Option<[f32; 3]> {
        if let Some(&tint) = self.tints.get(id) {
            return tint;
        }
        let item = self.deck.items.iter().find(|item| item.id == id)?.clone();
        let host =
            deck::site_host(&item).or_else(|| ai::ask_badge(&item, &self.store.config).map(|(h, _)| h.to_string()));
        let tint = deck::icon_app(&item)
            .and_then(|app| self.icon_tints.get(app))
            .or_else(|| host.as_ref().and_then(|h| self.icon_tints.get(&format!("site:{h}"))))
            .copied()
            .flatten();
        self.tints.insert(id.to_string(), tint);
        tint
    }

    /// The Animation settings as the frame-time governor lets them run now, as the GPUI Oryx's
    /// `governed`: its frame rate and liquid rate, the grid picked for this PC from the liquid's
    /// measured steps (never coarser on a busy PC), and its sparkles.
    pub(super) fn governed(&mut self, power: oryx_win::frame_gov::Power, hz: i32) -> oryx_win::goo::Physics {
        let mut physics = self.store.config.goo_physics();
        let (fps, detail, rate) = oryx_win::goo::quality_for(&physics, power.mode());
        let mode = fps.map_or(power.mode(), engine::governor::Mode::Custom);
        let detail = detail.round() as i32;
        let rate = rate.round() as i32;
        let key = (detail, rate, power, hz, fps.unwrap_or(0));
        let cells = match self.goo_cells {
            Some((k, cells)) if k == key => cells,
            _ => {
                let goo = self.shared.goo.lock().unwrap();
                if goo.step_ms(engine::governor::CELLS[0]).is_some() {
                    let cells =
                        engine::governor::pick_cells(mode, hz, detail, rate, |c| goo.step_ms(c).unwrap_or(f32::MAX));
                    crate::log::line(&format!(
                        "goo grid: {cells} cells (Liquid detail {detail}, rate {rate}, {power:?}, {mode:?}, {hz} Hz)"
                    ));
                    self.goo_cells = Some((key, cells));
                    cells
                } else {
                    detail
                }
            }
        };
        let base = engine::governor::Base {
            liquid_cells: cells,
            liquid_hz: rate,
            sparkles: 1.0,
            rim_lobes: oryx_win::spring::RIM_LOBES,
        };
        self.gov.set(power, fps, hz, base);
        let plan = self.gov.plan();
        physics.fps = plan.fps as f32;
        physics.rate = plan.liquid_hz as f32;
        physics.detail = cells as f32;
        physics.sparkle_count = (physics.sparkle_count * plan.sparkles).round();
        physics
    }

    /// Each tick: things waited for, the frame rate's brake, and the readied frame's landing.
    /// The frame record, kept always, written once a second.
    pub(super) fn write_frame_record(&mut self) {
        if self.gov_written.elapsed() < Duration::from_secs(1) {
            return;
        }
        let Some(csv) = self.gov.recorder.take_csv() else { return };
        self.gov_written = Instant::now();
        std::thread::spawn(move || {
            let path = oryx_win::sys::paths::engine_frames();
            if let Some(dir) = path.parent() {
                _ = std::fs::create_dir_all(dir);
            }
            _ = std::fs::write(path, csv);
        });
    }

    /// The engine's debug line (Settings → Animation → Debug), as the GPUI Oryx has it.
    pub(super) fn engine_debug_line(&self, clock: f64) -> String {
        let mut line = format!("{}   {}", self.gov.line(), self.gov.recorder.countdown(clock));
        let tune = engine::tune::status();
        if !tune.is_empty() && !tune.contains("no file") {
            line = format!("{line}   {tune}");
        }
        format!("{line}   {}", engine::link::status())
    }
}
