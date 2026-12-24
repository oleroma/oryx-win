//! The liquid's own thread: the launcher hands it what happens and draws the newest field.

use super::*;

impl Default for Runner {
    fn default() -> Self {
        // The shared engine's liquid ([`crate::liquid`]); [`Goo`] was oryx-win's own.
        let goo = crate::liquid::EngineGoo::default();
        let shared = Arc::new(Shared {
            inbox: std::sync::Mutex::new(Inbox {
                asks: Vec::new(),
                until: std::time::Instant::now(),
                frame: None,
                rested: false,
                stop: false,
            }),
            wake: std::sync::Condvar::new(),
            field: std::sync::Mutex::new(goo.field()),
            work_ns: std::sync::atomic::AtomicU64::new(0),
            costs: std::sync::Mutex::new((Vec::new(), 0.0, 0.0)),
            fed: std::sync::Mutex::new(Vec::new()),
        });
        let physics = goo.physics;
        let engine = goo.vals().to_vec();
        let work = shared.clone();
        _ = std::thread::Builder::new().name("goo".into()).spawn(move || run(goo, work));
        Runner { shared, physics, engine, sent: None, text: None, chip: false }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.stop = true;
        }
        self.shared.wake.notify_one();
    }
}

impl Runner {
    pub(super) fn ask(&self, ask: Ask) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.asks.push(ask);
        }
    }

    /// Keeps it moving for a while yet: the launcher calls this every frame it shows.
    pub fn keep_alive(&self) {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            let was = inbox.until;
            inbox.until = std::time::Instant::now() + std::time::Duration::from_millis(300);
            if was <= std::time::Instant::now() {
                inbox.rested = true;
                self.shared.wake.notify_one();
            }
        }
    }

    /// See [`Goo::fit`]; sent on only when something changed.
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        if self.sent.as_ref().is_some_and(|(s, a, h)| s == shape && *a == at && *h == half) {
            return;
        }
        self.sent = Some((shape.to_vec(), at, half));
        self.ask(Ask::Fit((shape.to_vec(), at, half)));
    }

    pub fn typed(&self, at: (f32, f32), added: bool) {
        self.ask(Ask::Typed(at, added));
    }

    /// The text on the liquid as Goo lab gives it: `w` × `h` device px of cover (0..255),
    /// centred on the frame's box, `scale` device px a DIP, and the parts of it with zones of
    /// their own (`engine::host::Host::set_text_parts`); sent on only when it changed.
    pub fn text(&mut self, w: u32, h: u32, cover: Vec<u8>, scale: f32, parts: Vec<engine::host::Part>) {
        let key = (w, h, scale.to_bits(), cover, parts);
        if self.text.as_ref() != Some(&key) {
            self.ask(Ask::Text(w, h, key.3.clone(), scale, key.4.clone()));
            self.text = Some(key);
        }
    }

    /// What lies on the liquid (see [`crate::shallows`]: rounded boxes, DIPs in the frame's
    /// box), drawn as the text's cover at one device px a DIP.
    pub fn marks(&mut self, marks: Vec<crate::shallows::Mark>) {
        let Some((shape, ..)) = &self.sent else { return };
        let size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        let (w, h) = (size.0.ceil().max(1.0) as u32, size.1.ceil().max(1.0) as u32);
        let cover = (0..w * h)
            .map(|k| {
                let (x, y) = ((k % w) as f32 + 0.5, (k / w) as f32 + 0.5);
                let d = marks.iter().map(|m| m.distance(x, y)).fold(f32::MAX, f32::min);
                ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect();
        self.text(w, h, cover, 1.0, Vec::new());
    }

    pub fn switch(&self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        self.ask(Ask::Switch(forward, at, colour));
    }

    pub fn keep_stirred(&self, level: f32) {
        self.ask(Ask::KeepStirred(level));
    }

    /// The launcher opened: one burst of random swirls (see `EngineGoo::burst`).
    pub fn burst(&self) {
        self.ask(Ask::Burst);
    }

    pub fn set_physics(&mut self, physics: Physics) {
        if physics != self.physics {
            self.physics = physics;
            self.ask(Ask::Physics(physics));
        }
    }

    /// The engine's settings (Settings → Animation, Goo lab's), sent on only when they changed.
    pub fn set_engine(&mut self, vals: &[f32]) {
        if vals != self.engine.as_slice() {
            self.engine = vals.to_vec();
            self.ask(Ask::Engine(vals.to_vec()));
        }
    }

    pub fn physics(&self) -> &Physics {
        &self.physics
    }

    /// How long its steps took since this was last asked, ms.
    pub fn take_work_ms(&self) -> f32 {
        self.shared.work_ns.swap(0, std::sync::atomic::Ordering::Relaxed) as f32 / 1e6
    }

    /// What a step takes at `cells` (a grid level), ms, on the shape as it is now: measured once at
    /// launch, scaled by area since. None until it has been measured.
    pub fn step_ms(&self, cells: i32) -> Option<f32> {
        let c = self.shared.costs.lock().ok()?;
        let (costs, measured, now) = &*c;
        let ms = costs.iter().find(|&&(level, _)| level == cells)?.1;
        Some(if *measured > 0.0 { ms * now / measured } else { ms })
    }

    /// Runs it on the graphics chip (`on`): its steps' input is then taken with
    /// [`Runner::take_fed`] and run there, and the maps read back come in with
    /// [`Runner::read_back`].
    pub fn set_chip(&mut self, on: bool) {
        if on != self.chip {
            self.chip = on;
            self.ask(Ask::Chip(on));
        }
    }

    /// The steps' input since the last call, for the liquid on the graphics chip. Call once a
    /// frame: it's what the liquid there moves on by, a step a frame at whatever rate the screen
    /// shows them.
    pub fn take_fed(&self) -> Vec<engine::fluid::FluidInput> {
        // Taken before it's told of the frame, so what it makes for this one goes in the next.
        let fed = self.shared.fed.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default();
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.frame = Some(std::time::Instant::now());
        }
        self.shared.wake.notify_one();
        fed
    }

    /// The graphics chip's maps after a step, read back.
    pub fn read_back(&self, out: engine::fluid::FluidOutput) {
        self.ask(Ask::ReadBack(out));
        self.shared.wake.notify_one();
    }

    /// The newest liquid it has stepped to.
    pub fn field(&self) -> Arc<Field> {
        self.shared.field.lock().map(|f| f.clone()).unwrap_or_default()
    }
}

/// The liquid's thread: takes what was asked, steps it on in real time (on the graphics chip, with
/// each frame shown), hands the launcher each new state, and sleeps while it isn't shown.
pub(super) fn run(mut goo: crate::liquid::EngineGoo, shared: Arc<Shared>) {
    let mut last = std::time::Instant::now();
    let mut measuring = false;
    loop {
        let (asks, frame) = {
            let Ok(mut inbox) = shared.inbox.lock() else { return };
            // On the graphics chip there's nothing to do until a frame shows or something is read
            // back from it: sleeping as long as a step instead made the steps' rate its own.
            let idle = |inbox: &Inbox| goo.chip && inbox.frame.is_none() && inbox.asks.is_empty();
            while !inbox.stop && (std::time::Instant::now() >= inbox.until || idle(&inbox)) {
                let Ok(woken) = shared.wake.wait(inbox) else { return };
                inbox = woken;
            }
            if inbox.stop {
                return;
            }
            if std::mem::take(&mut inbox.rested) {
                last = std::time::Instant::now();
            }
            (std::mem::take(&mut inbox.asks), inbox.frame.take())
        };
        let asked = !asks.is_empty();
        let mut fitted = false;
        for ask in asks {
            fitted |= matches!(ask, Ask::Fit(_));
            match ask {
                Ask::Fit((shape, at, half)) => goo.fit(&shape, at, half),
                Ask::Typed(at, added) => goo.typed(at, added),
                Ask::Switch(forward, at, colour) => goo.switch(forward, at, colour),
                Ask::Physics(physics) => goo.set_physics(physics),
                Ask::Engine(vals) => goo.set_engine(&vals),
                Ask::KeepStirred(level) => goo.keep_stirred(level),
                Ask::Burst => goo.burst(),
                Ask::Text(w, h, cover, scale, parts) => goo.set_text(w, h, &cover, scale, &parts),
                Ask::Chip(on) => {
                    goo.chip = on;
                }
                Ask::ReadBack(out) => goo.read_back(out),
            }
        }
        if fitted && let Ok(mut c) = shared.costs.lock() {
            c.2 = goo.area();
            if !measuring && let Some(costing) = goo.costing() {
                // The first shape: time a few steps at each grid level, once, on a thread of its
                // own (the liquid starts meanwhile), so the launcher picks the grid this PC runs
                // at (`engine::governor::pick_cells`).
                measuring = true;
                let area = c.2;
                let to = shared.clone();
                _ = std::thread::Builder::new().name("goo-costs".into()).spawn(move || {
                    let costs = costing.measure();
                    if let Ok(mut c) = to.costs.lock() {
                        (c.0, c.1) = (costs, area);
                    }
                });
            }
        }
        let now = std::time::Instant::now();
        let before = goo.steps;
        if let Some(at) = if goo.chip { frame } else { Some(now) } {
            goo.advance(at.saturating_duration_since(last).as_secs_f32());
            last = last.max(at);
        }
        if goo.chip {
            let made = goo.take_fed();
            if !made.is_empty()
                && let Ok(mut fed) = shared.fed.lock()
            {
                fed.extend(made);
                // A frame that wasn't drawn for a while doesn't pile up steps: only the newest few.
                let over = fed.len().saturating_sub(8);
                fed.drain(..over);
            }
        }
        if asked || goo.steps != before {
            if asked && goo.steps == before {
                goo.make_field();
            }
            let made = goo.field();
            if let Ok(mut field) = shared.field.lock() {
                *field = made;
            }
        }
        shared.work_ns.fetch_add(now.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        if !goo.chip {
            // Until the next step is due.
            std::thread::sleep(std::time::Duration::from_secs_f32(goo.wait()));
        }
    }
}
