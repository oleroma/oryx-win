//! The liquid in its shape as the engine in use runs it ([`crate::host::Host`]): the app says
//! what happens to it and how long went by, and gets what draws it: its maps ([`super::maps`]),
//! the look's uniforms, the text's zone, and how it moves ([`Seen`]).
//!
//! Everything is told in order, so what happens before a step moves that step. Points are CSS px
//! (DIPs) from the middle of the shape's box.

use super::maps::{self, Freed, Maps};
use super::tools::{put_mode, read_mode, read_vals, Values};
use super::{no_call, Part, Serve};
use crate::governor::Mode;
#[cfg(feature = "gpu")]
use crate::gpu::handoff::{Graphics, Handed, On};
#[cfg(feature = "gpu")]
use crate::host::Chip;
use crate::host::{argb, Host, Part as TextPart, Shape, Shown, EMISSION};
use crate::look;
use crate::pack::{self, fields, Fields, Pack, Val};
use std::sync::Arc;

/// How the liquid is and moves, for what an app does with it besides drawing it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// One ripple (the engine's radius), CSS px.
    pub ripple: f32,
    /// The fastest it moves anywhere, and how its middle moves along (radii a second).
    pub top: f32,
    pub core_x: f32,
    /// How it moves at the walls: drawn out along the row against flattened (radii a second).
    pub flat: f32,
    /// Its surface's energy and flow (radii a second), its mean |curl| and strain rate: its sound.
    pub energy: f32,
    pub flow_x: f32,
    pub flow_y: f32,
    pub curl: f32,
    pub shear: f32,
    /// The skin glow's strength and thickness, and the grey (sRGB) it glows in.
    pub skin: f32,
    pub shell: f32,
    pub emission: f32,
    /// A step's length, s.
    pub step: f32,
}

fields!(Seen {
    f ripple, f top, f core_x, f flat, f energy, f flow_x, f flow_y, f curl, f shear, f skin,
    f shell, f emission, f step,
});

/// The text's shallows' zone: 0..255 a device px, on the text as it was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub w: u32,
    pub h: u32,
    pub cover: Vec<u8>,
}

// ---------------------------------------------------------------------------------------------
// The engine's side.

pub(super) struct Served {
    host: Host,
    shape: Shape,
    names: Vec<&'static str>,
    /// The host's zone the app has ([`Host::zones_made`]).
    zone: u64,
    /// The maps moved on since the app was last given them.
    drawn: bool,
    #[cfg(feature = "gpu")]
    card: Option<(On, Graphics)>,
    /// Why the liquid isn't on the graphics chip, when it should be.
    error: Option<String>,
}

impl Default for Served {
    fn default() -> Self {
        let mut host = Host::default();
        #[cfg(feature = "gpu")]
        host.read_back(true);
        host.zones_made = 1;
        Served {
            host,
            shape: Shape {
                cx: 0.0,
                cy: 0.0,
                hx: 0.0,
                hy: 0.0,
                rc: 0.0,
            },
            names: look::wgsl_uniforms(),
            zone: 0,
            drawn: false,
            #[cfg(feature = "gpu")]
            card: None,
            error: None,
        }
    }
}

impl Serve for Served {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let mut told = Ok(());
        pack::read(input, |n, v| {
            if told.is_ok() {
                told = self.told(n, &v, out);
            }
        })?;
        told?;
        match verb {
            "set" => Ok(()),
            "do" => self.show(out),
            _ => no_call(verb),
        }
    }
}

fn point(v: &Val) -> (f32, f32) {
    let mut p = v.f32s();
    (p.next().unwrap_or(0.0), p.next().unwrap_or(0.0))
}

impl Served {
    fn told(&mut self, name: &str, v: &Val, out: &mut Pack) -> Result<(), String> {
        let h = &mut self.host;
        match name {
            "settings" => h.set_vals(&read_vals(v.bytes())?),
            "power" => {
                let (mut mode, mut hz) = (Mode::Normal, 60);
                pack::read(v.bytes(), |n, v| match n {
                    "mode" => mode = read_mode(&v),
                    "hz" => hz = v.i64().unwrap_or(60) as i32,
                    _ => {}
                })?;
                h.set_power(mode, hz);
            }
            "shape" => self.shaped(&v.f32s().collect::<Vec<_>>()),
            "text" => self.text(v)?,
            "parts" => {
                let all: Vec<f32> = v.f32s().collect();
                let parts = all.as_chunks::<5>().0.iter();
                let parts: Vec<_> = parts
                    .map(|&[x0, y0, x1, y1, circle]| TextPart {
                        x0,
                        y0,
                        x1,
                        y1,
                        circle: circle > 0.5,
                    })
                    .collect();
                h.set_text_parts(&parts);
            }
            "moved" => h.moved(point(v).0, point(v).1),
            "shifted" => h.shifted(point(v).0, point(v).1),
            "typed" => h.typed(point(v), true),
            "deleted" => h.typed(point(v), false),
            "burst" => h.burst(),
            "stir" => h.stir(v.f32().unwrap_or(0.0)),
            "pour" => {
                if let [x, y, r, g, b] = v.f32s().collect::<Vec<_>>()[..] {
                    h.pour(&self.shape, (x, y), argb([r, g, b], 1.0));
                }
            }
            "switched" => h.switched(v.bool().unwrap_or(true)),
            "dt" => {
                let steps = self.advance(v.f32().unwrap_or(0.0))?;
                out.i("", "steps", steps as i64);
            }
            _ => self.card_told(name, v),
        }
        Ok(())
    }

    /// The shape's box (its width and height) and its outline.
    fn shaped(&mut self, of: &[f32]) {
        let [w, h, outline @ ..] = of else { return };
        self.shape = Shape {
            cx: w / 2.0,
            cy: h / 2.0,
            hx: w / 2.0,
            hy: h / 2.0,
            rc: 0.0,
        };
        let outline: Vec<(f32, f32)> = outline
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (p[0], p[1]))
            .collect();
        self.host
            .set_outline((outline.len() >= 3).then_some(&outline[..]));
    }

    fn text(&mut self, v: &Val) -> Result<(), String> {
        let (mut w, mut h, mut dpr, mut cover) = (0, 0, 1.0, &[][..]);
        pack::read(v.bytes(), |n, v| match n {
            "w" => w = v.i64().unwrap_or(0) as u32,
            "h" => h = v.i64().unwrap_or(0) as u32,
            "dpr" => dpr = v.f32().unwrap_or(1.0),
            "cover" => cover = v.bytes(),
            _ => {}
        })?;
        self.host.dpr = dpr.max(0.1);
        self.host.set_text(w, h, cover);
        Ok(())
    }

    /// Steps the liquid on by `dt` seconds: how many steps.
    fn advance(&mut self, dt: f32) -> Result<usize, String> {
        if self.shape.half() <= 0.0 {
            return Ok(0);
        }
        let n = self.host.due(dt);
        for _ in 0..n {
            self.host.step(self.host.step_len(), &self.shape, None);
        }
        if n > 0 {
            self.stepped(n)?;
        }
        Ok(n)
    }

    /// What the app draws and hears it by.
    fn show(&mut self, out: &mut Pack) -> Result<(), String> {
        if self.shape.half() <= 0.0 {
            return Ok(());
        }
        let (b, h) = (&self.shape, &self.host);
        let (o, st, fx) = (h.out(), h.slosh(), h.skin_glow());
        Seen {
            ripple: h.ripple(b),
            top: o.top,
            core_x: o.core_x,
            flat: o.push[5],
            energy: st.energy,
            flow_x: st.flow_x,
            flow_y: st.flow_y,
            curl: o.curl,
            shear: o.shear,
            skin: fx.strength,
            shell: fx.thickness,
            emission: EMISSION,
            step: h.step_len(),
        }
        .put(out, "");
        // No finger on the liquid: Rings under the stream ring where the tab's pour falls.
        let at = Shown {
            x: b.cx,
            y: b.cy,
            pointer: h.stream(b, (b.cx, b.cy)),
        };
        let mut look = Vec::new();
        h.uniforms(&self.names, b, &at, &mut look);
        out.fs("", "look", &look[..4 * self.names.len()]);
        if self.zone != h.zones_made {
            self.zone = h.zones_made;
            let m = &h.maps[4];
            let mut p = Pack::new();
            if m.w * m.h > 1 {
                p.i("", "w", i64::from(m.w));
                p.i("", "h", i64::from(m.h));
                let cover: Vec<u8> = m.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                p.bs("", "cover", &cover);
            }
            out.bs("", "zone", p.bytes());
        }
        out.text("", "grid", &self.grid());
        if self.drawn {
            self.hand(out)?;
        }
        if let Some(e) = &self.error {
            out.text("", "error", e);
        }
        Ok(())
    }

    /// The maps' own uniform block: the grid's reach and cells, the glints' cells and size.
    fn maps_uniform(&self) -> [f32; 8] {
        let o = self.host.out();
        #[cfg(feature = "gpu")]
        if let Some(l) = self.host.chip().map(Chip::liquid) {
            let ([a, b, c, d], [e, f, g]) = (l.grid(), l.glint_grid());
            return [a, b, c, d, e, f, g, 0.0];
        }
        let n = |v: i32| v.max(1) as f32;
        [
            o.reach_x,
            o.reach_y,
            n(o.cells_x),
            n(o.cells_y),
            n(o.glint_cols),
            n(o.glint_rows),
            o.glint_cell,
            0.0,
        ]
    }

    /// The grid and the Detail and Feature size it's drawn at, and why when not the ones asked
    /// for: Goo lab's readout.
    fn grid(&self) -> String {
        let (h, b) = (&self.host, &self.shape);
        let u = self.maps_uniform();
        let (asked, ripple, feature) = (h.budget().detail, h.ripple(b), h.ripple_asked());
        let cell = 2.0 * u[0] / u[2].max(1.0) * ripple;
        let coarser = if cell > asked * 1.01 {
            format!(" (asked {asked:.2}: at most {} cells)", h.most_cells())
        } else {
            String::new()
        };
        let capped = if ripple < feature * 0.99 {
            " (capped: half the shape)"
        } else {
            ""
        };
        format!(
            "grid {}×{} · detail {cell:.2} px a cell{coarser} · feature {ripple:.1} px{capped}",
            u[2] as i32, u[3] as i32
        )
    }

    /// The processor's maps to the app.
    fn hand_bytes(&mut self, out: &mut Pack) {
        self.host.make_maps();
        let all = self.host.maps[..4].iter();
        maps::put_bytes(
            out,
            &self.maps_uniform(),
            all.map(|m| (m.w, m.h, &m.rgba[..])),
        );
        self.drawn = false;
    }
}

/// On the graphics chip.
#[cfg(feature = "gpu")]
impl Served {
    fn card_told(&mut self, name: &str, v: &Val) {
        let raw = v.i64().unwrap_or(0);
        match name {
            "free" => {
                if let Some((_, g)) = &mut self.card {
                    g.freed(raw);
                }
            }
            "device" => self.run_on((raw != 0).then_some(On::Other)),
            #[cfg(all(feature = "share", windows))]
            "d3d12" => {
                use windows::core::Interface;
                use windows::Win32::Graphics::Direct3D12::ID3D12Device;
                let raw = raw as *mut std::ffi::c_void;
                // SAFETY: the app keeps the device it told of until it tells of another
                // ([`Liquid::on`]).
                let d = unsafe { ID3D12Device::from_raw_borrowed(&raw) };
                self.run_on(d.cloned().map(On::Shared));
            }
            _ => {}
        }
    }

    /// The liquid runs for an app drawing on `on` from now on (none: on the processor), its
    /// passes compiled here and now.
    fn run_on(&mut self, on: Option<On>) {
        if self.card.as_ref().map(|c| &c.0) == on.as_ref() && self.error.is_none() {
            return;
        }
        self.host.detach_chip();
        self.host.gpu = false;
        self.card = None;
        self.drawn = false;
        self.error = None;
        let Some(on) = on else { return };
        let made = Graphics::new(&on).and_then(|g| {
            let mut chip = Chip::new(g.device());
            chip.warm(g.queue())?;
            Ok((g, chip))
        });
        match made {
            Ok((g, chip)) => {
                self.host.attach_chip(chip);
                self.card = Some((on, g));
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn stepped(&mut self, n: usize) -> Result<(), String> {
        let Some((_, g)) = &self.card else {
            self.drawn = true;
            return Ok(());
        };
        self.host.run_chip(g.queue());
        let chip = self.host.chip().ok_or("no chip")?;
        if let Some(e) = chip.error().map(str::to_string).or_else(|| g.error()) {
            return Err(e);
        }
        // (A step at rest leaves the maps as they were.)
        self.drawn |= n > 1 || !chip.liquid().rests();
        Ok(())
    }

    fn hand(&mut self, out: &mut Pack) -> Result<(), String> {
        let uniform = self.maps_uniform();
        let Some((_, g)) = &mut self.card else {
            self.hand_bytes(out);
            return Ok(());
        };
        let Some(all) = self.host.chip().and_then(|c| c.liquid().maps()) else {
            return Ok(());
        };
        // (The app holding them all, it's given the newest once it lets one go.)
        let Some(handed) = g.hand(all)? else {
            return Ok(());
        };
        self.drawn = false;
        match &handed {
            Handed::Bytes(b) => {
                maps::put_bytes(out, &uniform, b.iter().map(|(w, h, m)| (*w, *h, &m[..])));
            }
            #[cfg(all(feature = "share", windows))]
            Handed::Shared(d) => maps::shared::put(out, &uniform, d),
        }
        Ok(())
    }
}

/// With no graphics in this build of the engine.
#[cfg(not(feature = "gpu"))]
impl Served {
    fn card_told(&mut self, _: &str, _: &Val) {}

    fn stepped(&mut self, _: usize) -> Result<(), String> {
        self.drawn = true;
        Ok(())
    }

    fn hand(&mut self, out: &mut Pack) -> Result<(), String> {
        self.hand_bytes(out);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The app's side.

/// The liquid as last shown.
#[derive(Clone, Debug, Default)]
pub struct Shot {
    /// The engine it's from ([`super::tools::Look::generation`]).
    pub generation: u32,
    /// Steps taken since that engine took over.
    pub steps: u64,
    pub seen: Seen,
    /// The look's uniforms, four floats each in [`super::tools::Look::uniforms`]' order, the
    /// shape's box from (0, 0).
    pub look: Vec<f32>,
    pub zone: Option<Arc<Zone>>,
    /// The newest maps; none before the first step.
    pub maps: Option<Arc<Maps>>,
    /// Its grid, for the debug box.
    pub grid: String,
    /// Why it isn't on the graphics chip, when it was told to be.
    pub error: Option<String>,
}

/// The liquid.
pub struct Liquid {
    part: Part,
    freed: Freed,
    settings: Option<Values>,
    power: Option<(Mode, i32)>,
    #[cfg(feature = "gpu")]
    on: Option<On>,
    shot: Shot,
}

impl Default for Liquid {
    fn default() -> Self {
        Liquid {
            part: Part::new("liquid"),
            freed: Freed::default(),
            settings: None,
            power: None,
            #[cfg(feature = "gpu")]
            on: None,
            shot: Shot::default(),
        }
    }
}

impl Liquid {
    pub fn set(&mut self, vals: &Values) {
        if self.settings.as_ref() != Some(vals) {
            self.part.keep("settings", |p| p.settings(vals));
            self.settings = Some(vals.clone());
        }
    }

    /// The system's power mode and how many frames a second are shown.
    pub fn set_power(&mut self, mode: Mode, hz: i32) {
        if self.power != Some((mode, hz)) {
            self.power = Some((mode, hz));
            self.part.keep("power", |p| {
                let mut own = Pack::new();
                put_mode(mode, &mut own);
                own.i("", "hz", i64::from(hz));
                p.bs("", "power", own.bytes());
            });
        }
    }

    /// The device the app draws on, for the liquid to run on that graphics card: none for the
    /// processor. The liquid holds the device until told of another or of none, and moves with
    /// the next [`Liquid::advance`].
    #[cfg(feature = "gpu")]
    pub fn on(&mut self, on: Option<On>) {
        if self.on == on {
            return;
        }
        self.part.keep("device", |p| match &on {
            None => p.i("", "device", 0),
            Some(On::Other) => p.i("", "device", 1),
            #[cfg(all(feature = "share", windows))]
            Some(On::Shared(d)) => {
                let raw = windows::core::Interface::as_raw(d);
                p.i("", "d3d12", raw as i64);
            }
        });
        self.shot.maps = None;
        // (The one before is let go of only after the engine has.)
        let before = std::mem::replace(&mut self.on, on);
        if before.is_some() {
            self.advance(None);
        }
    }

    /// The shape: its box, `w` by `h`, and its outline from the box's middle, clockwise.
    pub fn set_shape(&mut self, (w, h): (f32, f32), outline: &[(f32, f32)]) {
        let floats: Vec<f32> = [w, h]
            .into_iter()
            .chain(outline.iter().flat_map(|&(x, y)| [x, y]))
            .collect();
        self.part.keep("shape", |p| p.fs("", "shape", &floats));
    }

    /// The text on it ([`Host::set_text`]), `dpr` device px a CSS px, and its parts with zones of
    /// their own ([`Host::set_text_parts`]).
    pub fn set_text(&mut self, w: u32, h: u32, cover: &[u8], dpr: f32, parts: &[TextPart]) {
        self.part.keep("text", |p| {
            let mut t = Pack::new();
            t.i("", "w", i64::from(w));
            t.i("", "h", i64::from(h));
            t.f("", "dpr", dpr);
            t.bs("", "cover", cover);
            p.bs("", "text", t.bytes());
        });
        let floats: Vec<f32> = parts
            .iter()
            .flat_map(|a| [a.x0, a.y0, a.x1, a.y1, f32::from(u8::from(a.circle))])
            .collect();
        self.part.keep("parts", |p| p.fs("", "parts", &floats));
    }

    fn at(&mut self, name: &str, (x, y): (f32, f32)) {
        self.part.tell(|p| p.fs("", name, &[x, y]));
    }

    /// See [`Host::moved`].
    pub fn moved(&mut self, by: (f32, f32)) {
        self.at("moved", by);
    }

    /// See [`Host::shifted`].
    pub fn shifted(&mut self, by: (f32, f32)) {
        self.at("shifted", by);
    }

    /// See [`Host::typed`].
    pub fn typed(&mut self, at: (f32, f32), added: bool) {
        self.at(if added { "typed" } else { "deleted" }, at);
    }

    /// See [`Host::burst`].
    pub fn burst(&mut self) {
        self.part.tell(|p| p.b("", "burst", true));
    }

    /// See [`Host::stir`].
    pub fn stir(&mut self, level: f32) {
        self.part.tell(|p| p.f("", "stir", level));
    }

    /// Pours the liquid in at `at` in `colour` (sRGB) from now on ([`Host::pour`]).
    pub fn pour(&mut self, (x, y): (f32, f32), [r, g, b]: [f32; 3]) {
        self.part.tell(|p| p.fs("", "pour", &[x, y, r, g, b]));
    }

    /// See [`Host::switched`].
    pub fn switched(&mut self, forward: bool) {
        self.part.tell(|p| p.b("", "switched", forward));
    }

    /// Hands the engine what was told, moves the liquid on by `dt` seconds (none: not at all),
    /// and takes how it is now ([`Liquid::shot`]). How many steps it took.
    pub fn advance(&mut self, dt: Option<f32>) -> usize {
        let freed = self.freed.lock().map(|mut f| std::mem::take(&mut *f));
        for slot in freed.unwrap_or_default() {
            self.part.tell(|p| p.i("", "free", slot));
        }
        if let Some(dt) = dt {
            self.part.tell(|p| p.f("", "dt", dt));
        }
        let (mut steps, mut maps, mut zone, mut bad) = (0, None, None, None);
        let (shot, freed) = (&mut self.shot, &self.freed);
        shot.error = None;
        let new = self.part.ask("do", |n, v| match n {
            "steps" => steps = v.i64().unwrap_or(0).max(0) as usize,
            "maps" => match Maps::read(&v, freed) {
                Ok(m) => maps = Some(m),
                Err(e) => bad = Some(e),
            },
            "zone" => zone = Some(read_zone(&v)),
            "look" => shot.look = v.f32s().collect(),
            "grid" => shot.grid = v.text(),
            "error" => shot.error = Some(v.text()),
            _ => {
                shot.seen.take(n, &v);
            }
        });
        shot.generation = self.part.generation();
        if new {
            // The engine before's sets of maps are nothing to this one.
            self.freed = Freed::default();
            if let Some(m) = &mut maps {
                m.now_freed_to(&self.freed);
            }
            (shot.maps, shot.zone, shot.steps) = (None, None, 0);
        }
        shot.steps += steps as u64;
        if let Some(m) = maps {
            shot.maps = Some(Arc::new(m));
        }
        if let Some(z) = zone {
            shot.zone = z.map(Arc::new);
        }
        if let Some(e) = bad {
            super::failed(shot.generation, &e);
        }
        steps
    }

    pub fn shot(&self) -> &Shot {
        &self.shot
    }

    /// Whether another engine has taken over since the last [`Liquid::advance`].
    pub fn stale(&self) -> bool {
        self.part.stale()
    }
}

/// A zone as packed: none when nothing lies on the liquid.
fn read_zone(v: &Val) -> Option<Zone> {
    let mut z = Zone::default();
    let _ = pack::read(v.bytes(), |n, v| match n {
        "w" => z.w = v.i64().unwrap_or(0) as u32,
        "h" => z.h = v.i64().unwrap_or(0) as u32,
        "cover" => z.cover = v.bytes().to_vec(),
        _ => {}
    });
    let whole = z.cover.len() == z.w as usize * z.h as usize;
    (whole && !z.cover.is_empty()).then_some(z)
}
