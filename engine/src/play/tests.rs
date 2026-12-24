use super::*;
use crate::click::{ClickAt, ClickMoment, GooAt};
use crate::sound::{Instrument, Tone};

fn moment(now_ms: i64) -> ClickMoment {
    ClickMoment {
        kick: 1.0,
        speed: 0.0,
        x: None,
        now_ms,
    }
}

fn player(text: &str) -> Player {
    let mut p = Player::new();
    p.set(json::setup(text).expect("json"));
    p
}

fn notes(out: &[Do]) -> Vec<&Patch> {
    out.iter()
        .filter_map(|d| match d {
            Do::Start(p) => Some(p),
            _ => None,
        })
        .collect()
}

const ON: &str = r#"{"on":true,"volume":100,"tuning":{"instrument":"built","tone":{"partials":4,"tilt":40,"hollow":70,"stretch":45,"damping":100,"noise":25},"pitchNote":60}}"#;

#[test]
fn a_built_sound_reaches_its_note_whole() {
    let mut p = player(ON);
    let mut out = vec![];
    p.play(kind::TICK, NO_LOOK, None, moment(0), &mut out);
    assert_eq!(out[0], Do::Pulse(0));
    assert_eq!(out[1], Do::ReleaseHeld);
    let n = notes(&out);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].instrument, Instrument::Built);
    assert_eq!(
        n[0].tone,
        Tone {
            partials: 4,
            tilt: 0.4,
            hollow: 0.7,
            stretch: 0.45,
            damping: 1.0,
            noise: 0.25
        }
    );
    assert!((n[0].hz - crate::click::pitch::hz(60)).abs() < 0.01);
}

#[test]
fn nothing_plays_with_the_sound_off_or_the_menu_part_off() {
    let mut out = vec![];
    player(r#"{"on":false}"#).play(kind::TICK, NO_LOOK, None, moment(0), &mut out);
    assert!(out.is_empty());
    player(r#"{"on":true,"bank":{"off":["menu"]}}"#).play(
        kind::TICK,
        NO_LOOK,
        None,
        moment(0),
        &mut out,
    );
    assert!(notes(&out).is_empty());
}

#[test]
fn an_items_own_note_wins_over_the_tune_and_its_character() {
    let mut p = player(
        r#"{"on":true,"tuning":{"pitchNote":60},"fx":{"melody":"music_box","character":100}}"#,
    );
    p.look(3, Some(r#"{"note":7}"#));
    let at = ClickAt {
        index: 2,
        count: 5,
        key: Some(12345),
        ..Default::default()
    };
    let mut out = vec![];
    p.play(kind::TICK, 3, Some(&at), moment(0), &mut out);
    assert!((notes(&out)[0].hz - crate::click::pitch::hz(67)).abs() < 0.01);
}

#[test]
fn an_items_old_pitch_percent_stands_over_the_inherited_note() {
    let mut p = player(r#"{"on":true,"tuning":{"pitchNote":60,"sharpness":10}}"#);
    p.look(0, Some(r#"{"tuning":{"pitchPct":100}}"#));
    let mut out = vec![];
    p.play(kind::TICK, 0, None, moment(0), &mut out);
    let n = notes(&out)[0];
    assert!((n.hz - crate::click::BASE_HZ).abs() < 0.01);
    assert!((n.sharp - 0.1).abs() < 1e-6);
}

#[test]
fn a_levels_own_body_sets_the_goo_a_click_is_in() {
    let mut p = player(r#"{"on":true,"goo":{"hz":5,"settle":160,"damp":0}}"#);
    let at = ClickAt {
        goo: GooAt::Own(None),
        ..Default::default()
    };
    let mut out = vec![];
    let m = ClickMoment {
        kick: 2.0,
        ..moment(0)
    };
    p.play(kind::TICK, NO_LOOK, Some(&at), m, &mut out);
    assert_eq!(notes(&out)[0].kick, 1.0);
    p.play(kind::TICK, NO_LOOK, None, m, &mut out);
    assert_eq!(notes(&out)[0].kick, 2.0);
}

#[test]
fn goo_sounds_on_a_pick_keep_their_gap() {
    let bank = r#"{"sounds":[{"id":"a","name":"A","trigger":"pick","instrument":"glass","hz":2000,"gap":100},{"id":"b","name":"B","trigger":"open"}]}"#;
    let mut p = player(&format!(r#"{{"on":true,"pick":false,"bank":{bank}}}"#));
    let mut out = vec![];
    p.play(kind::TICK, NO_LOOK, None, moment(0), &mut out);
    let n = notes(&out);
    assert_eq!(
        n.len(),
        1,
        "the pick's goo sound, and no click (picks are off)"
    );
    assert_eq!(n[0].source, 0);
    assert_eq!(n[0].instrument, Instrument::Glass);
    p.play(kind::TICK, NO_LOOK, None, moment(50), &mut out);
    assert!(notes(&out).is_empty(), "within its gap");
    p.play(kind::TICK, NO_LOOK, None, moment(150), &mut out);
    assert_eq!(notes(&out).len(), 1);
}

#[test]
fn goo_sounds_on_a_pick_are_in_the_goo_it_lands_in() {
    let mut p = player(
        r#"{"on":true,"pick":false,"goo":{"hz":5,"settle":420,"damp":0.05},"bank":{"sounds":[{"trigger":"pick"}]}}"#,
    );
    let goo = |p: &Patch| (p.viscosity, p.settle_ms);
    let thick = (crate::click::viscosity_of(0.05), 420.0);
    let mut out = vec![];
    p.play(kind::TICK, NO_LOOK, None, moment(0), &mut out);
    assert_eq!(goo(notes(&out)[0]), thick, "the global goo");
    // A level with a body of its own, as its click is in it.
    let at = ClickAt {
        goo: GooAt::Own(Some(crate::click::Goo {
            hz: 5.0,
            settle_ms: 90.0,
            mode_damp: 0.0,
        })),
        ..Default::default()
    };
    p.play(kind::TICK, NO_LOOK, Some(&at), moment(2_000), &mut out);
    assert_eq!(notes(&out)[0].settle_ms, 90.0);
    // And the editor's Play.
    let n = p.audition(r#"{"trigger":"pick"}"#, -1, 0.0, 1.0, false);
    assert_eq!(goo(&n.unwrap()), thick);
}

#[test]
fn a_part_switched_off_takes_its_sounds_and_effects_with_it() {
    let (bank, off) = json::bank(crate::bank::json::Json::parse(
        r#"{"click":[{"signal":"stir","param":"level","amount":50},{"signal":"size","param":"pitch","amount":20}],
            "sounds":[{"trigger":"bubble"},{"trigger":"snap","effects":[{"signal":"eddies","param":"level","amount":10}]}],
            "off":["liquid"]}"#,
    ).as_ref());
    assert_eq!(off, vec![json::Part::Liquid]);
    assert_eq!(bank.click_effects.len(), 1);
    assert_eq!(bank.sounds.len(), 1);
    assert!(bank.sounds[0].effects.is_empty());
}

#[test]
fn the_vibration_follows_the_clicks_shape() {
    let p = player(r#"{"on":true,"tuning":{"repeat":3,"gap":40,"fade":50,"attack":5}}"#);
    let s = p.pulses(kind::HEAVY, NO_LOOK);
    assert_eq!(
        (s.count, s.gap_ms, s.fade, s.attack_ms, s.level),
        (3, 40.0, 0.5, 5.0, 1.0)
    );
    assert!(s.decay_ms > 0.0);
}

#[test]
fn the_graph_peaks_at_the_clicks_level() {
    let p = player(r#"{"on":true}"#);
    let w = p.wave(kind::TICK, NO_LOOK);
    let peak = w.iter().map(|v| (*v as i32).abs()).max().unwrap();
    assert_eq!(peak, (0.8 * PEAK).round() as i32);
}

#[test]
fn the_settings_preview_plays_unheld_whatever_it_plays_on() {
    let mut p = player(r#"{"on":true,"pick":false,"tuning":{"hold":80}}"#);
    let mut out = vec![];
    p.preview(kind::TICK, NO_LOOK, &mut out);
    let n = notes(&out);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].hold, 0.0);
    assert!(n[0].wob_alone);
}

#[test]
fn an_auditioned_state_sound_holds_a_moment() {
    let mut p = player(r#"{"on":true,"volume":50}"#);
    let n = p
        .audition(
            r#"{"trigger":"stir","level":80,"attack":5}"#,
            -1,
            0.7,
            1.5,
            true,
        )
        .unwrap();
    assert_eq!((n.hold, n.attack_ms, n.source), (0.8, 30.0, Patch::NONE));
    assert!(p.audition("{}", -1, 0.0, 1.0, false).is_none());
}

#[test]
fn a_click_reaches_any_apps_mixer_through_the_same_commands_and_falls_quiet() {
    // #25 Single entry point: Oryx's tab and Swipely's items speak to the mixer the same way.
    let mut p = player(r#"{"on":true}"#);
    let mut m = SynthMixer::new(192);
    for c in p.settings() {
        c.apply(&mut m);
    }
    let mut out = vec![];
    let at = ClickAt {
        index: 2,
        count: 6,
        ..ClickAt::default()
    };
    p.play(kind::TICK, NO_LOOK, Some(&at), moment(0), &mut out);
    let struck: Vec<_> = out.drain(..).map(|d| Cmd::of(d, 7)).collect();
    assert!(
        struck.iter().any(|c| matches!(c, Cmd::Start(_, 7))),
        "a note"
    );
    for c in struck {
        c.apply(&mut m);
    }
    let (mut peak, mut busy, mut blocks) = (0f32, true, 0);
    while busy && blocks < 4_000 {
        busy = m.render(1.0);
        peak = m.out.iter().fold(peak, |a, x| a.max(x.abs()));
        blocks += 1;
    }
    assert!(peak > 0.01 && peak <= 1.0, "{peak}");
    assert!(!busy, "still sounding after {blocks} blocks");
}

#[test]
fn a_still_liquid_holds_no_note_on_and_a_churning_one_does() {
    let still = Cmd::liquid(0.0, (0.0, 0.0), 0.0, 0.0);
    assert!(matches!(still[1], Cmd::Churn(e, s) if e == 0.0 && s == 0.0));
    let churning = Cmd::liquid(1.0, (12.0, 0.0), 8.0, 8.0);
    assert!(matches!(churning[0], Cmd::Liquid(_, f, side) if f == 1.0 && side == 1.0));
    assert!(matches!(churning[1], Cmd::Churn(e, _) if e > 0.5));
}
