//! When the liquid is at rest: still, with nothing in its input changed for a while, another step
//! would leave every map as it is. The liquid then takes none ([`super::liquid::Liquid::step`]),
//! so a panel nobody touches costs the graphics chip nothing.

use super::sparkles::{Plan, Readings};
use crate::material::Layer;

/// The fastest flow of a liquid at rest, radii a second (across and down together): a thirtieth of
/// what the flow map shows.
const STILL: f32 = 0.003;
/// The same while it carries sparkles: a tenth of the flow at which they tumble half as fast as
/// they do (sparkles.wgsl's TUMBLE_REST), so none is seen to stop.
const STILL_SPARKLES: f32 = 0.1 * STILL;
/// How long it must have been so, seconds of steps: the shear the water remembers
/// (`STIR_MEMORY`) has faded, and the readings, a step or two late, are of the liquid as it is.
const STILL_S: f32 = 2.0;

/// What a step's input asks of the graphics chip, but for its length.
#[derive(Clone, PartialEq)]
pub(super) struct Asked {
    /// What it is fed, cell by cell (its walls, its pushes, the text's zone).
    pub cells: Vec<f32>,
    /// The maps' uniforms, for a step of one second.
    pub maps: Vec<u8>,
    pub layer: Layer,
    pub plan: Plan,
}

/// How long the liquid has been still for the same input.
#[derive(Default)]
pub(super) struct Rest {
    asked: Option<Asked>,
    /// Seconds of steps.
    still: f32,
}

impl Rest {
    /// Whether a step of `dt` seconds of input `asked` can be left out, the liquid having last
    /// read `was`; `stirred`: it moved with its grid, was poured into or starts afresh, whatever
    /// its input.
    pub fn rests(&mut self, asked: &Asked, was: &Readings, dt: f32, stirred: bool) -> bool {
        let slow = if asked.plan.want > 0 {
            STILL_SPARKLES
        } else {
            STILL
        };
        let same = self.asked.as_ref() == Some(asked);
        if !same {
            self.asked = Some(asked.clone());
        }
        if stirred || !same || was.top > slow || was.unrest > 0.0 {
            self.still = 0.0;
            return false;
        }
        self.still += dt;
        self.still > STILL_S
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;

    fn asked(push: f32) -> Asked {
        Asked {
            cells: vec![0.0, push, 0.0, 0.0],
            maps: vec![0; 4],
            layer: Host::default().layer(),
            plan: Plan::default(),
        }
    }

    #[test]
    fn only_a_liquid_long_still_with_nothing_new_rests() {
        let (dt, still) = (0.1, Readings::default());
        let mut r = Rest::default();
        let mut steps = 0;
        while !r.rests(&asked(0.0), &still, dt, false) {
            steps += 1;
            assert!(steps < 100, "it never rests");
        }
        assert!(steps as f32 * dt >= STILL_S, "at once, after {steps} steps");
        // It stays at rest until its input changes, it moves, or its ink does.
        assert!(r.rests(&asked(0.0), &still, dt, false));
        assert!(!r.rests(&asked(1.0), &still, dt, false));
        let rested = |was: &Readings| {
            let mut r = Rest::default();
            (0..100).any(|_| r.rests(&asked(0.0), was, dt, false))
        };
        assert!(rested(&still));
        assert!(!rested(&Readings {
            top: 0.01,
            ..Readings::default()
        }));
        // Its sparkles tumble on in a flow too slow to see.
        let slow = Readings {
            top: 0.5 * STILL,
            ..Readings::default()
        };
        assert!(rested(&slow));
        let mut sparkling = asked(0.0);
        sparkling.plan.want = 1;
        let mut r = Rest::default();
        assert!(!(0..100).any(|_| r.rests(&sparkling, &slow, dt, false)));
        assert!(!rested(&Readings {
            unrest: 0.001,
            ..Readings::default()
        }));
    }
}
