//! What the launcher and the goo's painter (`gfx.rs`) share: the liquid, where the frame is and
//! where its tab goes, the glow, and the things the liquid is still to feel. The launcher sets
//! them as it changes; the painter reads them every frame it draws.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use engine::governor::Mode;
use engine::link::tools::Values;

use crate::frame::GlowState;
use crate::liquid::{APP, Runner};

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

/// Where things are, in the window's points, as the launcher last laid them out: what the GPUI
/// Oryx's `render_launcher` works the frame out from.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The panel's left, top and width.
    pub panel: [f32; 3],
    /// The frame's top and bottom in the panel, its corners' radius, the curves into the tab and
    /// the tab's own round ends.
    pub well: (f32, f32),
    /// How far the frame's sides are set in from the panel's.
    pub inset: f32,
    pub radius: f32,
    pub fillet: f32,
    pub round: f32,
    /// The chosen pill: its left, right and top. None with no chip.
    pub pill: Option<(f32, f32, f32)>,
    pub pill_height: f32,
    /// How much taller the input row is than one line.
    pub extra: f32,
    /// How far the chosen pill's row slid since the last frame (right positive).
    pub slid: f32,
    /// The window's top left on the screen, so moving it sloshes the liquid.
    pub screen: (f32, f32),
    /// What lies on the liquid (the typed lines, the chosen pill's icon and label, window
    /// points), and the caret.
    pub text: crate::words::Lying,
    pub caret: (f32, f32),
    /// The engine's settings (Settings → Animation, Goo lab's), Windows' power mode, and the
    /// frame rate the governor lets it run at.
    pub engine: Values,
    pub power: Mode,
    pub fps: i32,
    /// How many lobes the tab's rim wobbles in, as the governor lets it.
    pub lobes: i32,
    pub glow: GlowState,
    /// The frame's plate (sRGB) under the liquid.
    pub back: [f32; 3],
    /// The border, the shade and the tab's shadow round the frame.
    pub rim: crate::frame::Rim,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            panel: [16.0, 24.0, 680.0],
            well: (12.0, 68.0),
            inset: 4.0,
            radius: 12.0,
            fillet: 24.0,
            round: 20.0,
            pill: None,
            pill_height: 40.0,
            extra: 0.0,
            slid: 0.0,
            screen: (0.0, 0.0),
            text: Default::default(),
            caret: (0.0, 0.0),
            engine: Values::of(APP),
            power: Mode::Normal,
            fps: 60,
            lobes: oryx_win::spring::RIM_LOBES,
            glow: GlowState::new(),
            back: [0.04, 0.04, 0.04],
            rim: Default::default(),
        }
    }
}

pub struct Shared {
    /// The liquid, stepped on its own thread by the engine in use.
    pub goo: Mutex<Runner>,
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
    /// How the liquid churns as last drawn (energy, flow across and down, curl, shear), for its
    /// sound; taken by the launcher.
    pub churn: Mutex<Option<[f32; 5]>>,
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
            Arc::new(Shared {
                goo: Mutex::new(Runner::default()),
                look: Mutex::new(Look::default()),
                stirs: Mutex::new(Vec::new()),
                showing: AtomicBool::new(false),
                gpu: Mutex::new(None),
                drawn: Mutex::new(None),
                work_ms: Mutex::new(0.0),
                step: Mutex::new(std::time::Duration::from_millis(16)),
                churn: Mutex::new(None),
            })
        })
        .clone()
}
