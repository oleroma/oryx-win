//! The mouse wheel stepping through items instead of scrolling: one item per notch, however
//! many lines Windows scrolls per notch, and a touchpad's smooth scrolling counted out in
//! notch-sized steps.

/// Counts wheel movement into whole steps, keeping what's left over for the next.
#[derive(Clone, Copy, Debug, Default)]
pub struct Steps {
    left: f32,
}

impl Steps {
    /// Takes a movement of `delta` (down or right is more than 0), where `per_step` of it is
    /// one notch, and returns how many items to move: more than 0 is onward.
    pub fn take(&mut self, delta: f32, per_step: f32) -> i32 {
        let per_step = per_step.max(f32::EPSILON);
        // Turning back starts afresh, so it answers at once.
        if self.left != 0.0 && self.left.signum() != delta.signum() {
            self.left = 0.0;
        }
        self.left += delta;
        let steps = (self.left / per_step).trunc();
        self.left -= steps * per_step;
        steps as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_item_per_notch() {
        let mut steps = Steps::default();
        // Windows' usual three lines a notch.
        assert_eq!(steps.take(3.0, 3.0), 1);
        assert_eq!(steps.take(6.0, 3.0), 2);
        assert_eq!(steps.take(-3.0, 3.0), -1);
        // A touchpad, a little at a time.
        let mut steps = Steps::default();
        let moved: i32 = (0..10).map(|_| steps.take(10.0, 40.0)).sum();
        assert_eq!(moved, 2);
        // Turning back doesn't first use up what was left going the other way.
        assert_eq!(steps.take(-40.0, 40.0), -1);
    }
}
