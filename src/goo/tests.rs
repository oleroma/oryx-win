//! The liquid's tests.

use super::*;

fn liquid() -> Goo {
    let mut goo = Goo::new(7);
    goo.fit(&[(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)], (0.0, 0.0), 30.0);
    goo
}

#[test]
fn a_stir_calms_down_by_itself_and_the_same_at_any_frame_rate() {
    let mut fast = liquid();
    let mut slow = liquid();
    fast.stir(1.0);
    slow.stir(1.0);
    for _ in 0..30 {
        fast.advance(1.0 / 240.0);
    }
    for _ in 0..4 {
        slow.advance(1.0 / 32.0);
    }
    assert!(fast.energy() > 0.5, "{}", fast.energy());
    for _ in 0..450 {
        fast.advance(1.0 / 120.0);
    }
    for _ in 0..120 {
        slow.advance(1.0 / 30.0);
    }
    assert!((fast.energy() - slow.energy()).abs() < 0.03);
    assert!(fast.energy() < 0.35, "{}", fast.energy());
}

/// How the liquid turns overall: plus clockwise on screen.
fn turning(goo: &Goo) -> f32 {
    let (w, h) = (goo.width, goo.height);
    let mut sum = 0.0;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let dv = goo.flow.1[y * w + x + 1] - goo.flow.1[y * w + x - 1];
            let du = goo.flow.0[(y + 1) * w + x] - goo.flow.0[(y - 1) * w + x];
            sum += dv - du;
        }
    }
    sum
}

#[test]
fn a_switch_swirls_the_liquid_back_against_the_move() {
    let (mut forward, mut back) = (liquid(), liquid());
    forward.switch(true, (200.0, 20.0), None);
    back.switch(false, (200.0, 20.0), None);
    for _ in 0..6 {
        forward.advance(1.0 / 60.0);
        back.advance(1.0 / 60.0);
    }
    // Rolling back against the move: forward (to the right) turns it anticlockwise.
    assert!(turning(&forward) * turning(&back) < 0.0, "{} {}", turning(&forward), turning(&back));
}

#[test]
fn a_switch_pours_its_colour_in_at_the_tab() {
    let mut goo = liquid();
    goo.switch(true, (100.0, 20.0), Some([0.0, 0.8, 1.0]));
    for _ in 0..20 {
        goo.advance(1.0 / 60.0);
    }
    let field = goo.field();
    let near = field.at(25.0, 5.0);
    let far = field.at(95.0, 10.0);
    assert!(near.colour[1] > near.colour[0] && near.amount > far.amount, "{near:?} {far:?}");
    assert!((far.colour[0] - BODY_DYE[0]).abs() < 0.05);
}

#[test]
fn a_switch_stirs_up_light_and_it_stays_sane() {
    let mut goo = liquid();
    let calm: f32 = goo.field().cells.iter().map(|c| c.stir).sum();
    goo.switch(true, (200.0, 20.0), None);
    for _ in 0..30 {
        goo.advance(1.0 / 60.0);
    }
    let field = goo.field();
    let stirred: f32 = field.cells.iter().map(|c| c.stir).sum();
    assert!(stirred > calm + 1.0);
    assert!(field.cells.iter().all(|c| c.stir.is_finite() && c.amount.is_finite()));
    assert!(!field.flakes.is_empty());
    assert!(field.flakes.iter().all(|f| f.0.is_finite() && (0.0..=1.0).contains(&f.2)));
    // Left for a while, it doesn't run away.
    for _ in 0..600 {
        goo.advance(1.0 / 30.0);
    }
    assert!(goo.flow.0.iter().chain(&goo.flow.1).all(|v| v.abs() <= FASTEST));
}

#[test]
fn a_resize_stretches_the_liquid_and_stirs_it() {
    let mut goo = liquid();
    goo.switch(true, (40.0, 20.0), Some([0.0, 0.5, 1.0]));
    goo.advance(2.0);
    let calm = goo.energy();
    let flakes = goo.field().flakes.len();
    let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
    goo.fit(&[(0.0, 0.0), (w * 1.5, 0.0), (w * 1.5, h), (0.0, h)], (0.0, 0.0), 30.0);
    goo.advance(0.1);
    let field = goo.field();
    assert!(goo.energy() > calm);
    assert!(field.flakes.len() >= flakes);
    assert!(field.flakes.iter().all(|f| f.0 >= 0.0 && f.0 <= field.width as f32));
    // The poured ink is still there, stretched, not washed out.
    assert!(field.cells.iter().any(|c| c.colour[2] > c.colour[0] + 0.2));
}

#[test]
fn resizing_and_moving_the_tab_keep_every_sparkle_in_place() {
    let mut goo = liquid();
    goo.advance(0.5);
    let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
    let cell = goo.cell;
    let before: Vec<_> = goo.flakes.iter().map(|f| (f.at.0 * cell, f.at.1 * cell)).collect();
    // Grown down and right: nothing added, nothing moved on screen (its cells grow).
    goo.fit(&[(0.0, 0.0), (w * 1.5, 0.0), (w * 1.5, h * 2.0), (0.0, h * 2.0)], (0.0, 0.0), 30.0);
    assert_eq!(goo.flakes.len(), before.len());
    let c = goo.cell;
    assert!(
        goo.flakes
            .iter()
            .zip(&before)
            .all(|(f, b)| (f.at.0 * c - b.0).abs() < 1e-2 && (f.at.1 * c - b.1).abs() < 1e-2)
    );
    // Shrunk to half: every one kept, pushed in with the wall, none flung elsewhere.
    goo.fit(&[(0.0, 0.0), (w / 2.0, 0.0), (w / 2.0, h), (0.0, h)], (0.0, 0.0), 30.0);
    assert_eq!(goo.flakes.len(), before.len());
    let cols = goo.width as f32;
    for (f, b) in goo.flakes.iter().zip(&before) {
        assert!(goo.is_open(f.at));
        // Where it was, or at the wall that passed it (the last open column).
        let to = (b.0 / goo.cell).min(cols);
        assert!(f.at.0 <= to + 0.05 && f.at.0 >= to - 1.1, "{:?} from {:?}", f.at, b);
    }
    // Only the Sparkle count setting changes how many there are.
    goo.set_physics(Physics { sparkle_count: 300.0, ..goo.physics });
    assert_eq!(goo.flakes.len(), 300);
}

#[test]
fn the_liquid_follows_from_its_physics_as_swipelys() {
    // Olex's swipely liquid gives what the frame was tuned on.
    let p = Physics::default();
    assert!((p.settle() - 24.78).abs() < 0.05, "{}", p.settle());
    assert!((p.curve() - 1.5).abs() < 1e-4);
    assert!((p.drift() - 4.0).abs() < 1e-4);
    assert!((p.turbulence() - 3.0).abs() < 1e-4);
    // Honey calms at once and barely swirls; cold, it doesn't wander.
    let honey = Physics { viscosity: 100.0, temperature: 0.0, ..p };
    assert!(honey.settle() < 1.0 && honey.turbulence() < 0.2 && honey.drift() == 0.0);
    assert_eq!(cp_text(0.0), "1.0 cP · water");
    assert_eq!(flow_text(200.0), "n 2.00 · thickens");
}

#[test]
fn a_carried_frame_sloshes_back_as_it_starts_and_on_as_it_stops() {
    let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
    let mut goo = liquid();
    goo.advance(0.5);
    // Mean depth at the right end less at the left: above 0, piled to the right.
    let lean = |goo: &Goo| {
        let (w, h) = (goo.width, goo.height);
        let side = |xs: std::ops::Range<usize>| {
            let n = (xs.len() * h) as f32;
            xs.flat_map(|x| (0..h).map(move |y| y * w + x)).map(|i| goo.depth[i]).sum::<f32>() / n
        };
        side(w - w / 4..w) - side(0..w / 4)
    };
    let calm = lean(&goo);
    let mut x = 0.0;
    let mut most_back = 0.0f32;
    // Dragged right, steadily, a second.
    for _ in 0..60 {
        x += 12.0;
        goo.fit(&shape, (x, 0.0), 30.0);
        goo.advance(1.0 / 60.0);
        most_back = most_back.min(lean(&goo) - calm);
    }
    // Then stopped.
    let mut most_on = 0.0f32;
    for _ in 0..30 {
        goo.fit(&shape, (x, 0.0), 30.0);
        goo.advance(1.0 / 60.0);
        most_on = most_on.max(lean(&goo) - calm);
    }
    assert!(most_back < -0.05, "starting piles it at the back: {most_back}");
    assert!(most_on > 0.05, "stopping throws it on: {most_on}");
    // A jump to another screen is not felt.
    let mut still = liquid();
    still.advance(3.0);
    let before = still.energy();
    still.fit(&shape, (5000.0, 0.0), 30.0);
    still.advance(1.0 / 60.0);
    assert!(still.energy() <= before + 1e-3);
}

#[test]
fn a_frame_stopping_sends_the_liquid_on_and_its_push_says_so() {
    let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
    let mut goo = liquid();
    goo.advance(1.0);
    let calm = goo.field().push;
    assert!(calm.0.abs() < 0.5 && calm.1.abs() < 1.0, "{calm:?}");
    let mut x = 0.0;
    let mut back = 0.0f32;
    for _ in 0..30 {
        x -= 12.0;
        goo.fit(&shape, (x, 0.0), 30.0);
        goo.advance(1.0 / 60.0);
        back = back.max(goo.field().push.0);
    }
    // Dragged left, it lags behind: it flows right through the frame; stopped, on left.
    let mut on = 0.0f32;
    for _ in 0..20 {
        goo.fit(&shape, (x, 0.0), 30.0);
        goo.advance(1.0 / 60.0);
        on = on.min(goo.field().push.0);
        assert!(goo.field().push.0.is_finite() && goo.field().push.1.is_finite());
    }
    assert!(back > calm.0.abs() * 2.0, "{back} {calm:?}");
    assert!(on < -calm.0.abs() * 2.0, "{on} {calm:?}");
}

#[test]
fn bulk_viscosity_smooths_squeezes_and_leaves_swirl() {
    let mut goo = liquid();
    let (w, h) = (goo.width, goo.height);
    // A front a cell wide: every other column flowing in and out.
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if goo.open[i] {
                goo.flow.0[i] = if x % 2 == 0 { 10.0 } else { -10.0 };
                goo.flow.1[i] = 0.0;
            }
        }
    }
    let energy = |goo: &Goo| goo.flow.0.iter().zip(&goo.flow.1).map(|(u, v)| u * u + v * v).sum::<f32>();
    let before = energy(&goo);
    goo.damp(0.25);
    assert!(energy(&goo) < before * 0.9, "{} of {before}", energy(&goo));
    // A plain turn has no squeeze: left as it was.
    let mut turn = liquid();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if turn.open[i] {
                (turn.flow.0[i], turn.flow.1[i]) = (-(y as f32 - cy), x as f32 - cx);
            }
        }
    }
    let before = energy(&turn);
    turn.damp(0.25);
    assert!((energy(&turn) - before).abs() < before * 0.02);
}

#[test]
fn limits_keep_the_way_of_a_diagonal() {
    let (x, y) = limit((300.0, 300.0), 60.0);
    assert!((x - y).abs() < 1e-4 && (x.hypot(y) - 60.0).abs() < 1e-3);
    let (x, y) = soft_limit((90.0, 30.0), 20.0);
    assert!((x / y - 3.0).abs() < 1e-4 && x.hypot(y) < 20.0);
    assert_eq!(limit((3.0, -4.0), 10.0), (3.0, -4.0));
}

#[test]
fn a_diagonal_drag_sloshes_diagonally() {
    // A square frame, so neither way is favoured: dragged down and right, the liquid piles
    // as much at the top as at the left.
    let shape = [(0.0, 0.0), (200.0, 0.0), (200.0, 200.0), (0.0, 200.0)];
    let mut goo = Goo::new(7);
    goo.fit(&shape, (0.0, 0.0), 30.0);
    goo.advance(0.5);
    for k in 1..=8 {
        goo.fit(&shape, (k as f32 * 40.0, k as f32 * 40.0), 30.0);
        goo.advance(1.0 / 60.0);
    }
    let (w, h) = (goo.width, goo.height);
    let mean = |cells: Vec<usize>| cells.iter().map(|&i| goo.depth[i]).sum::<f32>() / cells.len() as f32;
    let left = mean((0..h).flat_map(|y| (0..w / 4).map(move |x| y * w + x)).collect());
    let right = mean((0..h).flat_map(|y| (w - w / 4..w).map(move |x| y * w + x)).collect());
    let top = mean((0..h / 4).flat_map(|y| (0..w).map(move |x| y * w + x)).collect());
    let bottom = mean((h - h / 4..h).flat_map(|y| (0..w).map(move |x| y * w + x)).collect());
    let (across, down) = (left - right, top - bottom);
    assert!(across > 0.05 && down > 0.05, "{across} {down}");
    assert!((across - down).abs() < 0.25 * across.max(down), "{across} {down}");
}

#[test]
fn shaking_the_frame_to_and_fro_sets_the_liquid_swirling() {
    let shape = [(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)];
    let mut goo = liquid();
    goo.advance(2.0);
    let curl = |goo: &Goo| {
        let (w, h) = (goo.width, goo.height);
        let mut sum = 0.0;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                sum += ((goo.flow.1[i + 1] - goo.flow.1[i - 1]) - (goo.flow.0[i + w] - goo.flow.0[i - w])).abs();
            }
        }
        sum / (w * h) as f32
    };
    let calm = curl(&goo);
    // Shaken sideways, a few times a second.
    for k in 0..60 {
        let x = 40.0 * (k as f32 * 0.6).sin();
        goo.fit(&shape, (x, 0.0), 30.0);
        goo.advance(1.0 / 60.0);
    }
    let shaken = curl(&goo);
    assert!(shaken > 3.0 * calm.max(0.01), "{calm} {shaken}");
    assert!(goo.flow.0.iter().chain(&goo.flow.1).all(|v| v.is_finite()));
}

#[test]
fn shrinking_squeezes_the_liquid_in_and_keeps_it() {
    let mut goo = liquid();
    goo.advance(1.0);
    let (w, h) = (goo.width as f32 * goo.cell, goo.height as f32 * goo.cell);
    let volume = |goo: &Goo| goo.depth.iter().sum::<f32>() * goo.cell * goo.cell;
    let before = volume(&goo);
    // The right wall moves in by a quarter, to a whole cell.
    let to = (w * 0.75 / goo.cell).round() * goo.cell;
    goo.fit(&[(0.0, 0.0), (to, 0.0), (to, h), (0.0, h)], (0.0, 0.0), 30.0);
    let after = volume(&goo);
    assert!(after > 0.9 * before, "{before} {after}");
    // Piled at the wall that moved, and pushed in.
    let (cols, rows) = (goo.width, goo.height);
    let edge: f32 = (0..rows).map(|y| goo.depth[y * cols + cols - 1]).sum::<f32>() / rows as f32;
    assert!(edge > 1.5, "{edge}");
    let pushed: f32 = (0..rows).map(|y| goo.flow.0[y * cols + cols - 2]).sum::<f32>() / rows as f32;
    assert!(pushed < -1.0, "{pushed}");
}

#[test]
fn growing_keeps_the_liquid_where_it_was_on_screen_and_the_new_room_starts_thin() {
    let mut goo = liquid();
    goo.stir(1.0);
    goo.advance(0.5);
    let (cols, rows, cell) = (goo.width, goo.height, goo.cell);
    let volume = |goo: &Goo| goo.depth.iter().sum::<f32>() * goo.cell * goo.cell;
    let before = volume(&goo);
    let old_depth = goo.depth.clone();
    // A third taller, from the same corner: small enough to keep the same cells.
    let (w, h) = (cols as f32 * cell, rows as f32 * cell);
    goo.fit(&[(0.0, 0.0), (w, 0.0), (w, h * 4.0 / 3.0), (0.0, h * 4.0 / 3.0)], (0.0, 0.0), 30.0);
    assert_eq!((goo.width, goo.cell), (cols, cell));
    assert!(goo.height > rows);
    // Every old cell's liquid is where it was (away from the old bottom wall, which the
    // remap reads across).
    for y in 0..rows - 1 {
        for x in 0..cols {
            let (was, now) = (old_depth[y * cols + x], goo.depth[y * cols + x]);
            assert!((was - now).abs() < 1e-4, "({x}, {y}): {was} -> {now}");
        }
    }
    // The new rows start thin, and no liquid was lost.
    let last = goo.height - 1;
    assert!((0..cols).all(|x| goo.depth[last * cols + x] < 0.5));
    assert!(volume(&goo) >= before * 0.99, "{before} {}", volume(&goo));
}

#[test]
fn outside_the_shape_is_wall_with_no_flow() {
    let mut goo = Goo::new(7);
    // A pill: its four corners are outside the outline.
    let pill = [(30.0, 0.0), (370.0, 0.0), (400.0, 30.0), (370.0, 60.0), (30.0, 60.0), (0.0, 30.0)];
    goo.fit(&pill, (0.0, 0.0), 30.0);
    goo.stir(1.0);
    goo.advance(0.2);
    let (w, h) = (goo.width, goo.height);
    for i in [0, w - 1, (h - 1) * w, h * w - 1] {
        assert!(!goo.open[i]);
        assert_eq!((goo.flow.0[i], goo.flow.1[i]), (0.0, 0.0));
    }
    assert!(goo.open[(h / 2) * w + w / 2]);
    // The rim is the open cells along the walls, each with one way in.
    assert!(!goo.rim.is_empty());
    for &(i, n) in &goo.rim {
        assert!(goo.open[i]);
        assert!((n.0.hypot(n.1) - 1.0).abs() < 1e-4);
    }
}

#[test]
fn the_liquid_steps_on_its_own_thread_while_shown() {
    let mut runner = Runner::default();
    runner.fit(&[(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)], (0.0, 0.0), 30.0);
    runner.keep_alive();
    let first = runner.field().step;
    std::thread::sleep(std::time::Duration::from_millis(150));
    let later = runner.field();
    assert!(later.width > 0 && later.step > first, "{first} {}", later.step);
    // Not shown: it sleeps.
    std::thread::sleep(std::time::Duration::from_millis(400));
    let resting = runner.field().step;
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(runner.field().step, resting);
}

/// On the graphics chip the liquid stepped as often as its thread woke, about 60 times a second
/// whatever the screen did: now a step for each frame shown, and none without one.
#[test]
fn on_the_chip_it_steps_with_the_frames_shown() {
    let mut runner = Runner::default();
    runner.fit(&[(0.0, 0.0), (400.0, 0.0), (400.0, 60.0), (0.0, 60.0)], (0.0, 0.0), 30.0);
    runner.keep_alive();
    runner.set_chip(true);
    let settle = || std::thread::sleep(std::time::Duration::from_millis(100));
    // What it stepped on the processor before the chip took over goes first.
    runner.take_fed();
    settle();
    let mut steps = 0;
    for _ in 0..4 {
        runner.keep_alive();
        runner.take_fed();
        // The frame's own step or steps, however long it took.
        settle();
        let first = runner.shared.fed.lock().unwrap().len();
        settle();
        assert_eq!(runner.shared.fed.lock().unwrap().len(), first, "it steps with no frame shown");
        steps += first;
    }
    assert!(steps >= 4, "{steps} steps in 4 frames");
}

#[test]
fn typing_pushes_the_liquid_out_and_swirls_it() {
    let mut goo = liquid();
    goo.advance(1.0);
    let calm = goo.energy();
    for k in 0..8 {
        goo.typed((40.0 + k as f32 * 8.0, 40.0), true);
        goo.advance(0.1);
    }
    assert!(goo.energy() > calm);
    let field = goo.field();
    let (lo, hi) = field.cells.iter().fold((9.0f32, 0.0f32), |(l, h), c| (l.min(c.depth), h.max(c.depth)));
    assert!(lo < 0.95 && hi > 1.05, "depth {lo}..{hi}");
    assert!(field.cells.iter().all(|c| c.stir.is_finite() && c.depth.is_finite()));
}

#[test]
fn a_stirred_liquid_tilts_the_skin_over_it_and_a_calm_one_leaves_it_flat() {
    let mut goo = liquid();
    goo.advance(0.5);
    let steepest = |goo: &Goo| goo.field().cells.iter().map(|c| c.tilt.0.hypot(c.tilt.1)).fold(0.0f32, f32::max);
    assert!(steepest(&goo) < 0.05, "calm: {}", steepest(&goo));
    goo.switch(true, (200.0, 20.0), None);
    goo.advance(0.4);
    let stirred = steepest(&goo);
    // Within what swipely's height map holds, under its membrane.
    assert!(stirred > 0.1 && stirred <= MOST_SLOPE * 2.0, "stirred: {stirred}");
    assert!(goo.field().quick > 24.0);
}

#[test]
fn every_setting_starts_in_its_range_and_reads_back() {
    let made = Physics::default();
    for knob in &KNOBS {
        let v = (knob.get)(&made);
        assert!(v >= knob.min && v <= knob.max, "{} = {v}", knob.key);
        let mut p = made;
        (knob.set)(&mut p, v);
        assert!(((knob.get)(&p) - v).abs() < 1e-3, "{}", knob.key);
    }
}

#[test]
fn a_stall_moves_it_on_by_one_frame_at_most() {
    let mut goo = liquid();
    goo.keep_stirred(1.0);
    goo.advance(30.0);
    assert!(goo.energy() > 0.5);
}
