//! What the engine's liquid is told and gives in Oryx, on the processor (no graphics device is
//! asked for here).

use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use super::*;
use engine::host::{Host, Shape, argb, hue_of, profile};
use engine::link::maps::Pictures;

const FRAME: f32 = 1.0 / 60.0;

/// The engine is the whole process's: a test that swaps it has it alone, the others share it.
static ENGINE: RwLock<()> = RwLock::new(());

fn same_engine() -> RwLockReadGuard<'static, ()> {
    ENGINE.read().unwrap_or_else(PoisonError::into_inner)
}

/// The frame: a rounded rectangle `w` by `h` points.
fn frame(w: f32, h: f32) -> Vec<Point> {
    let round = h * 0.45;
    let corners =
        [(w - round, h - round, 0.0f32), (round, h - round, 90.0), (round, round, 180.0), (w - round, round, 270.0)];
    let arc = |(cx, cy, from): (f32, f32, f32)| {
        (0..=6).map(move |k| {
            let a = (from + 15.0 * k as f32).to_radians();
            (cx + round * a.cos(), cy + round * a.sin())
        })
    };
    corners.into_iter().flat_map(arc).collect()
}

fn goo_with(over: &[(&str, f32)]) -> Goo {
    let mut vals = Values::of(APP);
    for &(name, v) in over {
        assert!(vals.set(name, v), "no setting {name}");
    }
    let mut g = Goo::default();
    g.feel(Ask::Set(vals));
    g.fit(&frame(560.0, 40.0), (100.0, 100.0), 20.0);
    g
}

fn goo() -> Goo {
    goo_with(&[])
}

fn frames(g: &mut Goo, n: usize) -> Flow {
    (0..n).map(|_| g.advance(Some(FRAME))).last().expect("a frame")
}

/// Letters over the box's left part, a pixel a point.
fn text(w: u32, h: u32, inked: impl Fn(u32, u32) -> bool) -> Text {
    let cover = (0..w * h).map(|k| if inked(k % w, k / w) { 255 } else { 0 }).collect();
    Text { w, h, cover, scale: 1.0, parts: Vec::new() }
}

/// Map `n` of `flow` (the flow, the ink, the surface, the glints) as bytes, and its width.
fn map(flow: &Flow, n: usize) -> (Vec<u8>, usize) {
    match &flow.maps.as_ref().expect("maps").pictures {
        Pictures::Bytes(all) => (all[n].rgba.clone(), all[n].w as usize),
        #[cfg(windows)]
        Pictures::Shared(_) => panic!("maps on a card"),
    }
}

/// Oryx's liquid and Goo lab's (`engine::host::Host`, as `engine/playground`'s `Goo` runs it),
/// given the same settings and the same things happening, draw the same maps with the same look
/// (Olex 2026-12-15: "There should be 0 difference between how goolab and oryx win work!").
#[test]
fn oryx_runs_its_liquid_exactly_as_goo_lab_does() {
    let _engine = same_engine();
    let (w, h) = (560.0, 40.0);
    let letters = text(w as u32, h as u32, |x, _| x < 120);
    let mut oryx = goo();
    oryx.feel(Ask::Text(letters.clone()));
    let mut lab = Host::default();
    lab.set_vals(&profile::values(APP).expect("a profile"));
    let outline: Vec<Point> = frame(w, h).iter().map(|p| (p.0 - w / 2.0, p.1 - h / 2.0)).collect();
    lab.set_outline(Some(&outline));
    lab.set_text(w as u32, h as u32, &letters.cover);
    let shape = Shape { cx: w / 2.0, cy: h / 2.0, hx: w / 2.0, hy: h / 2.0, rc: 0.0 };
    let names = engine::look::wgsl_uniforms();
    for (n, dt) in [FRAME, 1.0 / 144.0, 1.0 / 30.0].into_iter().cycle().take(40).enumerate() {
        match n {
            3 => {
                oryx.feel(Ask::Typed((200.0, 20.0), true));
                lab.typed((200.0 - w / 2.0, 0.0), true);
            }
            5 => {
                oryx.feel(Ask::Switch(true, (400.0, 20.0), Some([0.1, 0.5, 0.9])));
                lab.pour(&shape, (400.0 - w / 2.0, 0.0), argb([0.1, 0.5, 0.9], 1.0));
                lab.switched(true);
            }
            9 => {
                oryx.feel(Ask::Burst);
                lab.burst();
            }
            _ => {}
        }
        let flow = oryx.advance(Some(dt));
        for _ in 0..lab.due(dt) {
            lab.step(lab.step_len(), &shape, None);
        }
        let mut look = Vec::new();
        let at = engine::host::Shown { x: shape.cx, y: shape.cy, pointer: lab.stream(&shape, (shape.cx, shape.cy)) };
        lab.uniforms(&names, &shape, &at, &mut look);
        for (k, name) in names.iter().enumerate() {
            assert_eq!(flow.look[k * 4..k * 4 + 4], look[k * 4..k * 4 + 4], "look uniform {name} after frame {n}");
        }
        if flow.maps.is_some() {
            lab.make_maps();
            for k in 0..4 {
                assert!(map(&flow, k).0 == lab.maps[k].rgba, "map {k} after frame {n}");
            }
        }
    }
}

/// What nothing here shows: what only the graphics chip's liquid does (the engine's own tests of it
/// do), and the rim's wobble, as a tab's ends are drawn straight.
const NOT_HERE: [&str; 13] = [
    NO_BRAKE,
    "gel_rim",
    "turbulence",
    "backscatter",
    "swirl",
    "swirl_size",
    "swirl_energy",
    "rise",
    "rise_x",
    "rise_y",
    "grip",
    "spin",
    "ink_fade",
];

/// Every engine setting Settings → Animation shows reaches Oryx's liquid: changed, its maps, its
/// look, its zone or what the governor spends change (Olex 2026-12-15: "make sure margins and all
/// other settings are working").
#[test]
fn every_setting_oryx_shows_reaches_its_liquid() {
    let _engine = same_engine();
    let letters = text(560, 40, |x, y| (40..160).contains(&x) && (10..30).contains(&y));
    let run = |vals: &Values| {
        let mut g = Goo::default();
        g.feel(Ask::Set(vals.clone()));
        g.fit(&frame(560.0, 40.0), (0.0, 0.0), 20.0);
        g.feel(Ask::Text(letters.clone()));
        let mut spring = oryx_win::spring::TabSpring::default();
        spring.set(vals);
        spring.aim(Some((0.0, 100.0)), oryx_win::spring::TabMove::Carried, 0.0);
        let mut pace = engine::link::motion::Pace::default();
        pace.set(vals, Mode::Normal, 240);
        let mut out = format!("{:?}", pace.plan());
        for n in 0..12 {
            if n == 2 {
                g.feel(Ask::Typed((150.0, 20.0), true));
                g.feel(Ask::Switch(true, (400.0, 20.0), Some([0.1, 0.5, 0.9])));
            }
            let flow = g.advance(Some(FRAME));
            out += &format!("{:?}", flow.look);
            if n == 11 {
                out += &format!("{:?}{:?}{:?}", flow.maps, flow.shoal, flow.seen);
            }
        }
        // The tab, thrown on to a pill further along before it's at the first.
        for n in 0..60 {
            match n {
                2 => spring.aim(Some((200.0, 300.0)), oryx_win::spring::TabMove::Along, 0.0),
                8 => spring.aim(Some((400.0, 520.0)), oryx_win::spring::TabMove::Along, 0.0),
                _ => {}
            }
            spring.liquid(20.0, 10.0, FRAME, 40.0);
            spring.step(FRAME);
            out += &format!("{:?}", spring.drawn(40.0, 10.0, (-1e4, 1e4)));
        }
        out
    };
    // A surface pattern on, so its own settings do something.
    let mut base = Values::of(APP);
    assert!(base.set("surface", 1.0) && base.set("surface_strength", 0.5));
    let base_ran = run(&base);
    let mut dead = Vec::new();
    for (d, shown) in base.settings().iter().zip(base.shown()) {
        if !d.liquid || !shown || NOT_HERE.contains(&d.name.as_str()) {
            continue;
        }
        let mut from = base.clone();
        // A Performance level's setting, at that level.
        if d.group == "Performance" && d.name != "power" {
            let levels = [("saver", 1.0), ("smooth", 3.0), ("light", 4.0), ("ultra", 5.0)];
            let level = levels.iter().find(|(l, _)| d.name.starts_with(l)).map_or(2.0, |l| l.1);
            from.set("power", level);
        }
        // A level's Most cells, with cells so small that the frame would have more.
        let limit = d.name.strip_suffix("most_cells");
        if let Some(level) = limit {
            let level = if level == "balanced_" { "" } else { level };
            assert!(from.set(&format!("{level}detail"), 0.5), "{}'s Cell size", d.name);
        }
        let now = from.get(&d.name).expect("a setting of the list");
        let far = if now - d.min > d.max - now { d.min } else { d.max };
        // Halfway; a switch, a choice or the most cells all the way.
        let to = if limit.is_some() {
            d.min
        } else if d.step >= 1.0 {
            far
        } else {
            now + (far - now) * 0.5
        };
        let mut vals = from.clone();
        vals.set(&d.name, to);
        // Most start from the base itself: it runs once.
        let from_ran = if from == base { base_ran.clone() } else { run(&from) };
        if run(&vals) == from_ran {
            dead.push(d.name.as_str());
        }
    }
    assert!(dead.is_empty(), "settings that change nothing in Oryx's liquid: {dead:?}");
}

#[test]
fn a_switch_pours_its_colour_where_the_tab_is_and_sloshes() {
    let _engine = same_engine();
    let mut g = goo();
    let calm = frames(&mut g, 6).quick;
    g.feel(Ask::Switch(true, (80.0, 20.0), Some([0.0, 0.8, 0.2])));
    let quick = frames(&mut g, 6).quick;
    assert!(quick > calm, "{quick} {calm}");
    let flow = frames(&mut g, 54);
    let (ink, w) = map(&flow, 1);
    let green = |x: f32| {
        let k = 4 * ((ink.len() / 4 / w / 2) * w + (x / 560.0 * w as f32) as usize);
        f32::from(ink[k + 1]) - f32::from(ink[k])
    };
    assert!(green(80.0) > green(500.0) + 25.0, "{} {}", green(80.0), green(500.0));
}

#[test]
fn pours_with_no_colour_of_their_own_are_each_unlike_the_last() {
    let _engine = same_engine();
    let mut g = goo();
    let hue = |g: &mut Goo| {
        g.feel(Ask::Switch(true, (80.0, 20.0), None));
        g.hue
    };
    let (a, b) = (hue(&mut g), hue(&mut g));
    assert!((a - b).abs() > 0.2, "{a} {b}");
    let rgb = engine::host::hsv(a, 0.6);
    assert!((hue_of(rgb).expect("a colour") - a).abs() < 0.01);
}

/// A resize that leaves the left edge where it is moves the liquid with the box's middle, so it
/// stays where it was on screen: not felt as the window moving. Moving the whole box is.
#[test]
fn only_the_box_moving_is_felt_not_a_resize_nor_a_jump_to_another_screen() {
    let _engine = same_engine();
    let after = |act: &dyn Fn(&mut Goo)| {
        let mut g = goo_with(&[("typing", 0.0)]);
        frames(&mut g, 30);
        act(&mut g);
        frames(&mut g, 6).quick
    };
    let left_alone = after(&|_| {});
    let dragged = after(&|g| g.fit(&frame(560.0, 40.0), (160.0, 100.0), 20.0));
    let jumped = after(&|g| g.fit(&frame(560.0, 40.0), (3100.0, 100.0), 20.0));
    assert!(dragged > 3.0 * left_alone.max(1.0), "a drag sloshes it: {dragged}, {left_alone} left alone");
    assert!((jumped - left_alone).abs() < 1e-3, "another screen: {jumped}, {left_alone} left alone");
}

#[test]
fn opening_bursts_the_still_liquid_into_swirls_and_it_calms() {
    let _engine = same_engine();
    let mut g = goo();
    let still = frames(&mut g, 120).quick;
    g.feel(Ask::Burst);
    let burst = frames(&mut g, 6).quick;
    assert!(burst > 5.0 * still.max(0.5), "{still} {burst}");
    assert!(frames(&mut g, 600).quick < burst / 2.0);
}

/// The text's zone the engine makes (its letters grown, merged and shrunk) is what the look draws
/// its shallows from at every pixel, new each time the text changes (Olex 2026-12-16: "our mask can
/// follow our letters precisely").
#[test]
fn the_look_draws_the_shallows_from_the_engines_zone_of_the_text() {
    let _engine = same_engine();
    let mut g = goo();
    let letters = |gap: u32| {
        text(560, 40, move |x, y| {
            ((100..110).contains(&x) || (110 + gap..120 + gap).contains(&x)) && (12..28).contains(&y)
        })
    };
    g.feel(Ask::Text(letters(4)));
    let shoal = frames(&mut g, 2).shoal.expect("the zone reaches the look");
    let (w, h, zone) = shoal.picture.clone().expect("as a picture");
    assert_eq!((w, h), (560, 40));
    assert_eq!(zone[20 * 560 + 112], 255, "the gap between the letters closed");
    let again = frames(&mut g, 2).shoal.expect("still there");
    assert!(Arc::ptr_eq(&shoal, &again), "the same zone kept while the text stays");
    g.feel(Ask::Text(letters(30)));
    let new = frames(&mut g, 2).shoal.expect("new text");
    assert!(!Arc::ptr_eq(&shoal, &new), "a new zone for new text");
}

/// Olex 2026-12-15: the tab's shallows "completely misaligned"; the icon "should have separate
/// shallow zone that goes all around its circle backplate", the label its own, with Shallows ›
/// Margin. Oryx's own chain, as the frame runs it: its frame with a tab, the cover and parts drawn
/// from what lies on it, and the zone read where the look reads it: at Text depth 0 a circle of land
/// round the icon, a box round the label, water between them and round them inside the tab.
#[test]
fn the_tabs_icon_and_label_lie_on_their_own_shallows() {
    let _engine = same_engine();
    // An input 600 × 70 points with a tab 140 wide, 34 tall over its left part.
    let well = oryx_win::shape::inset_tab_frame(600.0, (34.0, 104.0), Some((60.0, 200.0, 0.0)), (20.0, 6.0), 12.0, 0.0);
    let (l, t) = well.iter().fold((f32::MAX, f32::MAX), |(l, t), &(x, y)| (l.min(x), t.min(y)));
    let shape: Vec<Point> = well.iter().map(|&(x, y)| (x - l, y - t)).collect();
    let size = shape.iter().fold((0.0f32, 0.0f32), |(w, h), &(x, y)| (w.max(x), h.max(y)));
    let mut g = goo_with(&[("shallow", 0.0), ("shallow_margin", 3.0), ("shallow_soft", 0.0)]);
    g.fit(&shape, (0.0, 0.0), 35.0);
    // The icon's backplate 20 points square, its middle at (90, 17); the label 50 × 10 from
    // x 112, in its part's box from 106 to 190 (in the frame's box).
    let icon = (90.0 - l, 17.0 - t);
    let label = (112.0 - l, 17.0 - t);
    let lying = crate::words::Lying {
        lines: Vec::new(),
        boxes: vec![[icon.0 - 10.0, icon.1 - 10.0, 20.0, 20.0], [label.0, label.1 - 5.0, 50.0, 10.0]],
        parts: vec![
            ([icon.0 - 10.0, icon.1 - 10.0, 20.0, 20.0], true),
            ([label.0 - 6.0, icon.1 - 15.0, 84.0, 30.0], false),
        ],
    };
    let (w, h, cover) = crate::words::cover(&lying, size, 1.0);
    g.feel(Ask::Text(Text { w, h, cover, scale: 1.0, parts: crate::words::parts(&lying, 1.0) }));
    let shoal = g.advance(None).shoal.expect("a zone");
    let (zw, _, zone) = shoal.picture.clone().expect("as a picture");
    let dry = |x: f32, y: f32| zone[y as usize * zw as usize + x as usize] >= 128;
    let (ix, iy) = icon;
    assert!(dry(ix, iy) && dry(ix + 10.0, iy) && dry(ix, iy - 10.0), "land round the icon");
    assert!(!dry(ix + 10.0, iy + 12.0) || !dry(ix - 11.0, iy + 11.0), "a circle, not a box");
    assert!(!dry(ix - 17.0, iy), "water past the icon's 3 points");
    let (lx, ly) = label;
    assert!(dry(lx + 25.0, ly) && dry(lx - 2.0, ly) && dry(lx + 50.0, ly), "land round the label");
    assert!(!dry(lx + 25.0, ly + 10.0), "water below the label, past its 3 points");
    assert!(!dry(lx + 25.0, ly - 10.0), "water above the label, inside the tab");
}

/// A runner shown a frame, and how far its liquid is `after` that.
fn settled(runner: &Runner) -> Arc<Flow> {
    std::thread::sleep(Duration::from_millis(80));
    runner.flow()
}

/// The liquid once stepped as often as its thread woke, whatever the screen did: now it moves on
/// for each frame shown, and never without one.
#[test]
fn it_steps_with_the_frames_shown() {
    let _engine = same_engine();
    let mut runner = Runner::default();
    runner.fit(frame(400.0, 60.0), (0.0, 0.0), 30.0);
    runner.burst();
    let mut last = Arc::<Flow>::default();
    for _ in 0..4 {
        runner.keep_alive();
        runner.shown();
        let flow = settled(&runner);
        assert!(!flow.look.is_empty() && flow.seen != last.seen, "it stood still for a frame");
        assert!(Arc::ptr_eq(&flow, &settled(&runner)), "it steps with no frame shown");
        last = flow;
    }
    assert!(runner.take_work_ms() > 0.0);
}

/// A new engine takes over with nothing showing, and the liquid is told again where it is; and
/// letting go of the graphics device returns with nothing showing too.
#[test]
fn it_follows_a_swapped_engine_and_lets_go_while_hidden() {
    let _alone = ENGINE.write().unwrap_or_else(PoisonError::into_inner);
    let mut runner = Runner::default();
    runner.fit(frame(400.0, 60.0), (0.0, 0.0), 30.0);
    runner.keep_alive();
    runner.shown();
    let before = settled(&runner);
    std::thread::sleep(SHOWN_FOR);
    engine::link::install(Some(engine::link::Link::built_in()), "");
    runner.follow();
    let after = settled(&runner);
    assert!(after.generation > before.generation, "{} {}", after.generation, before.generation);
    assert_eq!(after.look.len(), before.look.len());
    assert_eq!(after.size, (400.0, 60.0));
    let t = Instant::now();
    runner.let_go();
    assert!(t.elapsed() < LET_GO);
}
