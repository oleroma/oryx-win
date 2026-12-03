//! What the launcher and the goo's painter (`gfx.rs`) share: the liquid, where the frame is and
//! where its tab goes, the glow, and the things the liquid is still to feel. The launcher sets
//! them as it changes; the painter reads them every frame it draws.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use engine::host::Host;

use crate::frame::GlowState;

/// The liquid, with what the log counts.
pub struct Liquid {
    pub host: Host,
    pub frames: u64,
    pub steps: u64,
    /// Seconds spent moving the liquid on and readying its maps.
    pub busy: f64,
}

/// Something the liquid is still to feel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stir {
    /// A character typed, or taken away.
    Typed(bool),
    /// The launcher opened.
    Burst,
    /// The tab went to another pill, forward or back, pouring the new item's colour.
    Switched(bool, Option<[f32; 3]>),
}

/// Where things are, in the window's points, as the launcher last laid them out.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The well: left, top, right, bottom; its corners' radius.
    pub well: [f32; 4],
    pub radius: f32,
    /// The chosen pill: its left, right and top; and how tall pills are, how round their ends
    /// are and how round the curves into the well. None with no deck.
    pub pill: Option<(f32, f32, f32)>,
    pub pill_height: f32,
    pub round: f32,
    pub fillet: f32,
    /// The text typed, and where it starts from the well's left.
    pub text: String,
    pub text_from: f32,
    pub text_size: f32,
    /// How far the chosen pill's row slid since the last frame (right positive).
    pub slid: f32,
    /// The plate under the liquid, sRGB.
    pub back: [f32; 3],
    /// The goo's settings (Settings → Animation): the tab's body follows them.
    pub physics: oryx_win::goo::Physics,
    pub glow: GlowState,
    /// The border, the shade and the tab's shadow round the frame.
    pub rim: crate::frame::Rim,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            well: [12.0, 12.0, 692.0, 68.0],
            radius: 12.0,
            pill: None,
            pill_height: 40.0,
            round: 20.0,
            fillet: 24.0,
            text: String::new(),
            text_from: 20.0,
            text_size: 20.0,
            slid: 0.0,
            back: [0.11, 0.11, 0.12],
            physics: oryx_win::goo::Physics::profiled(),
            glow: GlowState::new(),
            rim: Default::default(),
        }
    }
}

pub struct Shared {
    pub goo: Mutex<Liquid>,
    pub look: Mutex<Look>,
    pub stirs: Mutex<Vec<Stir>>,
    /// While the launcher shows (or is being readied to), frames are drawn.
    pub showing: AtomicBool,
    /// The graphics chip that draws, once the first frame has.
    pub gpu: Mutex<Option<String>>,
    /// When the painter last drew a frame, and how long its work took (ms).
    pub drawn: Mutex<Option<Instant>>,
    pub work_ms: Mutex<f32>,
    /// How long apart the governor wants frames.
    pub step: Mutex<std::time::Duration>,
}

impl Shared {
    pub fn stir(&self, stir: Stir) {
        self.stirs.lock().unwrap().push(stir);
    }
}

pub fn shared() -> Arc<Shared> {
    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            let mut host = Host::default();
            // Oryx's own settings: the engine's oryx-win profile (Goo lab's Oryx tab).
            if let Some(vals) = engine::link::profile("oryx-win")
                && vals.len() == host.vals.len()
            {
                host.vals = vals;
            }
            Arc::new(Shared {
                goo: Mutex::new(Liquid { host, frames: 0, steps: 0, busy: 0.0 }),
                look: Mutex::new(Look::default()),
                stirs: Mutex::new(Vec::new()),
                showing: AtomicBool::new(false),
                gpu: Mutex::new(None),
                drawn: Mutex::new(None),
                work_ms: Mutex::new(0.0),
                step: Mutex::new(std::time::Duration::from_millis(16)),
            })
        })
        .clone()
}
