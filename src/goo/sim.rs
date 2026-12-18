//! Stepping the liquid: fitting it to the frame, what it feels, and the fluid's own steps.

use super::*;

impl Goo {
    pub fn new(seed: u64) -> Self {
        let mut goo = Goo {
            energy: 0.0,
            slip: 0.0,
            drifters: [Drifter::default(); DRIFTERS],
            width: 0,
            height: 0,
            flow: (Vec::new(), Vec::new()),
            open: Vec::new(),
            near: Vec::new(),
            shape: Vec::new(),
            pressure: Vec::new(),
            depth: Vec::new(),
            still: (Vec::new(), Vec::new()),
            surface: Vec::new(),
            dye: Vec::new(),
            flakes: Vec::new(),
            shake: (0.0, 0.0, 0.0),
            place: None,
            carried: (0.0, 0.0),
            felt: None,
            rim: Vec::new(),
            cell: CELL,
            half_cells: 1.0,
            physics: Physics::default(),
            pour: None,
            tab: None,
            spare: (Vec::new(), Vec::new(), Vec::new()),
            spare_dye: Vec::new(),
            field: Arc::default(),
            steps: 0,
            left: 0.0,
            random: seed | 1,
        };
        for (i, drifter) in goo.drifters.iter_mut().enumerate() {
            drifter.at = ((i as f32 + 0.5) / DRIFTERS as f32, 0.3 + 0.4 * (i % 2) as f32);
        }
        goo
    }

    /// Fits the liquid to the goo's `shape` (its outline, in DIPs from its box's top left),
    /// that box's top left `at` on screen (DIPs), and its thickness `half` (DIPs, half of what
    /// it is across at one line, as a dot's radius): the liquid fills that box, and the shape's
    /// edge is its wall, so it swirls inside it. Cells stay square, so a taller or wider frame
    /// never stretches the liquid: it holds more of it, the liquid already there staying where
    /// it is on screen and running out into the new room, thin at first, flakes and all. A move
    /// sloshes it against the move; a resize stirs it.
    pub fn fit(&mut self, shape: &[(f32, f32)], at: (f32, f32), half: f32) {
        let (cell, w, h) = self.grid_for(shape);
        self.half_cells = (half / cell).max(1.0);
        let fresh = (w, h) != (self.width, self.height) || cell != self.cell;
        if fresh {
            self.regrid(at, cell, w, h);
        }
        self.feel_move(at, fresh);
        self.place = Some(at);
        if fresh || shape != self.shape.as_slice() {
            self.set_walls(shape);
        }
        if fresh {
            self.make_field();
        }
    }

    /// The cell size (DIPs) and the cells across and down for a frame of `shape`: square cells
    /// as fine as Liquid detail says while the frame fits in Full detail up to; a bigger frame
    /// gets coarser ones, so the grid never holds more.
    pub(super) fn grid_for(&self, shape: &[(f32, f32)]) -> (f32, usize, usize) {
        let (width, height) = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
        let fine = (self.physics.ripple * 2.0 * GRID_REACH / self.physics.detail.max(1.0)).max(FINEST_CELL);
        let area = (width * height).max(1.0);
        let cell = fine * (area.sqrt() / self.physics.full_detail.max(LEAST_FULL_DETAIL)).max(1.0);
        let cells = |across: f32| ((across / cell).round() as usize).max(FEWEST_CELLS);
        (cell, cells(width), cells(height))
    }

    /// Moves the liquid onto a grid of `w` by `h` cells of `cell` DIPs whose top left is at `at`:
    /// carried over from the grid it was on, or filled afresh the first time.
    pub(super) fn regrid(&mut self, at: (f32, f32), cell: f32, w: usize, h: usize) {
        let n = w * h;
        let (ow, oh) = (self.width, self.height);
        match self.place {
            Some(was) if ow > 0 && oh > 0 => self.carry_over(Regrid { was, old: self.cell, ow, oh, at, cell, w, h }),
            _ => {
                self.flow = (vec![0.0; n], vec![0.0; n]);
                self.pressure = vec![0.0; n];
                self.depth = vec![1.0; n];
                self.dye = vec![dye_of(BODY_DYE, BODY_ALPHA); n];
                self.flakes.clear();
            }
        }
        (self.width, self.height, self.cell) = (w, h, cell);
        self.still = (vec![0.0; n], vec![0.0; n]);
        self.surface = vec![0.0; n];
        self.spare = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        self.spare_dye = vec![[0.0; 4]; n];
        self.open = vec![true; n];
    }

    /// Carries the liquid from the grid it was on to the new one in `g`, each spot staying
    /// where it was on screen. The walls that moved push it, and the resize stirs it.
    pub(super) fn carry_over(&mut self, g: Regrid) {
        let Fields { flow, pressure, mut depth, dye } = self.remapped(&g);
        self.squeeze_in(&mut depth, &g);
        spill_over(&mut depth, g.w, g.h);
        (self.flow, self.pressure, self.depth, self.dye) = (flow, pressure, depth, dye);
        self.push_with_walls(&g);
        // Every flake stays where it was on screen: one the frame shrank past is pushed in with
        // the wall (`place_flakes`), none is added or taken away.
        for f in &mut self.flakes {
            f.at = g.to_new(f.at);
        }
        self.tab = self.tab.map(|p| g.to_new(p));
        if let Some((p, _)) = &mut self.pour {
            *p = g.to_new(*p);
        }
        let scale = g.old / g.cell;
        let change = ((g.w * g.h) as f32 / (g.ow * g.oh) as f32 * scale * scale).ln().abs() * RESIZE_STIR;
        self.stir(change.clamp(RESIZE_STIR_RANGE.0, RESIZE_STIR_RANGE.1));
    }

    /// The liquid's fields on the new grid in `g`, each cell read from the same spot on screen
    /// on the old grid. New room starts thin, so the liquid runs out into it.
    pub(super) fn remapped(&self, g: &Regrid) -> Fields {
        let (ow, oh, n) = (g.ow, g.oh, g.w * g.h);
        let scale = g.old / g.cell;
        let mut f = Fields {
            flow: (vec![0.0; n], vec![0.0; n]),
            pressure: vec![0.0; n],
            depth: vec![1.0; n],
            dye: vec![dye_of(BODY_DYE, BODY_ALPHA); n],
        };
        for i in 0..n {
            let p = g.to_old((i % g.w) as f32 + 0.5, (i / g.w) as f32 + 0.5);
            if !g.on_old(p) {
                f.depth[i] = NEW_ROOM_DEPTH;
                continue;
            }
            let (sx, sy) = (p.0 - 0.5, p.1 - 0.5);
            f.flow.0[i] = sample(&self.flow.0, ow, oh, sx, sy) / scale;
            f.flow.1[i] = sample(&self.flow.1, ow, oh, sx, sy) / scale;
            f.pressure[i] = sample(&self.pressure, ow, oh, sx, sy);
            f.depth[i] = sample(&self.depth, ow, oh, sx, sy);
            f.dye[i] = std::array::from_fn(|c| sample_dye(&self.dye, c, ow, oh, sx, sy));
        }
        f
    }

    /// The liquid a shrinking frame's walls passed isn't lost: it's squeezed in with them, piling
    /// up at the wall that moved in.
    pub(super) fn squeeze_in(&self, depth: &mut [f32], g: &Regrid) {
        let (w, h) = (g.w, g.h);
        let area = (g.old / g.cell) * (g.old / g.cell);
        for oy in 0..g.oh {
            for ox in 0..g.ow {
                let (x, y) = g.to_new((ox as f32 + 0.5, oy as f32 + 0.5));
                if x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 {
                    continue;
                }
                let j = (y.clamp(0.0, h as f32 - 1.0) as usize) * w + x.clamp(0.0, w as f32 - 1.0) as usize;
                depth[j] += self.depth[oy * g.ow + ox] * area;
            }
        }
    }

    /// Each wall that moved pushes the liquid by it as it goes, or draws it after it going out:
    /// the cells within a half width of it, fading inward.
    pub(super) fn push_with_walls(&mut self, g: &Regrid) {
        let (w, h) = (g.w, g.h);
        let moved_in = [
            (g.at.0 - g.was.0) / g.cell,
            ((g.was.0 + g.ow as f32 * g.old) - (g.at.0 + w as f32 * g.cell)) / g.cell,
            (g.at.1 - g.was.1) / g.cell,
            ((g.was.1 + g.oh as f32 * g.old) - (g.at.1 + h as f32 * g.cell)) / g.cell,
        ];
        let reach = self.half_cells.max(1.0);
        let gain = WALL_PUSH * self.physics.carry;
        let fade = |d: f32| (-d / reach).exp();
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let i = y * w + x;
                self.flow.0[i] += gain * (moved_in[0] * fade(fx) - moved_in[1] * fade(w as f32 - fx));
                self.flow.1[i] += gain * (moved_in[2] * fade(fy) - moved_in[3] * fade(h as f32 - fy));
            }
        }
    }

    /// The frame is felt where it's shown: a resize that moves its corner moves the liquid with
    /// it (`carry_over`), so it isn't felt as a move; a jump to another screen isn't either.
    /// Otherwise `carry_step` follows it and the liquid feels its acceleration.
    pub(super) fn feel_move(&mut self, at: (f32, f32), fresh: bool) {
        match (self.place, &mut self.felt) {
            (Some(was), Some((felt, _))) if fresh => *felt = (felt.0 + at.0 - was.0, felt.1 + at.1 - was.1),
            (_, Some((felt, _))) if (at.0 - felt.0).hypot(at.1 - felt.1) < JUMP => {}
            _ => self.felt = Some((at, (0.0, 0.0))),
        }
    }

    /// Makes the shape's edge the liquid's wall: the cells outside it hold still, and the cells
    /// along it know which way is in, where moving the frame sheds eddies.
    pub(super) fn set_walls(&mut self, shape: &[(f32, f32)]) {
        const SIDES: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        let (w, h, cell) = (self.width, self.height, self.cell);
        let n = w * h;
        self.shape = shape.to_vec();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let open = inside(shape, ((x as f32 + 0.5) * cell, (y as f32 + 0.5) * cell));
                if !open {
                    self.flow.0[i] = 0.0;
                    self.flow.1[i] = 0.0;
                    self.depth[i] = 1.0;
                }
                self.open[i] = open;
            }
        }
        if self.open.iter().all(|&o| !o) {
            self.open.fill(true);
        }
        self.near = (0..n).map(|i| SIDES.map(|d| self.beside(i % w, i / w, d).unwrap_or(i))).collect();
        self.rim = (0..n)
            .filter(|&i| self.open[i])
            .filter_map(|i| {
                let walled = self.near[i].map(|j| j == i);
                let normal = SIDES
                    .iter()
                    .zip(walled)
                    .filter(|(_, w)| *w)
                    .fold((0.0f32, 0.0f32), |n, (d, _)| (n.0 - d.0 as f32, n.1 - d.1 as f32));
                let size = normal.0.hypot(normal.1);
                (size > 0.0).then(|| (i, (normal.0 / size, normal.1 / size)))
            })
            .collect();
        self.place_flakes(false);
    }

    /// Puts the flakes in the liquid. They are the liquid's own: a frame that grows or shrinks,
    /// or a tab that moves, keeps every one, and one its walls passed is pushed in with them
    /// to the nearest spot still in the liquid. Only a first fill, or the Sparkle count
    /// setting (`count`), adds or takes any away.
    pub(super) fn place_flakes(&mut self, count: bool) {
        let (w, h) = (self.width, self.height);
        for k in 0..self.flakes.len() {
            if !self.is_open(self.flakes[k].at) {
                self.flakes[k].at = self.nearest_open(self.flakes[k].at);
            }
        }
        if !count && !self.flakes.is_empty() {
            return;
        }
        let count = (self.physics.sparkle_count.max(0.0) as usize).min(MOST_FLAKES);
        let spot = |goo: &mut Self| loop {
            let at = (goo.uniform() * w as f32, goo.uniform() * h as f32);
            if goo.is_open(at) {
                return at;
            }
        };
        while self.flakes.len() < count {
            let at = spot(self);
            let turn = self.uniform() * std::f32::consts::TAU;
            let tilt = self.uniform() * 0.9;
            let phase = self.uniform() * std::f32::consts::TAU;
            let rate = 1.2 + self.uniform() * 3.0;
            self.flakes.push(Flake { at, phase, rate, facing: (turn, tilt) });
        }
        self.flakes.truncate(count);
    }

    /// The spot in the liquid nearest `at` (in cells): `at` itself when it's in, else just
    /// inside the nearest open cell.
    pub(super) fn nearest_open(&self, at: (f32, f32)) -> (f32, f32) {
        const IN: f32 = 0.02;
        let (w, h) = (self.width as f32, self.height as f32);
        let at = (at.0.clamp(IN, w - IN), at.1.clamp(IN, h - IN));
        if self.is_open(at) {
            return at;
        }
        // Ring by ring out from its cell, so a flake by the wall looks at only the few cells
        // round it; a ring that found one ends the search once no nearer ring can beat it.
        let (cx, cy) = (at.0 as isize, at.1 as isize);
        let mut best = (f32::MAX, at);
        for ring in 0..=self.width.max(self.height) as isize {
            if best.0 < ((ring - 1).max(0) as f32).powi(2) {
                break;
            }
            for y in cy - ring..=cy + ring {
                for x in cx - ring..=cx + ring {
                    if (x - cx).abs() != ring && (y - cy).abs() != ring {
                        continue;
                    }
                    if x < 0 || y < 0 || x >= self.width as isize || y >= self.height as isize {
                        continue;
                    }
                    if !self.open[y as usize * self.width + x as usize] {
                        continue;
                    }
                    let (x, y) = (x as f32, y as f32);
                    let p = (at.0.clamp(x + IN, x + 1.0 - IN), at.1.clamp(y + IN, y + 1.0 - IN));
                    let d = (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2);
                    if d < best.0 {
                        best = (d, p);
                    }
                }
            }
        }
        best.1
    }

    /// Whether `at` (in cells) is in the liquid, not in its walls.
    pub(super) fn is_open(&self, at: (f32, f32)) -> bool {
        let (x, y) = (at.0.floor(), at.1.floor());
        x >= 0.0
            && y >= 0.0
            && (x as usize) < self.width
            && (y as usize) < self.height
            && self.open[y as usize * self.width + x as usize]
    }

    /// A character typed (`added`) or taken away at the caret, `at` in DIPs from the frame's
    /// top left: it pushes the liquid out from there, along the way the text goes, and spins
    /// a pair of eddies up beside it, one each way, as a jet does.
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        if self.width == 0 {
            self.stir(0.15);
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let at = ((at.0 / self.cell).clamp(0.0, w), (at.1 / self.cell).clamp(0.0, h));
        let half = self.half();
        let force = self.physics.typing.max(0.0);
        if force == 0.0 {
            return;
        }
        let push = TYPE_PUSH * force * half * self.physics.slip.max(0.2);
        let size = half * 0.35;
        // Out from the caret, all round: it thins there and the liquid piles round it.
        self.each_near(at, size, |goo, i, (dx, dy), near| {
            let r = (dx * dx + dy * dy).sqrt().max(0.5);
            goo.flow.0[i] += dx / r * push * near;
            goo.flow.1[i] += dy / r * push * near;
        });
        // A jet along the text, forward as it grows and back as it shrinks.
        let way = if added { 1.0 } else { -1.0 };
        let wobble = (self.uniform() - 0.5) * push;
        self.splat(at, size * 1.3, (way * push * 1.5, wobble));
        let spin = TYPE_SPIN * force * half * (0.7 + 0.6 * self.uniform()) * self.physics.turbulence() / 3.0;
        let off = size * (1.2 + 0.6 * self.uniform());
        self.vortex((at.0, at.1 - off), size, way * spin);
        self.vortex((at.0, at.1 + off), size, -way * spin);
        self.stir(0.2 * force.min(2.0));
    }

    /// Sets how it behaves and looks.
    /// How it behaves and looks now.
    pub fn physics(&self) -> &Physics {
        &self.physics
    }

    pub fn set_physics(&mut self, physics: Physics) {
        if physics == self.physics {
            return;
        }
        let recount = physics.sparkle_count != self.physics.sparkle_count;
        self.physics = physics;
        if recount && self.width > 0 {
            self.place_flakes(true);
        }
        self.make_field();
    }

    /// Stirs it by `amount` (0 to 1), as a push slipping the liquid against its frame.
    pub fn stir(&mut self, amount: f32) {
        self.slip = self.slip.max(self.physics.slip * amount.max(0.0) * 6.0);
    }

    /// A switch to the item whose tab is at `at` (in DIPs from the frame's top left), with its
    /// icon's `colour`: forward (Tab) or back. The liquid sloshes back against the move, eddies
    /// spin up round the tab, and its colour pours in there. The further the tab went, the
    /// harder it all kicks, as swipely's snap follows the dot's acceleration.
    pub fn switch(&mut self, forward: bool, at: (f32, f32), colour: Option<[f32; 3]>) {
        if self.width == 0 {
            self.stir(1.0);
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let at = ((at.0 / self.cell).clamp(0.0, w), (at.1 / self.cell).clamp(0.0, h));
        let across = self.half() * 2.0;
        let moved = self.tab.map_or(across * 2.0, |was: (f32, f32)| (at.0 - was.0).hypot(at.1 - was.1));
        self.tab = Some(at);
        // A pill's width or so is an ordinary kick; a long jump kicks harder, a tab staying in
        // place (the row scrolled instead) softer.
        let kick = (moved / (across * 2.0)).clamp(0.35, 1.6);
        self.stir(kick.min(1.0));
        let way = if forward { 1.0 } else { -1.0 };
        let size = across * 0.45;
        // The slosh: the liquid lags behind the tab's move.
        self.splat(at, size * 1.6, (-way * SNAP_PUSH * self.fine() * self.physics.slip * kick, 0.0));
        // Two to six eddies round the tab, mostly turning as the slosh does: the liquid drags
        // behind the tab, so it rolls back on itself against the move.
        let count = 2 + (self.uniform() * 4.99) as usize;
        for _ in 0..count {
            let spot = (at.0 + (self.uniform() - 0.5) * size * 5.0, at.1 + (self.uniform() - 0.5) * size * 1.5);
            let turn = if self.uniform() < 0.75 { -way } else { way };
            let strength = SNAP_SPIN * self.fine() * kick * (0.5 + self.uniform()) * self.physics.turbulence() / 3.0;
            let wide = size * (0.5 + 0.5 * self.uniform());
            self.vortex(spot, wide, turn * strength);
        }
        // The item's ink, a touch less saturated (swipely's ink saturation, 93 %), as solid as
        // it is; none: the body's own colour comes back.
        let saturation = self.physics.ink_saturation;
        let dye = match colour {
            Some(c) => {
                let grey = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                dye_of(c.map(|v| (grey + (v - grey) * saturation).clamp(0.0, 1.0)), 1.0)
            }
            None => dye_of(BODY_DYE, BODY_ALPHA),
        };
        self.pour = Some((at, dye));
        // And the whole goo shakes, swirling all through for a moment, then settles.
        self.shake = (SHAKE_TIME, kick.min(1.2), 0.0);
    }

    /// Keeps it stirred at least at `level` while something goes on, such as an answer being
    /// written.
    pub fn keep_stirred(&mut self, level: f32) {
        self.energy = self.energy.max(level.clamp(0.0, 1.0));
    }

    /// Moves it on by `dt` seconds, in fixed steps.
    pub fn advance(&mut self, dt: f32) {
        // A frame's time is a step's give or take the clock's rounding: that still counts as
        // one step, never none now and two the next frame.
        const SLACK: f32 = 1e-4;
        let mut left = self.left + dt.clamp(0.0, MOST);
        let step = 1.0 / self.physics.rate.clamp(15.0, 480.0);
        let moved = left >= step - SLACK;
        while left >= step - SLACK {
            self.step(step);
            left = (left - step).max(0.0);
        }
        self.left = left;
        if moved {
            self.make_field();
        }
    }

    pub(super) fn step(&mut self, dt: f32) {
        // Energy: the slip feeds it, and it calms by de/dt = -(a + b e) e, exact over the step.
        let sl = self.slip;
        self.slip *= (-dt / SLIP).exp();
        let q = sl * sl / (sl * sl + 9.0);
        let p = self.physics;
        let (settle, curve) = (p.settle(), p.curve());
        let a = 1.0 / settle;
        let b = (8.0 * curve / settle).max(-0.85 * a);
        let fade = (-a * dt).exp();
        let e = self.energy;
        let decayed = a * e * fade / (a + b * e * (1.0 - fade));
        self.energy = if q > decayed { ease(decayed, q, 0.05, dt) } else { decayed };
        // The drifters wander, wilder while stirred, and bounce off the frame's walls.
        let spread = 0.12 * p.drift() * (1.0 + 6.0 * p.turbulence() * self.energy);
        let keep = (-dt / 1.2).exp();
        let kick = spread * (1.0 - keep * keep).sqrt();
        for i in 0..DRIFTERS {
            let (gx, gy) = (self.gauss(), self.gauss());
            let d = &mut self.drifters[i];
            d.wander = (d.wander.0 * keep + kick * gx, d.wander.1 * keep + kick * gy);
            d.nudge = (ease(d.nudge.0, d.wander.0, 0.15, dt), ease(d.nudge.1, d.wander.1, 0.15, dt));
            // Across the frame in its own sizes, so a wide frame's drift roams its length.
            let mut at = (d.at.0 + d.nudge.0 * 0.08 * dt, d.at.1 + d.nudge.1 * 0.25 * dt);
            for (p, w) in [(&mut at.0, &mut d.wander.0), (&mut at.1, &mut d.wander.1)] {
                if !(0.05..=0.95).contains(p) {
                    *p = p.clamp(0.05, 0.95);
                    *w = -*w;
                }
            }
            d.at = at;
        }
        if self.width == 0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        let fine = self.fine();
        for d in self.drifters {
            let push = (d.nudge.0 * DRIFT_PUSH * fine * dt, d.nudge.1 * DRIFT_PUSH * fine * dt);
            self.splat((d.at.0 * w, d.at.1 * h), DRIFT_SIZE * fine, push);
        }
        self.shake_step(dt);
        self.carry_step(dt);
        if self.carried != (0.0, 0.0) {
            let (cu, cv) = std::mem::take(&mut self.carried);
            for i in 0..self.open.len() {
                if self.open[i] {
                    self.flow.0[i] += cu;
                    self.flow.1[i] += cv;
                }
            }
        }
        self.confine(dt);
        self.flow_step(dt);
        self.surface_step(dt);
        self.dye_step(dt);
        self.flake_step(dt);
        self.steps += 1;
    }

    /// The frame's own motion: its felt place follows where it's shown, critically damped, and
    /// the liquid feels that place's acceleration the other way (a carried glass's liquid
    /// lags as it starts, runs on as it stops, and lies still while it moves steadily), as a
    /// push all through it that the walls and its weight then turn into a slosh.
    pub(super) fn carry_step(&mut self, dt: f32) {
        let (Some(at), Some((felt, speed))) = (self.place, self.felt) else { return };
        let pull = (at.0 - felt.0, at.1 - felt.1);
        let accel = (FEEL * FEEL * pull.0 - 2.0 * FEEL * speed.0, FEEL * FEEL * pull.1 - 2.0 * FEEL * speed.1);
        let speed = (speed.0 + accel.0 * dt, speed.1 + accel.1 * dt);
        self.felt = Some(((felt.0 + speed.0 * dt, felt.1 + speed.1 * dt), speed));
        let gain = CARRY * self.physics.carry * self.physics.slip.max(0.25) * dt / self.cell;
        let most = MOST_CARRY * self.fine();
        // Limited by its size, softly, never per axis: a diagonal drag pushes diagonally.
        let push = soft_limit((-accel.0 * gain, -accel.1 * gain), most);
        if push.0.hypot(push.1) < 1e-3 {
            return;
        }
        self.carried = (self.carried.0 + push.0, self.carried.1 + push.1);
        self.shed(push);
        // A hard start or stop stirs it up, in half widths a second gained this step.
        let jolt = push.0.hypot(push.1) / dt / self.half();
        self.stir((jolt / 400.0).min(1.0));
    }

    /// Eddies peeling off the walls as the frame drags the liquid along them by `push` (cells
    /// a second, the liquid against the frame): it clings to the wall, so a sheared layer
    /// forms there and rolls up into an eddy turning against the flow past it, as in a shaken
    /// snow globe. Shaken to and fro, eddies of both turns build up all through it.
    pub(super) fn shed(&mut self, push: (f32, f32)) {
        if self.rim.is_empty() {
            return;
        }
        let half = self.half();
        let gain = SHED * self.physics.turbulence().max(0.2) / 3.0;
        for _ in 0..SHED_EDDIES {
            let pick = (self.uniform() * self.rim.len() as f32) as usize % self.rim.len();
            let (i, n) = self.rim[pick];
            // The flow past the wall, along it.
            let across = push.0 * n.0 + push.1 * n.1;
            let along = (push.0 - across * n.0, push.1 - across * n.1);
            let spin = (along.1 * n.0 - along.0 * n.1) * gain * (0.6 + 0.8 * self.uniform());
            if spin.abs() < 1e-3 {
                continue;
            }
            let size = half * (0.35 + 0.35 * self.uniform());
            let (x, y) = ((i % self.width) as f32 + 0.5, (i / self.width) as f32 + 0.5);
            self.vortex((x + n.0 * size, y + n.1 * size), size, spin);
        }
    }

    /// A switch's shake: the frame jolts to and fro, fading, so the whole liquid sloshes, and
    /// eddies spin up all through it, each its own way.
    pub(super) fn shake_step(&mut self, dt: f32) {
        let (left, hard, along) = self.shake;
        if left <= 0.0 {
            return;
        }
        let fade = (left / SHAKE_TIME).powi(2);
        let half = self.half();
        let (w, h) = (self.width as f32, self.height as f32);
        let strength = SHAKE_PUSH * self.physics.shake * half * hard * fade;
        // The jolt: side to side, a little up and down, as a shaken glass.
        let jolt = (std::f32::consts::TAU * SHAKE_RATE * along).sin();
        let bob = (std::f32::consts::TAU * SHAKE_RATE * 1.7 * along).cos();
        let (pu, pv) = (strength * jolt * dt * 12.0, 0.4 * strength * bob * dt * 12.0);
        for i in 0..self.open.len() {
            if self.open[i] {
                self.flow.0[i] += pu;
                self.flow.1[i] += pv;
            }
        }
        // Eddies all along it, a couple each step, anywhere in the goo.
        for _ in 0..2 {
            let spot = (self.uniform() * w, self.uniform() * h);
            let turn = if self.uniform() < 0.5 { -1.0 } else { 1.0 };
            let size = half * (0.5 + 0.6 * self.uniform());
            let spin = turn * strength * (0.6 + 0.8 * self.uniform()) * dt * 14.0;
            self.vortex(spot, size, spin);
        }
        self.slip = self.slip.max(self.physics.slip * 6.0 * hard * fade);
        self.shake = (left - dt, hard, along + dt);
    }

    /// Pushes the liquid by `push` (cells a second) round `at`, `size` cells wide.
    pub(super) fn splat(&mut self, at: (f32, f32), size: f32, push: (f32, f32)) {
        self.each_near(at, size, |goo, i, _, near| {
            goo.flow.0[i] += push.0 * near;
            goo.flow.1[i] += push.1 * near;
        });
    }

    /// Spins the liquid round `at`, `size` cells wide, at `spin` cells a second at its middle;
    /// plus is clockwise on screen.
    pub(super) fn vortex(&mut self, at: (f32, f32), size: f32, spin: f32) {
        self.each_near(at, size, |goo, i, (dx, dy), near| {
            let r = (dx * dx + dy * dy).sqrt().max(0.5);
            let speed = spin * near * (r / size).min(1.0);
            goo.flow.0[i] += -dy / r * speed;
            goo.flow.1[i] += dx / r * speed;
        });
    }

    /// Runs `with` on every cell round `at`, with how far off it is and how near (1 at the
    /// middle, a Gaussian `size` cells wide).
    pub(super) fn each_near(&mut self, at: (f32, f32), size: f32, mut with: impl FnMut(&mut Self, usize, (f32, f32), f32)) {
        let (w, h) = (self.width as isize, self.height as isize);
        let reach = (size * 2.5) as isize + 1;
        for y in (at.1 as isize - reach).max(0)..(at.1 as isize + reach + 1).min(h) {
            for x in (at.0 as isize - reach).max(0)..(at.0 as isize + reach + 1).min(w) {
                let (dx, dy) = (x as f32 + 0.5 - at.0, y as f32 + 0.5 - at.1);
                let near = (-(dx * dx + dy * dy) / (2.0 * size * size)).exp();
                let i = (y * w + x) as usize;
                if self.open[i] {
                    with(self, i, (dx, dy), near);
                }
            }
        }
    }

    /// Keeps eddies tight: pushes the liquid round where it already turns (vorticity
    /// confinement), harder the wilder it is.
    pub(super) fn confine(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        if w < 3 || h < 3 {
            return;
        }
        let (u, v) = (&self.flow.0, &self.flow.1);
        let at = |x: usize, y: usize| y * w + x;
        let fine = self.fine();
        let curl = &mut self.spare.2;
        for y in 0..h {
            for x in 0..w {
                let dv = v[at((x + 1).min(w - 1), y)] - v[at(x.saturating_sub(1), y)];
                let du = u[at(x, (y + 1).min(h - 1))] - u[at(x, y.saturating_sub(1))];
                curl[at(x, y)] = 0.5 * (dv - du);
            }
        }
        let eps = CONFINE * fine * (1.0 + 2.5 * self.physics.turbulence()) / 3.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let gx = curl[at(x + 1, y)].abs() - curl[at(x - 1, y)].abs();
                let gy = curl[at(x, y + 1)].abs() - curl[at(x, y - 1)].abs();
                let length = (gx * gx + gy * gy).sqrt() + 1e-5;
                let (nx, ny) = (gx / length, gy / length);
                let c = curl[at(x, y)];
                self.flow.0[at(x, y)] += eps * ny * c * dt * 10.0;
                self.flow.1[at(x, y)] -= eps * nx * c * dt * 10.0;
            }
        }
    }

    /// The neighbour of cell `i` (at `x`, `y`) one step `(dx, dy)` away, or `i` itself where that
    /// is a wall or past the grid.
    pub(super) fn beside(&self, x: usize, y: usize, (dx, dy): (isize, isize)) -> Option<usize> {
        let (nx, ny) = (x as isize + dx, y as isize + dy);
        if nx < 0 || ny < 0 || nx >= self.width as isize || ny >= self.height as isize {
            return None;
        }
        let j = ny as usize * self.width + nx as usize;
        self.open[j].then_some(j)
    }

    /// The flow carries itself along, slows by its thickness, and is kept from piling up, all
    /// inside the goo's walls.
    pub(super) fn flow_step(&mut self, dt: f32) {
        self.carry_flow(dt);
        std::mem::swap(&mut self.flow.0, &mut self.spare.0);
        std::mem::swap(&mut self.flow.1, &mut self.spare.1);
        self.walls();
        if self.physics.compress > 0.0 {
            self.damp(SQUEEZE_DAMP * self.physics.compress.clamp(0.0, 1.0));
            self.walls();
        }
        self.weigh(dt);
        self.walls();
        self.find_pressure();
        self.take_pressure(dt);
        self.walls();
        self.pile(dt);
    }

    /// The flow carried along itself into `spare`, slowed by the liquid's thickness, kept under
    /// the fastest it goes, and held along the walls.
    pub(super) fn carry_flow(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        // Calmer liquid is thinner and keeps going; stirred, it thickens and stops sooner.
        let slow = (-dt * (1.0 + 8.0 * self.physics.curve() * self.energy).max(0.15) / self.physics.settle()).exp();
        let grip = (-dt * GRIP).exp();
        let fastest = FASTEST * self.fine();
        // Carried along itself, as swipely's `advect` (MacCormack): each cell takes what
        // flowed to it from where it came, which alone blurs every eddy a little each step;
        // so that is carried back again and half of what the round trip lost is put back,
        // kept between the least and most of the four cells it came from, and never with
        // more energy than it had.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let open = &self.open;
        let back = |of: &[f32], i: usize, sign: f32| {
            let (x, y) = ((i % w) as f32 - sign * u[i] * dt, (i / w) as f32 - sign * v[i] * dt);
            sample(of, w, h, x, y)
        };
        use rayon::prelude::*;
        let there = |of: &[f32]| -> Vec<f32> {
            (0..w * h).into_par_iter().with_min_len(512).map(|i| if open[i] { back(of, i, 1.0) } else { 0.0 }).collect()
        };
        let (u1, v1) = (there(u), there(v));
        let again = |of: &[f32]| -> Vec<f32> {
            (0..w * h)
                .into_par_iter()
                .with_min_len(512)
                .map(|i| if open[i] { back(of, i, -1.0) } else { 0.0 })
                .collect()
        };
        let (u2, v2) = (again(&u1), again(&v1));
        let bounds = |of: &[f32], i: usize| {
            let (x, y) = ((i % w) as f32 - u[i] * dt, (i / w) as f32 - v[i] * dt);
            let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
            let (gx, gy) = (x as usize, y as usize);
            let (nx, ny) = ((gx + 1).min(w - 1), (gy + 1).min(h - 1));
            let four = [of[gy * w + gx], of[gy * w + nx], of[ny * w + gx], of[ny * w + nx]];
            four.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)))
        };
        let (nu, nv) = (&mut self.spare.0, &mut self.spare.1);
        let (before, after) = nu
            .par_iter_mut()
            .zip(nv.par_iter_mut())
            .enumerate()
            .with_min_len(512)
            .map(|(i, (nu, nv))| {
                if !open[i] {
                    (*nu, *nv) = (0.0, 0.0);
                    return (0.0, 0.0);
                }
                let (lu, hu) = bounds(u, i);
                let (lv, hv) = bounds(v, i);
                let cu = (u1[i] + 0.5 * (u[i] - u2[i])).clamp(lu, hu);
                let cv = (v1[i] + 0.5 * (v[i] - v2[i])).clamp(lv, hv);
                (*nu, *nv) = (cu, cv);
                (u1[i] * u1[i] + v1[i] * v1[i], cu * cu + cv * cv)
            })
            .reduce(|| (0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        let scale = if after > before && after > 0.0 { (before / after).sqrt() } else { 1.0 };
        for i in 0..w * h {
            if !open[i] {
                continue;
            }
            let flow = (nu[i] * scale * slow, nv[i] * scale * slow);
            (nu[i], nv[i]) = limit(flow, fastest);
        }
        // The wall's hold (swipely's `grip`): next to it the flow along it dies off; the
        // flow toward and from it is left to the pressure.
        for &(i, n) in &self.rim {
            let across = nu[i] * n.0 + nv[i] * n.1;
            let along = (nu[i] - across * n.0, nv[i] - across * n.1);
            (nu[i], nv[i]) = (across * n.0 + along.0 * grip, across * n.1 + along.1 * grip);
        }
    }

    /// The liquid's weight in the flow.
    pub(super) fn weigh(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let near = &self.near;
        // Its weight: deeper liquid pushes out toward shallower (swipely's `weigh`), stiffer
        // the further from even it is, so it never thins through or piles past its walls.
        // A stiff liquid (compressibility 0) pushes back three times as hard, as swipely's.
        let speed = self.half() / WAVE * (3.0 - 2.0 * self.physics.compress).sqrt();
        for i in 0..w * h {
            if !self.open[i] {
                continue;
            }
            let n = near[i];
            let d = &self.depth;
            let off = d[i] - 1.0;
            let stiff = (speed * speed * (1.0 + 3.0 * off * off) * dt).min(0.25 / dt);
            self.flow.0[i] -= 0.5 * (d[n[1]] - d[n[0]]) * stiff;
            self.flow.1[i] -= 0.5 * (d[n[3]] - d[n[2]]) * stiff;
        }
    }

    /// Solves for the pressure that makes the flow free of divergence.
    pub(super) fn find_pressure(&mut self) {
        let (w, h) = (self.width, self.height);
        let near = &self.near;
        // Pressure: the flow made free of divergence, from where it was last step. A wall has no
        // flow, and the pressure against it is the liquid's own beside it.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let across = (2.0 * self.half()).max(4.0);
        let div = &mut self.spare.2;
        for i in 0..w * h {
            if !self.open[i] {
                div[i] = 0.0;
                continue;
            }
            let n = near[i];
            let flow = |j: usize, of: &Vec<f32>| if j == i { 0.0 } else { of[j] };
            div[i] = -0.5 * (flow(n[1], u) - flow(n[0], u) + flow(n[3], v) - flow(n[2], v));
        }
        // As many rounds as the pressure needs to cross the liquid, and the over-relaxation that
        // settles it fastest at that size, as swipely's (its grid is three of its dots across).
        // Red then black, as a chessboard: each cell's neighbours are all the other colour, so a
        // colour's rows all go at once, on every core.
        let rounds = ((14.0 * 3.0 * across / 40.0).round() as usize).clamp(8, 80);
        let omega = 2.0 / (1.0 + (std::f32::consts::PI / (0.6 * across)).sin());
        let p = SharedSlice(self.pressure.as_mut_ptr(), self.pressure.len());
        let (open, div) = (&self.open, &*div);
        use rayon::prelude::*;
        for _ in 0..rounds {
            for colour in 0..2 {
                (0..h).into_par_iter().with_min_len(4).for_each(|y| {
                    let p = &p;
                    for x in ((y + colour) % 2..w).step_by(2) {
                        let i = y * w + x;
                        if !open[i] {
                            continue;
                        }
                        let n = near[i];
                        // SAFETY: this colour's cells are written only here, each by one row's
                        // task, and read only their neighbours, all the other colour, which no
                        // task writes now (a wall's neighbour is the cell itself).
                        unsafe {
                            let around = p.get(n[0]) + p.get(n[1]) + p.get(n[2]) + p.get(n[3]);
                            let next = (div[i] + around) / 4.0;
                            let here = p.get(i);
                            p.set(i, here + omega * (next - here));
                        }
                    }
                });
            }
        }
    }

    /// Takes the pressure's push out of the flow: all of it for the flakes' still flow, part of
    /// it for the liquid, which gives a little.
    pub(super) fn take_pressure(&mut self, dt: f32) {
        let near = &self.near;
        let p = &mut self.pressure;
        // The liquid gives a little (swipely's compress at 1): a step takes only part of the
        // squeeze out of the flow, and what's left thins it where it spreads and piles it where
        // it meets. The flakes ride the flow with all of it taken out.
        let soft = self.physics.compress;
        let take = if soft <= 0.0 { 1.0 } else { 1.0 - (-0.5 * dt / (SQUEEZE * soft)).exp() };
        for (i, n) in near.iter().enumerate() {
            if !self.open[i] {
                (self.still.0[i], self.still.1[i]) = (0.0, 0.0);
                continue;
            }
            let (gx, gy) = (0.5 * (p[n[1]] - p[n[0]]), 0.5 * (p[n[3]] - p[n[2]]));
            self.still.0[i] = self.flow.0[i] - gx;
            self.still.1[i] = self.flow.1[i] - gy;
            self.flow.0[i] -= take * gx;
            self.flow.1[i] -= take * gy;
        }
    }

    /// The depth rides the flow, thinning where it spreads and piling where it meets
    /// (swipely's `pile`), kept between its shallowest and deepest and as much liquid as ever.
    pub(super) fn pile(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let (u, v) = (&self.flow.0, &self.flow.1);
        let out = &mut self.spare.0;
        let mut sum = 0.0;
        let mut count = 0;
        for i in 0..w * h {
            if !self.open[i] {
                out[i] = 1.0;
                continue;
            }
            let n = self.near[i];
            let flow = |j: usize, of: &Vec<f32>| if j == i { 0.0 } else { of[j] };
            let div = 0.5 * (flow(n[1], u) - flow(n[0], u) + flow(n[3], v) - flow(n[2], v));
            let (x, y) = ((i % w) as f32 - u[i] * dt, (i / w) as f32 - v[i] * dt);
            let there = sample(&self.depth, w, h, x, y);
            let d = (there * (1.0 - div * dt)).clamp(SHALLOWEST, DEEPEST);
            out[i] = d;
            sum += d;
            count += 1;
        }
        let even = if count > 0 && sum > 0.0 { count as f32 / sum } else { 1.0 };
        for ((d, &o), &open) in self.depth.iter_mut().zip(out.iter()).zip(&self.open) {
            *d = if open { (o * even).clamp(SHALLOWEST, DEEPEST) } else { 1.0 };
        }
    }

    /// The liquid's own surface (swipely's `height`): raised where the water is deeper, dipped
    /// in its eddies (a whirlpool's hollow) and where it streams fast (its pressure drops),
    /// smoothed over its neighbours and eased over a few frames.
    pub(super) fn surface_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let (u, v) = (&self.flow.0, &self.flow.1);
        let target = &mut self.spare.0;
        for i in 0..w * h {
            if !self.open[i] {
                target[i] = 0.0;
                continue;
            }
            let (x, y) = (i % w, i / w);
            let at = |x: usize, y: usize| y * w + x;
            let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
            let (t, b) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
            let curl = 0.5 * ((v[r] - v[l]) - (u[b] - u[t]));
            let swirl = -(curl.abs() / 12.0).min(1.0) * 0.5;
            let fast = -((u[i] * u[i] + v[i] * v[i]) / (half * half) / 4.0).min(1.0) * 0.2;
            target[i] = (self.depth[i] - 1.0) * 0.6 + swirl + fast;
        }
        let ease = (dt * 10.0).min(1.0);
        for i in 0..w * h {
            if !self.open[i] {
                self.surface[i] -= self.surface[i] * ease;
                continue;
            }
            let (mut sum, mut weight) = (self.spare.0[i] * 2.0, 2.0);
            for j in self.near[i] {
                if j != i {
                    sum += self.spare.0[j];
                    weight += 1.0;
                }
            }
            self.surface[i] += (sum / weight - self.surface[i]) * ease;
        }
    }

    /// No flow into the goo's walls.
    pub(super) fn walls(&mut self) {
        let (u, v) = (&mut self.flow.0, &mut self.flow.1);
        for (i, n) in self.near.iter().enumerate() {
            if !self.open[i] {
                continue;
            }
            if n[0] == i {
                u[i] = u[i].max(0.0);
            }
            if n[1] == i {
                u[i] = u[i].min(0.0);
            }
            if n[2] == i {
                v[i] = v[i].max(0.0);
            }
            if n[3] == i {
                v[i] = v[i].min(0.0);
            }
        }
    }

    /// The goo's half width, in cells: what swipely measures in (its radius).
    pub(super) fn half(&self) -> f32 {
        (self.physics.ripple / self.cell).min(self.half_cells).max(1.0)
    }

    /// How many of its cells one of the cells its forces were tuned on (`CELL` DIPs) makes:
    /// a push or a speed in cells is that many times as many of a finer grid's, so the liquid
    /// moves the same at any detail.
    pub(super) fn fine(&self) -> f32 {
        CELL / self.cell.max(0.1)
    }

    /// The dye, as swipely's: ink pouring in at the tab, exchanging the water there until it's
    /// all that dye; carried by the flow, sharply, so it marbles in streaks; spreading by its
    /// diffusivity; and nothing else takes it away. Each part is an amount, so dyes mix as dyes
    /// do: their absorbances add.
    pub(super) fn dye_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        if let Some((at, dye)) = self.pour {
            let rate = dt * POUR * self.physics.ink_pour;
            let reach = POUR_REACH * half;
            self.each_near(at, reach, |goo, i, (dx, dy), _| {
                let s = 1.0 - (dx * dx + dy * dy) / (reach * reach);
                if s > 0.0 {
                    let k = 1.0 - (-rate * s * s).exp();
                    for (c, t) in goo.dye[i].iter_mut().zip(dye) {
                        *c += (t - *c) * k;
                    }
                }
            });
        }
        // Carried there and back, the error taken off, kept between its neighbours
        // (MacCormack), so it stays sharp.
        let (u, v) = (&self.flow.0, &self.flow.1);
        let back = |x: usize, y: usize, by: f32| {
            let i = y * w + x;
            (x as f32 - u[i] * dt * by, y as f32 - v[i] * dt * by)
        };
        let near = &self.near;
        let out = &mut self.spare_dye;
        let dye = &self.dye;
        use rayon::prelude::*;
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, cell) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let (bx, by) = back(x, y, 1.0);
                let there: [f32; 4] = std::array::from_fn(|c| sample_dye(dye, c, w, h, bx, by));
                // And forward again from there: what it comes back as is the error.
                let (fx, fy) = (bx + sample(u, w, h, bx, by) * dt, by + sample(v, w, h, bx, by) * dt);
                let (gx, gy) =
                    (fx.round().clamp(0.0, (w - 1) as f32) as usize, fy.round().clamp(0.0, (h - 1) as f32) as usize);
                let (lx, ly) =
                    (bx.floor().clamp(0.0, (w - 1) as f32) as usize, by.floor().clamp(0.0, (h - 1) as f32) as usize);
                let corners = [
                    (lx, ly),
                    ((lx + 1).min(w - 1), ly),
                    (lx, (ly + 1).min(h - 1)),
                    ((lx + 1).min(w - 1), (ly + 1).min(h - 1)),
                ];
                let _ = (gx, gy);
                *cell = std::array::from_fn(|c| {
                    let again = sample_dye(dye, c, w, h, fx, fy);
                    let fixed = there[c] + 0.5 * (dye[i][c] - again);
                    let (lo, hi) = corners
                        .iter()
                        .map(|&(x, y)| dye[y * w + x][c])
                        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                    fixed.clamp(lo, hi)
                });
            }
        });
        // Spreads, solved implicitly (steady at any step), keeping how much there is.
        // Spread is in mm²/s, as the engine's: the reach it gives grows as its root.
        let spread = (self.physics.ink_spread / super::physics::INK_SPREAD_AS_MADE).sqrt();
        let blur = DIFFUSION * spread * half * half * dt;
        // Red then black, as the pressure is, on every core; from the dye as carried (swipely's
        // sweeps start there too): started from where it was before, the few sweeps would
        // leave the two colours apart, a chequered edge on everything that moves.
        self.dye.copy_from_slice(out);
        let dye = SharedSlice(self.dye.as_mut_ptr(), self.dye.len());
        let out = &*out;
        for _ in 0..3 {
            for colour in 0..2 {
                (0..h).into_par_iter().with_min_len(4).for_each(|y| {
                    let dye = &dye;
                    for x in ((y + colour) % 2..w).step_by(2) {
                        let i = y * w + x;
                        let around = near[i];
                        // SAFETY: as the pressure's rounds: this colour's cells are written
                        // only here, one row's task each, and read only the other colour's.
                        unsafe {
                            let sum = around.iter().fold([0.0f32; 4], |mut sum, &j| {
                                let d = dye.get(j);
                                for c in 0..4 {
                                    sum[c] += d[c];
                                }
                                sum
                            });
                            dye.set(
                                i,
                                std::array::from_fn(|c| ((out[i][c] + blur * sum[c]) / (1.0 + 4.0 * blur)).max(0.0)),
                            );
                        }
                    }
                });
            }
        }
    }

    /// The flakes ride the flow, midpoint by midpoint, and tumble faster where it's quick.
    pub(super) fn flake_step(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let (u, v) = (&self.still.0, &self.still.1);
        let open = &self.open;
        let at = |p: (f32, f32)| (sample(u, w, h, p.0 - 0.5, p.1 - 0.5), sample(v, w, h, p.0 - 0.5, p.1 - 0.5));
        let edge = 0.3;
        for flake in &mut self.flakes {
            let (u0, v0) = at(flake.at);
            let (u1, v1) = at((flake.at.0 + u0 * dt * 0.5, flake.at.1 + v0 * dt * 0.5));
            let to = (
                (flake.at.0 + u1 * dt).clamp(edge, w as f32 - edge),
                (flake.at.1 + v1 * dt).clamp(edge, h as f32 - edge),
            );
            // Held in by the goo's walls: it slides along one rather than into it.
            let open = |p: (f32, f32)| open[p.1 as usize * w + p.0 as usize];
            flake.at = if open(to) {
                to
            } else if open((to.0, flake.at.1)) {
                (to.0, flake.at.1)
            } else if open((flake.at.0, to.1)) {
                (flake.at.0, to.1)
            } else {
                flake.at
            };
            let speed = (u1 * u1 + v1 * v1).sqrt() / (FAST * half);
            flake.phase = (flake.phase
                + flake.rate * dt * 1.5 * (speed / (speed + 0.003) * 0.3 + (speed / 2.0).min(1.0)))
            .rem_euclid(std::f32::consts::TAU);
        }
    }

    /// How the liquid pushes its body back: see `Field::push`.
    pub(super) fn push(&self) -> (f32, f32) {
        let (u, v) = (&self.flow.0, &self.flow.1);
        let half = self.half().max(1.0);
        let (mut sum, mut count) = (0.0, 0);
        for (i, &open) in self.open.iter().enumerate() {
            if open {
                sum += u[i];
                count += 1;
            }
        }
        let along = if count > 0 { sum / count as f32 / half } else { 0.0 };
        // Out through the wall, by which way the wall faces: its ends count one way, its top
        // and bottom the other (swipely's two lobes along the path).
        let mut flat = 0.0;
        for &(i, n) in &self.rim {
            let out = -(u[i] * n.0 + v[i] * n.1);
            flat += out * (n.0 * n.0 - n.1 * n.1);
        }
        let flat = if self.rim.is_empty() { 0.0 } else { 2.0 * flat / self.rim.len() as f32 / half };
        (along, flat)
    }

    /// A liquid soft to squeezing rubs its squeeze away where it's sharpest (swipely's `damp`,
    /// its bulk viscosity): how the flow gathers and parts between one cell and the next, which
    /// carrying it steepens into fronts a cell wide that the pressure can't see, is smoothed
    /// out, `k` of it a step. It only ever takes speed away, and none of its swirl.
    pub(super) fn damp(&mut self, k: f32) {
        let (w, h) = (self.width, self.height);
        if w < 2 || h < 2 {
            return;
        }
        let open = &self.open;
        let (u, v) = (&mut self.flow.0, &mut self.flow.1);
        // How the flow gathers at each corner between four cells of liquid.
        let div = &mut self.spare.2;
        div.iter_mut().for_each(|d| *d = 0.0);
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                let c = y * w + x;
                if open[c] && open[c + 1] && open[c + w] && open[c + w + 1] {
                    div[c] =
                        (u[c + 1] + u[c + w + 1]) - (u[c] + u[c + w]) + (v[c + w] + v[c + w + 1]) - (v[c] + v[c + 1]);
                }
            }
        }
        let q = 0.25 * k;
        for y in 1..h {
            for x in 1..w {
                let c = y * w + x;
                if !open[c] {
                    continue;
                }
                u[c] += q * ((div[c - w] + div[c]) - (div[c - w - 1] + div[c - 1]));
                v[c] += q * ((div[c - 1] + div[c]) - (div[c - w - 1] + div[c - w]));
            }
        }
    }

    /// Makes the field the goo is drawn from: each cell's colour, depth, slope and stir, and
    /// each flake's glint.
    pub(super) fn make_field(&mut self) {
        let (w, h) = (self.width, self.height);
        let cells = self.field_cells();
        let tilts = self.skin_tilts(&cells);
        let cells = self.soften_stir(&cells, &tilts);
        let flakes = self.glints();
        let (u, v) = (&self.flow.0, &self.flow.1);
        self.field = Arc::new(Field {
            width: w,
            height: h,
            cells,
            flakes,
            step: self.steps,
            physics: self.physics,
            cell: self.cell,
            half: self.half_cells.max(1.0),
            quick: u.iter().zip(v).map(|(u, v)| u * u + v * v).fold(0.0, f32::max).sqrt() * self.cell,
            push: self.push(),
            maps: None,
            churn: [0.0; 5],
            look: Vec::new(),
        });
    }

    /// Each cell's colour, how solid, its depth, the surface's slope and how stirred, as
    /// swipely's.
    pub(super) fn field_cells(&self) -> Vec<Cell> {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        let at = |x: usize, y: usize| y * w + x;
        let (u, v) = (&self.flow.0, &self.flow.1);
        use rayon::prelude::*;
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let d = self.dye[i];
                // As swipely's `dyeAt`: the colour the absorbances leave, and how solid.
                let (colour, amount) = if d[3] > 0.0005 {
                    let lin = [(-d[0] / d[3]).exp(), (-d[1] / d[3]).exp(), (-d[2] / d[3]).exp()];
                    (lin.map(|c| c.powf(1.0 / 2.2)), ((1.0 - (-d[3]).exp()) / solid_share()).clamp(0.0, 1.0))
                } else {
                    (BODY_DYE, 0.0)
                };
                // Shear (how the flow changes across, a second) and speed (half widths a second),
                // as swipely's `flowStirAt`.
                let (l, r) = (at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
                let (t, b) = (at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
                let (ux, vx) = ((u[r] - u[l]) * 0.5, (v[r] - v[l]) * 0.5);
                let (uy, vy) = ((u[b] - u[t]) * 0.5, (v[b] - v[t]) * 0.5);
                let shear = (ux * ux + vx * vx + uy * uy + vy * vy).sqrt();
                let speed = (u[i] * u[i] + v[i] * v[i]).sqrt() / half;
                // The surface's slope, a half width across (a wall's side as flat as the liquid by
                // it), at swipely's strength and kept within its range.
                let high = |d: (isize, isize)| self.beside(x, y, d).map_or(self.surface[i], |j| self.surface[j]);
                let slope = |a: f32, b: f32| (b - a) * 0.5 * half * SLOPE;
                let tilt = if self.open[i] {
                    let tilt = (slope(high((-1, 0)), high((1, 0))), slope(high((0, -1)), high((0, 1))));
                    limit(tilt, MOST_SLOPE)
                } else {
                    (0.0, 0.0)
                };
                Cell { colour, amount, depth: self.depth[i], tilt, stir: 0.75 * shear / SHEAR + 0.25 * speed / FAST }
            })
            .collect()
    }

    /// The skin's slope over each cell.
    pub(super) fn skin_tilts(&self, cells: &[Cell]) -> Vec<(f32, f32)> {
        let (w, h) = (self.width, self.height);
        let half = self.half();
        use rayon::prelude::*;
        // The skin is a membrane over that surface (swipely's skin tightness, 50 %): it takes up
        // the slope averaged over its screening length, a quarter of a half width each way, and
        // of that the share its widest swell keeps.
        let reach = SKIN_REACH * half;
        let keep = 0.2 / (1.0 + (SKIN_REACH * std::f32::consts::PI).powi(2));
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                let grid = |x: f32, y: f32| {
                    let (gx, gy) = (x.clamp(0.0, w as f32 - 0.01) as usize, y.clamp(0.0, h as f32 - 0.01) as usize);
                    cells[gy * w + gx].tilt
                };
                let taps = [(0.0, 0.0), (reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)];
                let sum = taps.iter().fold((0.0, 0.0), |sum: (f32, f32), &(dx, dy)| {
                    let t = grid(x + dx, y + dy);
                    (sum.0 + t.0, sum.1 + t.1)
                });
                (sum.0 * keep, sum.1 * keep)
            })
            .collect()
    }

    /// Each cell with its stir softened over the cells round it and its skin's slope.
    pub(super) fn soften_stir(&self, cells: &[Cell], tilts: &[(f32, f32)]) -> Vec<Cell> {
        let (w, h) = (self.width, self.height);
        use rayon::prelude::*;
        // The stir softened over the cells round each (swipely samples it in six taps a cell
        // out), so no single cell stands out as a block.
        (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let mut sum = 0.0;
                let mut weight = 0.0;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        // The cell itself counts most, the four beside it half as much and the
                        // corners a quarter.
                        let k = match (dx, dy) {
                            (0, 0) => 4.0,
                            (0, _) | (_, 0) => 2.0,
                            _ => 1.0,
                        };
                        sum += cells[ny as usize * w + nx as usize].stir * k;
                        weight += k;
                    }
                }
                Cell { stir: sum / weight, tilt: tilts[i], ..cells[i] }
            })
            .collect()
    }

    /// Each flake's place and how bright its glint is now.
    pub(super) fn glints(&self) -> Vec<(f32, f32, f32)> {
        self.flakes
            .iter()
            .map(|f| {
                // A tiny flat mirror, rocked by the liquid about its own axis as far from flat as
                // Twinkle says (swipely's `bin`): how near its face is to the one that mirrors
                // the light to the eye, as a lobe as sharp as the flake is glossy, 1 at the full
                // flash.
                let tilt = self.physics.twinkle * std::f32::consts::FRAC_PI_2 * f.phase.sin();
                let (st, ct) = tilt.sin_cos();
                let (sa, ca) = f.facing.0.sin_cos();
                let nh = (st * ca * GLINT_HALF.0 + st * sa * GLINT_HALF.1 + ct * GLINT_HALF.2).max(0.0);
                let q = nh * nh * (GLINT_A2 - 1.0) + 1.0;
                let lobe = GLINT_A2 * GLINT_A2 / q.max(1e-4);
                (f.at.0, f.at.1, (lobe * lobe).min(1.0))
            })
            .collect()
    }

    /// A random number from 0 to 1, from a xorshift.
    pub(super) fn uniform(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        ((self.random >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }

    /// A normal random number, by Box-Muller.
    pub(super) fn gauss(&mut self) -> f32 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    /// How stirred it is, 0 to 1.
    pub fn energy(&self) -> f32 {
        self.energy
    }

    /// The liquid as the frame draws it.
    pub fn field(&self) -> Arc<Field> {
        self.field.clone()
    }
}
