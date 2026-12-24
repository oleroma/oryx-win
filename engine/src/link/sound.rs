//! The sound as the engine in use has it: the player, which turns what happens in the app into
//! notes ([`crate::play::Player`]), and the mixer on the audio thread, which plays them
//! ([`crate::sound::SynthMixer`]). What one tells the other ([`crate::play::Cmd`]) stays the
//! engine's own: it crosses the app as a sealed [`Mail`], and the mixer is made in the engine its
//! mail comes from, so the two always speak the same.

use super::tools::{read_vals, Values};
use super::{failed, no_call, Obj, Part, Remote, Serve};
use crate::click::{kind, ClickAt, ClickMoment, Goo, GooAt};
use crate::host::gel;
use crate::pack::{self, fields, Pack, Val};
use crate::physics::Settings;
use crate::play::{json, Cmd, Do, Player, Setup, NO_LOOK};
use crate::sound::SynthMixer;

/// The mixer's rate, Hz.
pub const RATE: u32 = crate::sound::SR as u32;

/// An item picked: the `index`th of `count` left to right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pick {
    pub index: i32,
    pub count: i32,
    /// How hard it threw the tab (1 a plain switch).
    pub kick: f32,
    /// Where it is across the screen, 0..1 (NaN: unknown).
    pub x: f32,
    pub now_ms: i64,
    /// When it was struck, ns on the app's clock.
    pub at_ns: i64,
}

fields!(Pick { i index, i count, f kick, f x, l now_ms, l at_ns });

// ---------------------------------------------------------------------------------------------
// The engine's side.

struct ServedMail(Vec<Cmd>);

impl Serve for ServedMail {
    fn call(&mut self, verb: &str, _: &[u8], _: &mut Pack) -> Result<(), String> {
        no_call(verb)
    }
    fn mail(&mut self) -> Option<&mut Vec<Cmd>> {
        Some(&mut self.0)
    }
}

pub(super) struct ServedPlayer {
    player: Player,
    dos: Vec<Do>,
    cmds: Vec<Cmd>,
}

impl Default for ServedPlayer {
    fn default() -> Self {
        ServedPlayer {
            player: Player::new(),
            dos: Vec::new(),
            cmds: Vec::new(),
        }
    }
}

impl ServedPlayer {
    fn told(&mut self, name: &str, v: &Val) -> Result<(), String> {
        match name {
            "setup" => {
                let mut s = json::setup(&v.text()).ok_or("the sound's setup isn't JSON")?;
                s.click.wobble = self.player.setup().click.wobble;
                self.set(s);
            }
            "settings" => {
                let body = gel::physics(&read_vals(v.bytes())?, &Settings::default());
                let wobble = body.as_ref().map(Goo::from);
                if self.player.setup().click.wobble != wobble {
                    let mut s = self.player.setup().clone();
                    s.click.wobble = wobble;
                    self.set(s);
                }
            }
            "pick" => {
                let mut p = Pick::default();
                pack::unpack(&mut p, v.bytes())?;
                self.pick(&p);
            }
            "liquid" => {
                let l: Vec<f32> = v.f32s().collect();
                if let [energy, x, y, curl, shear] = l[..] {
                    self.cmds.extend(Cmd::liquid(energy, (x, y), curl, shear));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn set(&mut self, s: Setup) {
        self.player.set(s);
        self.cmds.extend(self.player.settings());
    }

    fn pick(&mut self, p: &Pick) {
        let at = ClickAt {
            index: p.index,
            count: p.count,
            key: None,
            ys: None,
            note: None,
            goo: GooAt::Global,
        };
        let m = ClickMoment {
            kick: p.kick,
            speed: 0.0,
            x: (!p.x.is_nan()).then_some(p.x),
            now_ms: p.now_ms,
        };
        self.player
            .play(kind::TICK, NO_LOOK, Some(&at), m, &mut self.dos);
        self.cmds
            .extend(self.dos.drain(..).map(|d| Cmd::of(d, p.at_ns)));
    }
}

impl Serve for ServedPlayer {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let mut told = Ok(());
        pack::read(input, |n, v| {
            if told.is_ok() {
                told = self.told(n, &v);
            }
        })?;
        told?;
        match verb {
            "set" => return Ok(()),
            "play" => {}
            _ => return no_call(verb),
        }
        if self.cmds.is_empty() {
            return Ok(());
        }
        let cmds = std::mem::take(&mut self.cmds);
        let notes: Vec<f32> = cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Start(p, _) => Some(p.hz),
                _ => None,
            })
            .collect();
        out.fs("", "notes", &notes);
        out.i("", "mail", Obj::raw(Box::new(ServedMail(cmds))) as i64);
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct ServedMixer(Option<SynthMixer>);

impl Serve for ServedMixer {
    fn call(&mut self, verb: &str, input: &[u8], out: &mut Pack) -> Result<(), String> {
        let mut block = self.0.as_ref().map_or(0, |m| m.block);
        let mut mail = 0;
        pack::read(input, |n, v| match n {
            "block" => block = v.i64().unwrap_or(0).max(1) as usize,
            "mail" => mail = v.i64().unwrap_or(0),
            _ => {}
        })?;
        if self.0.as_ref().is_none_or(|m| m.block != block) {
            self.0 = Some(SynthMixer::new(block));
        }
        let m = self.0.as_mut().ok_or("no mixer")?;
        match verb {
            "set" => {}
            "take" => {
                // The app gives only mail of this table's, alive for this call ([`Mixer::take`]).
                let mail = unsafe { (mail as *mut Obj).as_mut() }.ok_or("no mail")?;
                for c in mail.it.mail().ok_or("not mail")?.drain(..) {
                    c.apply(m);
                }
            }
            "reset" => m.reset(),
            "render" => {
                out.b("", "busy", m.render(1.0));
                out.fs("", "out", &m.out);
            }
            _ => return no_call(verb),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The app's side.

/// What the player tells the mixer, on its way there.
pub struct Mail {
    mail: Remote,
    /// The pitches of the notes it starts, Hz: none, and there's nothing to wake the speaker for.
    pub notes: Vec<f32>,
}

/// What the app's moments play.
pub struct Sounds {
    part: Part,
    settings: Option<Values>,
}

impl Sounds {
    /// The player with the sound settings `setup` (`spec/sound/SETUP.md`'s JSON).
    pub fn new(setup: &str) -> Sounds {
        let mut part = Part::new("player");
        part.keep("setup", |p| p.text("", "setup", setup));
        Sounds {
            part,
            settings: None,
        }
    }

    /// The settings the click's wobble follows (the Gel body's).
    pub fn set(&mut self, vals: &Values) {
        if self.settings.as_ref() != Some(vals) {
            self.part.keep("settings", |p| p.settings(vals));
            self.settings = Some(vals.clone());
        }
    }

    /// An item picked: what the mixer is to play.
    pub fn pick(&mut self, pick: &Pick) -> Option<Mail> {
        self.part
            .tell(|p| p.bs("", "pick", pack::pack(pick).bytes()));
        self.mail()
    }

    /// How the liquid moves now ([`super::liquid::Seen`]): its surface's energy and flow (radii a
    /// second, across and down), and its mean |curl| and strain rate.
    pub fn liquid(&mut self, churn: [f32; 5]) -> Option<Mail> {
        self.part.tell(|p| p.fs("", "liquid", &churn));
        self.mail()
    }

    /// What was told since the last mail, for the mixer.
    pub fn mail(&mut self) -> Option<Mail> {
        let (mut mail, mut notes) = (0, Vec::new());
        self.part.ask("play", |n, v| match n {
            "notes" => notes = v.f32s().collect(),
            "mail" => mail = v.i64().unwrap_or(0),
            _ => {}
        });
        let api = self.part.obj.as_ref()?.api;
        let obj = mail as *mut std::ffi::c_void;
        (!obj.is_null()).then_some(Mail {
            mail: Remote { api, obj },
            notes,
        })
    }
}

/// The mixer, for the audio thread: made by its first mail, in the engine that is from.
pub struct Mixer {
    block: usize,
    mixer: Option<Remote>,
    /// The last block, stereo, interleaved.
    pub out: Vec<f32>,
}

impl Mixer {
    /// One that mixes `block` samples at a time.
    pub fn new(block: usize) -> Mixer {
        Mixer {
            block,
            mixer: None,
            out: vec![0.0; 2 * block],
        }
    }

    pub fn take(&mut self, mail: &Mail) {
        let api = mail.mail.api;
        if !self
            .mixer
            .as_ref()
            .is_some_and(|m| std::ptr::eq(m.api, api))
        {
            let mut p = Pack::new();
            p.i("", "block", self.block as i64);
            let made = super::Link {
                api,
                name: std::sync::Arc::from(""),
            }
            .make("mixer")
            .and_then(|mut m| {
                m.call("set", p.bytes())?;
                Ok(m)
            });
            self.mixer = self.heard(made);
        }
        let mut p = Pack::new();
        p.i("", "mail", mail.mail.obj as i64);
        self.call("take", &p, |_, _| {});
    }

    /// Mixes the next block into [`Mixer::out`]; true while anything sounds.
    pub fn render(&mut self) -> bool {
        let mut out = std::mem::take(&mut self.out);
        out.fill(0.0);
        let mut busy = false;
        self.call("render", &Pack::new(), |n, v| match n {
            "busy" => busy = v.bool().unwrap_or(false),
            "out" => pack::copy_f32s(&mut out, &v),
            _ => {}
        });
        self.out = out;
        busy
    }

    /// Drops every note.
    pub fn reset(&mut self) {
        self.call("reset", &Pack::new(), |_, _| {});
    }

    fn call(&mut self, verb: &str, p: &Pack, read: impl FnMut(&str, Val)) {
        let Some(m) = self.mixer.as_mut() else { return };
        let got = m.call(verb, p.bytes()).and_then(|b| pack::read(b, read));
        if self.heard(got).is_none() {
            self.mixer = None;
        }
    }

    /// An error counts against the engine only while the mixer's is the one in use.
    fn heard<T>(&self, r: Result<T, String>) -> Option<T> {
        r.map_err(|e| {
            let (generation, now) = super::current();
            let own = self
                .mixer
                .as_ref()
                .is_none_or(|m| std::ptr::eq(m.api, now.api));
            if own {
                failed(generation, &e);
            }
        })
        .ok()
    }
}
