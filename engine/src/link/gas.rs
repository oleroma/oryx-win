//! An app's gases ([`crate::host::gas`]) in the engine in use. The built-in engine's run right on
//! the app's `wgpu`; an engine file's run on the app's own Vulkan device through the file's `wgpu`
//! ([`crate::gpu::same_device`]), and the app reads their grids where they are.
//!
//! [`Gas`] is called as [`Gases`] is. On a graphics device that isn't Vulkan's, or when the file
//! fails, the built-in engine goes on.

use super::{current, failed, in_file, no_call, Freed, Remote, Serve};
use crate::gpu::same_device::{self, Handles};
use crate::gpu::READ_FORMAT;
use crate::host::gas::{GasPlace, Gases};
use crate::pack::{self, Pack, Val};
use std::collections::HashMap;

type Picture = ([u32; 2], Vec<u8>);

// ---------------------------------------------------------------------------------------------
// The engine's side.

/// The gases of one app, on its device.
#[derive(Default)]
pub(super) struct Served {
    // (Dropped in this order: the grids handed out, the gases, then what they stand on.)
    handed: Vec<(i64, wgpu::Texture)>,
    gases: Option<Gases>,
    on: Option<(wgpu::Device, wgpu::Queue)>,
    next: i64,
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Some((device, _)) = &self.on {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
    }
}

impl Serve for Served {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        match verb {
            "set" => {}
            "open" => {
                // SAFETY: the app's own live device, which it keeps until this object is freed.
                let (device, queue) = unsafe { same_device::open(&read_handles(input)?) }?;
                self.gases = Some(Gases::new(&device));
                self.on = Some((device, queue));
            }
            "picture" => self.picture(input)?,
            "step" => self.step(input, out)?,
            _ => return no_call(verb),
        }
        Ok(())
    }
}

const NOT_OPEN: &str = "the gas has no device yet";

impl Served {
    fn picture(&mut self, input: &[u8]) -> Result<(), String> {
        let (mut key, mut size, mut rgba) = (String::new(), [0; 2], &[][..]);
        pack::read(input, |n, v| match n {
            "key" => key = v.text(),
            "size" => size = array(v.i32s().map(|x| x as u32)).unwrap_or_default(),
            "rgba" => rgba = v.bytes(),
            _ => {}
        })?;
        let (device, queue) = self.on.as_ref().ok_or(NOT_OPEN)?;
        let gases = self.gases.as_mut().ok_or(NOT_OPEN)?;
        gases.picture(
            device,
            queue,
            &key,
            (!rgba.is_empty()).then_some((size, rgba)),
        );
        Ok(())
    }

    fn step(&mut self, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let (device, queue) = self.on.as_ref().ok_or(NOT_OPEN)?;
        let gases = self.gases.as_mut().ok_or(NOT_OPEN)?;
        let asked = Asked::read(input)?;
        self.handed.retain(|(id, _)| !asked.freed.contains(id));
        for (name, v) in &asked.settings {
            gases.set(&asked.key, name, *v);
        }
        gases.step(device, queue, &asked.key, &asked.wgsl, &asked.at, asked.t)?;
        out.text("", "status", &gases.status());
        let grids = [
            ("read", gases.read(&asked.key)),
            ("colour", gases.colour(&asked.key)),
        ];
        // Left as the app's `wgpu` takes them up ([`same_device::borrowed`]).
        let mut encoder = device.create_command_encoder(&Default::default());
        let ready = grids.iter().filter_map(|(_, t)| *t);
        encoder.transition_resources(
            std::iter::empty(),
            ready.map(|texture| wgpu::TextureTransition {
                texture,
                selector: None,
                state: wgpu::TextureUses::RESOURCE,
            }),
        );
        queue.submit([encoder.finish()]);
        for (name, t) in grids {
            let Some(t) = t else { continue };
            let id = match self.handed.iter().find(|(_, had)| had == t) {
                Some((id, _)) => *id,
                None => {
                    self.next += 1;
                    self.handed.push((self.next, t.clone()));
                    self.next
                }
            };
            if t.format() != READ_FORMAT {
                return Err(format!("a grid of {:?} to read", t.format()));
            }
            let mut p = Pack::new();
            p.i("", "id", id);
            let image = same_device::image_of(t).ok_or("the grid has no Vulkan image")?;
            p.i("", "image", image as i64);
            p.is("", "size", &[t.width() as i32, t.height() as i32]);
            out.bs("", name, p.bytes());
        }
        Ok(())
    }
}

/// One step as the app asks for it ([`put_step`]).
struct Asked<'a> {
    key: String,
    wgsl: String,
    at: GasPlace,
    t: f64,
    settings: Vec<(&'a str, f32)>,
    freed: Vec<i64>,
}

fn array<T: Copy + Default, const N: usize>(all: impl Iterator<Item = T>) -> Option<[T; N]> {
    all.collect::<Vec<_>>().try_into().ok()
}

impl<'a> Asked<'a> {
    fn read(input: &'a [u8]) -> Result<Asked<'a>, String> {
        let mut a = Asked {
            key: String::new(),
            wgsl: String::new(),
            at: GasPlace {
                uniforms: Vec::new(),
                rect: [0.0; 4],
                ring: None,
                cells: 0,
                body: None,
                mm: 0.0,
                colour: false,
            },
            t: 0.0,
            settings: Vec::new(),
            freed: Vec::new(),
        };
        let mut settings = &[][..];
        pack::read(input, |n, v| match n {
            "key" => a.key = v.text(),
            "wgsl" => a.wgsl = v.text(),
            "uniforms" => a.at.uniforms = v.bytes().to_vec(),
            "rect" => a.at.rect = array(v.f32s()).unwrap_or_default(),
            "ring" => a.at.ring = array(v.f32s()),
            "cells" => a.at.cells = v.i64().unwrap_or(0) as u32,
            "body" => a.at.body = array(v.f32s()),
            "mm" => a.at.mm = v.f32().unwrap_or(0.0),
            "colour" => a.at.colour = v.bool().unwrap_or(false),
            "t" => a.t = f64::from_bits(v.i64().unwrap_or(0) as u64),
            "settings" => settings = v.bytes(),
            "freed" => a.freed.extend(v.i64()),
            _ => {}
        })?;
        pack::read(settings, |n, v| {
            a.settings.extend(v.f32().map(|x| (n, x)));
        })?;
        Ok(a)
    }
}

fn read_handles(input: &[u8]) -> Result<Handles, String> {
    let mut h = Handles::default();
    pack::read(input, |n, v| {
        let id = v.i64().unwrap_or(0) as u64;
        match n {
            "instance" => h.instance = id,
            "physical" => h.physical = id,
            "device" => h.device = id,
            "queue" => h.queue = array(v.i32s().map(|x| x as u32)).unwrap_or_default(),
            "version" => h.version = id as u32,
            "instance_extension" => h.instance_extensions.push(v.text()),
            "device_extension" => h.device_extensions.push(v.text()),
            _ => {}
        }
    })?;
    if h.instance == 0 || h.physical == 0 || h.device == 0 {
        return Err("no Vulkan device given".into());
    }
    Ok(h)
}

// ---------------------------------------------------------------------------------------------
// The app's side.

fn put_handles(h: &Handles) -> Pack {
    let mut p = Pack::new();
    p.i("", "instance", h.instance as i64);
    p.i("", "physical", h.physical as i64);
    p.i("", "device", h.device as i64);
    p.is("", "queue", &h.queue.map(|x| x as i32));
    p.i("", "version", i64::from(h.version));
    for n in &h.instance_extensions {
        p.text("", "instance_extension", n);
    }
    for n in &h.device_extensions {
        p.text("", "device_extension", n);
    }
    p
}

fn put_picture(key: &str, picture: Option<&Picture>) -> Pack {
    let mut p = Pack::new();
    p.text("", "key", key);
    if let Some((size, rgba)) = picture {
        p.is("", "size", &size.map(|x| x as i32));
        p.bs("", "rgba", rgba);
    }
    p
}

fn put_step(key: &str, wgsl: &str, at: &GasPlace, t: f64, set: &[(String, f32)]) -> Pack {
    let mut p = Pack::new();
    p.text("", "key", key);
    p.text("", "wgsl", wgsl);
    p.bs("", "uniforms", &at.uniforms);
    p.fs("", "rect", &at.rect);
    if let Some(r) = at.ring {
        p.fs("", "ring", &r);
    }
    p.i("", "cells", i64::from(at.cells));
    if let Some(b) = at.body {
        p.fs("", "body", &b);
    }
    p.f("", "mm", at.mm);
    p.b("", "colour", at.colour);
    p.i("", "t", t.to_bits() as i64);
    let mut s = Pack::new();
    for (name, v) in set {
        s.f("", name, *v);
    }
    p.bs("", "settings", s.bytes());
    p
}

/// One of the file's grids, as the app reads it.
struct Grid {
    id: i64,
    texture: wgpu::Texture,
}

/// Gas `key`'s grids: what [`Gases::read`] and [`Gases::colour`] give.
#[derive(Default)]
struct Grids {
    read: Option<Grid>,
    colour: Option<Grid>,
}

/// The gases in an engine file.
struct Far {
    // (Freed first in `drop`; the app's device outlives it.)
    obj: Option<Remote>,
    device: wgpu::Device,
    grids: HashMap<String, Grids>,
    freed: Freed,
    status: String,
}

impl Drop for Far {
    fn drop(&mut self) {
        // What the app has submitted may still read the file's grids: they go after it.
        self.grids.clear();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.obj = None;
    }
}

impl Far {
    fn new(mut obj: Remote, device: &wgpu::Device, on: &Handles) -> Result<Far, String> {
        obj.call("open", put_handles(on).bytes())?;
        Ok(Far {
            obj: Some(obj),
            device: device.clone(),
            grids: HashMap::new(),
            freed: Freed::default(),
            status: String::new(),
        })
    }

    fn call(&mut self, verb: &str, input: &Pack) -> Result<&[u8], String> {
        let obj = self.obj.as_mut().ok_or("the engine has no gas")?;
        obj.call(verb, input.bytes())
    }

    fn step(&mut self, key: &str, mut asked: Pack) -> Result<(), String> {
        if let Ok(mut f) = self.freed.lock() {
            for id in f.drain(..) {
                asked.i("", "freed", id);
            }
        }
        let (mut status, mut read, mut colour) = (String::new(), None, None);
        pack::read(self.call("step", &asked)?, |n, v| match n {
            "status" => status = v.text(),
            "read" => read = Some(read_grid(&v)),
            "colour" => colour = Some(read_grid(&v)),
            _ => {}
        })?;
        self.status = status;
        let had = self.grids.remove(key).unwrap_or_default();
        let grids = Grids {
            read: self.take(read, had.read)?,
            colour: self.take(colour, had.colour)?,
        };
        self.grids.insert(key.to_owned(), grids);
        Ok(())
    }

    /// The grid the file `gave`, taken up on the app's device unless it is the one it `had`.
    fn take(&self, gave: Option<Given>, had: Option<Grid>) -> Result<Option<Grid>, String> {
        let Some(g) = gave else { return Ok(None) };
        if had.as_ref().is_some_and(|h| h.id == g.id) {
            return Ok(had);
        }
        if g.image == 0 || g.size.contains(&0) {
            return Err("a grid without its picture".into());
        }
        let (freed, id) = (self.freed.clone(), g.id);
        let gone = move || {
            if let Ok(mut f) = freed.lock() {
                f.push(id);
            }
        };
        // SAFETY: a grid the engine keeps until it is told `id` is let go of, on this very
        // device, left ready to be read.
        let texture =
            unsafe { same_device::borrowed(&self.device, g.image, g.size, READ_FORMAT, gone) }?;
        Ok(Some(Grid { id, texture }))
    }
}

struct Given {
    id: i64,
    image: u64,
    size: [u32; 2],
}

fn read_grid(v: &Val) -> Given {
    let mut g = Given {
        id: 0,
        image: 0,
        size: [0; 2],
    };
    // (Cut short, it has no image, and isn't taken.)
    let _ = pack::read(v.bytes(), |n, v| match n {
        "id" => g.id = v.i64().unwrap_or(0),
        "image" => g.image = v.i64().unwrap_or(0) as u64,
        "size" => g.size = array(v.i32s().map(|x| x as u32)).unwrap_or_default(),
        _ => {}
    });
    g
}

enum Runs {
    Here(Box<Gases>),
    There(Far),
}

/// An app's gases, in whichever engine is in use: after a swap they start from calm in the new
/// one, set as they were. Used on the thread the app draws on.
pub struct Gas {
    runs: Runs,
    generation: u32,
    /// What each gas was set to and shown, for the next engine.
    settings: HashMap<String, Vec<(String, f32)>>,
    pictures: HashMap<String, Picture>,
}

impl Gas {
    pub fn new(device: &wgpu::Device) -> Gas {
        Gas {
            runs: Runs::Here(Box::new(Gases::new(device))),
            generation: 0,
            settings: HashMap::new(),
            pictures: HashMap::new(),
        }
    }

    /// Sets gas `key`'s setting `name`; an engine without it leaves it.
    pub fn set(&mut self, key: &str, name: &str, v: f32) {
        let all = self.settings.entry(key.to_owned()).or_default();
        match all.iter_mut().find(|(n, _)| n == name) {
            Some((_, was)) => *was = v,
            None => all.push((name.to_owned(), v)),
        }
    }

    /// As [`Gases::picture`].
    pub fn picture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        picture: Option<([u32; 2], &[u8])>,
    ) {
        match picture {
            Some((size, rgba)) => {
                self.pictures.insert(key.to_owned(), (size, rgba.to_vec()));
            }
            None => {
                self.pictures.remove(key);
            }
        }
        if !self.follow(device, queue) {
            self.show(device, queue, key);
        }
    }

    /// Hands gas `key`'s picture to the engine it runs in.
    fn show(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: &str) {
        let picture = self.pictures.get(key);
        let shown = match &mut self.runs {
            Runs::Here(g) => {
                let p = picture.map(|(size, rgba)| (*size, rgba.as_slice()));
                g.picture(device, queue, key, p);
                Ok(())
            }
            Runs::There(f) => f.call("picture", &put_picture(key, picture)).map(|_| ()),
        };
        if let Err(e) = shown {
            failed(self.generation, &e);
        }
    }

    /// Moves to the engine in use when that changed. True when it did.
    fn follow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let (generation, link) = current();
        if generation == self.generation {
            return false;
        }
        self.generation = generation;
        // (The old engine's gases go before the new one's come: they use the same memory.)
        self.runs = Runs::Here(Box::new(Gases::new(device)));
        if in_file() {
            let far = Handles::of(device)
                .ok_or_else(|| "this phone draws without Vulkan".to_string())
                .and_then(|on| Far::new(link.make("gas")?, device, &on));
            match far {
                Ok(f) => self.runs = Runs::There(f),
                Err(e) => {
                    failed(generation, &e);
                    self.generation = current().0;
                }
            }
        }
        let keys: Vec<String> = self.pictures.keys().cloned().collect();
        for key in keys {
            self.show(device, queue, &key);
        }
        true
    }

    /// As [`Gases::step`]. An engine file that fails it is left, and the built-in engine steps.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        wgsl: &str,
        at: &GasPlace,
        t: f64,
    ) -> Result<(), String> {
        self.follow(device, queue);
        let set = self.settings.get(key).map_or(&[][..], Vec::as_slice);
        if let Runs::There(f) = &mut self.runs {
            let Err(e) = f.step(key, put_step(key, wgsl, at, t, set)) else {
                return Ok(());
            };
            failed(self.generation, &e);
            self.follow(device, queue);
        }
        let set = self.settings.get(key).map_or(&[][..], Vec::as_slice);
        match &mut self.runs {
            Runs::Here(g) => {
                for (name, v) in set {
                    g.set(key, name, *v);
                }
                g.step(device, queue, key, wgsl, at, t)
            }
            // Another file was installed this very moment: it steps next frame.
            Runs::There(_) => Ok(()),
        }
    }

    /// As [`Gases::read`].
    pub fn read(&self, key: &str) -> Option<&wgpu::Texture> {
        match &self.runs {
            Runs::Here(g) => g.read(key),
            Runs::There(f) => Some(&f.grids.get(key)?.read.as_ref()?.texture),
        }
    }

    /// As [`Gases::colour`].
    pub fn colour(&self, key: &str) -> Option<&wgpu::Texture> {
        match &self.runs {
            Runs::Here(g) => g.colour(key),
            Runs::There(f) => Some(&f.grids.get(key)?.colour.as_ref()?.texture),
        }
    }

    /// Each gas's grid and steps so far.
    pub fn status(&self) -> String {
        match &self.runs {
            Runs::Here(g) => g.status(),
            Runs::There(f) => f.status.clone(),
        }
    }
}
