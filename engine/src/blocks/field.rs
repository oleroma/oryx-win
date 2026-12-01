//! 🟨 Stuff: what lives on a shape (see `engine/BLOCKS.md`). Each kind is its own block with its own
//! buffers, laid out on a [`Grid`](super::grid::Grid) (row `j` at `j * w`). Moved as is from `fluid.rs`.

/// 🟨 The liquid's flow: velocity, its squeeze-free part, pressure and the scratch the pushers share.
#[derive(Clone, Debug)]
pub struct Liquid {
    /// Velocity across and down, radii per second.
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    /// The velocity before Squeeze took its squeeze out (what Pile reads).
    pub su: Vec<f32>,
    pub sv: Vec<f32>,
    /// Scratch the pushers share: forces gathered this step, or the carried velocity.
    pub u0: Vec<f32>,
    pub v0: Vec<f32>,
    /// Pressure, divergence and curl.
    pub p: Vec<f32>,
    pub div: Vec<f32>,
    pub curl: Vec<f32>,
    /// Pokes saved for the next liquid step.
    pub flow_u: Vec<f32>,
    pub flow_v: Vec<f32>,
    /// Carry's back-and-forth scratch and its bounds.
    pub u_back: Vec<f32>,
    pub v_back: Vec<f32>,
    pub u_lo: Vec<f32>,
    pub u_hi: Vec<f32>,
    pub v_lo: Vec<f32>,
    pub v_hi: Vec<f32>,
}

impl Liquid {
    /// Room for `mw` cells.
    pub fn new(mw: usize) -> Self {
        let z = || vec![0f32; mw];
        Self {
            u: z(),
            v: z(),
            su: z(),
            sv: z(),
            u0: z(),
            v0: z(),
            p: z(),
            div: z(),
            curl: z(),
            flow_u: z(),
            flow_v: z(),
            u_back: z(),
            v_back: z(),
            u_lo: z(),
            u_hi: z(),
            v_lo: z(),
            v_hi: z(),
        }
    }
}

/// 🟨 How deep the liquid is at each cell, and the height the picture shows.
#[derive(Clone, Debug)]
pub struct Depth {
    pub dep: Vec<f32>,
    pub dep_was: Vec<f32>,
    pub hgt: Vec<f32>,
    pub h_target: Vec<f32>,
    pub deep: bool,
}

impl Depth {
    /// Room for `mw` cells.
    pub fn new(mw: usize) -> Self {
        let z = || vec![0f32; mw];
        Self {
            dep: vec![1.0; mw],
            dep_was: vec![1.0; mw],
            hgt: z(),
            h_target: z(),
            deep: false,
        }
    }
}

/// 🟨 The colour floating in the liquid: four layers, plus what the ink pushers keep between steps.
#[derive(Clone, Debug)]
pub struct Ink {
    /// The dye: red, green, blue absorbance times amount, and the amount ([swipely `ir`, `ig`, `ib`, `iq`]).
    pub dye: [Vec<f32>; 4],
    pub ink_set: bool,
    pub ink_base: i32,
    pub pour_dye: [f32; 4],
    pub base_dye: [f32; 4],
    pub ink_far: f32,
    /// A shape's ink time not yet carried, and the grid its picture was drawn on.
    pub ink_wait: f32,
    pub ink_grid: (usize, usize),
    pub ink_old: Vec<f32>,
    pub ink_fwd: Vec<f32>,
    pub ink_lo: Vec<f32>,
    pub ink_hi: Vec<f32>,
    pub dye_near: Vec<i32>,
    pub dye_far: Vec<f32>,
    pub near_known: bool,
}

impl Ink {
    /// Room for `mw` cells.
    pub fn new(mw: usize) -> Self {
        let z = || vec![0f32; mw];
        Self {
            dye: [z(), z(), z(), z()],
            ink_set: false,
            ink_base: 0,
            pour_dye: [0.0; 4],
            base_dye: [0.0; 4],
            ink_far: -1.0,
            ink_wait: 0.0,
            ink_grid: (0, 0),
            ink_old: z(),
            ink_fwd: z(),
            ink_lo: z(),
            ink_hi: z(),
            dye_near: vec![0; mw],
            dye_far: z(),
            near_known: false,
        }
    }
}

/// 🟨 The flakes riding the flow: place, phase, twinkle, tumble, brightness, last wall hit.
#[derive(Clone, Debug)]
pub struct Sparkles {
    pub gx: Vec<f32>,
    pub gy: Vec<f32>,
    pub gph: Vec<f32>,
    pub grate: Vec<f32>,
    pub gaz: Vec<f32>,
    pub gb: Vec<f32>,
    pub gp_prev: Vec<f32>,
    pub gwall: Vec<f32>,
    pub bounced: f32,
    pub gn: usize,
}

impl Sparkles {
    /// Room for `most` flakes.
    pub fn new(most: usize) -> Self {
        Self {
            gx: vec![0.0; most],
            gy: vec![0.0; most],
            gph: vec![0.0; most],
            grate: vec![0.0; most],
            gaz: vec![0.0; most],
            gb: vec![0.0; most],
            gp_prev: vec![0.0; most],
            gwall: vec![-10.0; most],
            bounced: 0.0,
            gn: 0,
        }
    }
}
