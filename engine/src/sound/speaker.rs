//! What the mix plays through: a phone's small speaker can't move enough air below a few hundred Hz,
//! so bass sent to it only overdrives it, and it crackles. Every low note already carries its own
//! overtones ([`Voice::OVERTONES_BELOW_HZ`]), which the ear hears the note from, so on the speaker
//! [`SpeakerCut`] drops only what it can't play. A plain filter: it bends nothing, so it can add no
//! tone of its own.

use super::*;

/// Where the mix plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Output {
    /// Headphones, a car, a big speaker: anything that plays the whole range. The mix goes out as it is.
    #[default]
    FullRange,
    /// The phone's own speaker: what it can't play is cut ([`SpeakerCut`]).
    PhoneSpeaker,
}

/// The phone speaker's cut: a fourth-order Butterworth high-pass at [`HZ`](Self::HZ) on each channel.
#[derive(Clone, Debug)]
pub struct SpeakerCut {
    left: LowCut,
    right: LowCut,
}

impl Default for SpeakerCut {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeakerCut {
    /// Where the speaker stops playing well, Hz: where a note starts getting its own overtones.
    pub const HZ: f32 = Voice::OVERTONES_BELOW_HZ;

    pub fn new() -> Self {
        Self {
            left: LowCut::new(Self::HZ, SR as f32),
            right: LowCut::new(Self::HZ, SR as f32),
        }
    }

    /// `left` and `right` (the first `frames` of each) cut for the speaker, in place.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], frames: usize) {
        self.left.process(left, frames);
        self.right.process(right, frames);
    }

    pub fn clear(&mut self) {
        self.left.clear();
        self.right.clear();
    }
}
