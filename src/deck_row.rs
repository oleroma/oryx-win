//! The chosen pill's deck row as a loop seen through the panel (see `win::launcher`): where it
//! is seen from, and which pills show, as Tab moves the chosen pill along it.

/// A row laid out in the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// Where the row is seen from now: its length along from its first pill's start to the
    /// panel's left end, DIPs, round the loop.
    pub view: f32,
    /// How far the row slid (DIPs, right positive) for the chosen pill to land within the margins.
    pub slid: f32,
    /// Where the chosen pill's left end is, DIPs from the panel's left end.
    pub x: f32,
    /// The pills shown, as places in the row, from the one under the panel's left end on, round
    /// the loop as often as fills the panel; how far that first one is cut off at the left; and
    /// which of them is the chosen pill.
    pub pills: Vec<usize>,
    pub cut: f32,
    pub chosen: Option<usize>,
}

/// Lays out a row of pills `widths` wide (DIPs) in a panel `room` wide, its pill `at` chosen,
/// seen from `view` (see [`Laid::view`]) before. Of the chosen pill's places round the loop, it
/// takes the one nearest `tab_was` (where the chosen pill's left end was), else the one nearest
/// the panel's middle; the row then slides just enough for it to keep the 2 pills before it in
/// view on the left and the 2 after it and `peek` of the third on the right, or to the middle
/// where those overlap. None for a row with no length.
pub fn lay(widths: &[f32], at: usize, view: f32, tab_was: Option<f32>, room: f32, peek: f32) -> Option<Laid> {
    let n = widths.len();
    let length: f32 = widths.iter().sum();
    if n == 0 || at >= n || length < 1.0 {
        return None;
    }
    let width = |k: isize| widths[k.rem_euclid(n as isize) as usize];
    let before: f32 = widths[..at].iter().sum();
    let cell = widths[at];
    let x = {
        let x = (before - view).rem_euclid(length);
        let aim = tab_was.unwrap_or(room / 2.0 - cell / 2.0);
        (-3..=3).map(|k| x + k as f32 * length).min_by(|a, b| (a - aim).abs().total_cmp(&(b - aim).abs())).unwrap_or(x)
    };
    let a = at as isize;
    let lo = width(a - 1) + width(a - 2);
    let hi = room - (width(a + 1) + width(a + 2) + peek * width(a + 3));
    // How far the row slides left.
    let shove = if lo + cell > hi {
        x + cell / 2.0 - room / 2.0
    } else if x < lo {
        x - lo
    } else if x + cell > hi {
        x + cell - hi
    } else {
        0.0
    };
    let view = (view + shove).rem_euclid(length);
    let x = x - shove;
    let mut start = 0.0;
    let mut first = 0;
    for (i, &w) in widths.iter().enumerate() {
        if start + w > view {
            first = i;
            break;
        }
        start += w;
    }
    let cut = view - start;
    let mut pills = Vec::new();
    let mut reach = -cut;
    let mut chosen = None;
    let mut k = first;
    while reach < room + 1.0 || pills.len() < n {
        if chosen.is_none() && k % n == at && (reach - x).abs() < 0.5 {
            chosen = Some(pills.len());
        }
        pills.push(k % n);
        reach += widths[k % n];
        k += 1;
    }
    Some(Laid { view, slid: -shove, x, pills, cut, chosen })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::{Body, TabMove, TabSpring};

    /// Tab pressed `presses` times (`forward` or back) along a row in a panel `room` wide, each a
    /// quarter of a second apart, the tab's spring following as the launcher drives it: after
    /// each, the tab drawn must have come to rest on the chosen pill.
    fn follow(widths: &[f32], room: f32, presses: usize, forward: bool) {
        follow_at(widths, room, presses, forward, 60)
    }

    fn follow_at(widths: &[f32], room: f32, presses: usize, forward: bool, gap: usize) {
        let body = Body::default();
        let mut spring = TabSpring::default();
        let (mut view, mut tab_was) = (0.0, None);
        let mut at = 0usize;
        let n = widths.len();
        let lay_now = |at: usize, view: &mut f32, tab_was: &mut Option<f32>| {
            let l = lay(widths, at, *view, *tab_was, room, 0.34).unwrap();
            *view = l.view;
            *tab_was = Some(l.x);
            assert!(l.chosen.is_some(), "chosen pill not laid: {l:?}");
            l
        };
        let l = lay_now(at, &mut view, &mut tab_was);
        spring.aim(Some((l.x, l.x + widths[at])), TabMove::Carried, l.slid);
        for press in 0..presses {
            at = if forward { (at + 1) % n } else { (at + n - 1) % n };
            let l = lay_now(at, &mut view, &mut tab_was);
            let pill = (l.x, l.x + widths[at]);
            spring.aim(Some(pill), TabMove::Along, l.slid);
            for f in 0..gap {
                // The frames after: no switch, the row where it is.
                if f > 0 {
                    let l = lay_now(at, &mut view, &mut tab_was);
                    spring.aim(Some((l.x, l.x + widths[at])), TabMove::Carried, l.slid);
                }
                spring.step(1.0 / 120.0, &body, -35.0, 1.0);
            }
            if gap < 60 && press + 1 < presses {
                continue;
            }
            for _ in 0..240 {
                let l = lay_now(at, &mut view, &mut tab_was);
                spring.aim(Some((l.x, l.x + widths[at])), TabMove::Carried, l.slid);
                spring.step(1.0 / 120.0, &body, -35.0, 1.0);
            }
            let drawn = spring.drawn(&body, 36.0, 20.0, (-1e4, 1e4)).unwrap();
            assert!(
                (drawn.0 - pill.0).abs() < 1.0 && (drawn.1 - pill.1).abs() < 1.0,
                "press {press} (to {at}): drawn {drawn:?}, pill {pill:?}"
            );
        }
    }

    #[test]
    fn the_tab_lands_on_its_pill_round_a_short_row_in_a_wide_panel() {
        follow(&[100.0, 80.0, 120.0], 900.0, 10, true);
        follow(&[100.0, 80.0, 120.0], 900.0, 10, false);
    }

    #[test]
    fn the_tab_lands_on_its_pill_round_a_long_row() {
        let w = [100.0, 80.0, 120.0, 90.0, 110.0, 95.0, 105.0, 85.0, 130.0, 70.0];
        follow(&w, 600.0, 25, true);
        follow(&w, 600.0, 25, false);
    }

    #[test]
    fn the_tab_lands_on_its_pill_in_a_narrow_panel() {
        follow(&[100.0, 80.0, 120.0, 90.0, 110.0], 300.0, 12, true);
    }

    #[test]
    fn the_tab_lands_round_any_row_at_any_speed_either_way() {
        let mut failed = Vec::new();
        let rows: [&[f32]; 4] = [
            &[100.0, 80.0, 120.0],
            &[100.0, 80.0, 120.0, 90.0, 110.0],
            &[100.0, 80.0, 120.0, 90.0, 110.0, 95.0, 105.0, 85.0, 130.0, 70.0],
            &[90.0; 7],
        ];
        for row in rows {
            for room in [250.0, 300.0, 450.0, 600.0, 900.0, 2400.0] {
                for gap in [6, 12, 24, 60] {
                    for fwd in [true, false] {
                        if std::panic::catch_unwind(|| follow_at(row, room, 15, fwd, gap)).is_err() {
                            failed.push((row.len(), room, gap, fwd));
                        }
                    }
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
}
