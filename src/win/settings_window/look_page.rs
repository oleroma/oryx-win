//! Settings → Look and Animation: the launcher's look, its corners, the glow and the liquid.

use super::*;

impl SettingsWindow {
    pub(super) fn look_page(&self) -> SettingPage {
        let labels = switch(
            "Names under deck icons",
            "Off shows just the icons; hovering still shows the name.",
            Config::deck_labels,
            "deckLabels",
        );
        let plates = switch(
            "Handle plates",
            "The handles above the launcher and under the popup sit on half pills, like the side buttons.",
            Config::handle_plates,
            "handlePlates",
        );
        let keep_bottom = switch(
            "Moving sets the popup's length",
            "The handle above the launcher moves it with its popup. At the bottom margin, moving further down shortens \
             the popup. On: that shorter length is kept, so moving back up moves the shorter popup. Off: the popup \
             grows back to the length its own handle set.",
            Config::move_sets_height,
            "moveSetsHeight",
        );
        SettingPage::new("Look")
            .group(SettingGroup::new().items(general_look_items()))
            .group(SettingGroup::new().title("Answer popup").items(popup_look_items()))
            .group(
                SettingGroup::new()
                    .title("Moving the launcher")
                    .description(
                        "Drag the handle above the launcher to put it anywhere on its display; it opens there from then \
                         on. Double-click the handle to put it back.",
                    )
                    .items([keep_bottom]),
            )
            .group(self.deck_group(labels))
            .group(self.corners_group(plates))
            .group(self.glow_group())
    }

    /// Sliders for the knobs `from..to` of `CORNER_KNOBS`.
    pub(super) fn knob_items(&self, from: usize, to: usize) -> Vec<SettingItem> {
        let mut items = Vec::new();
        for (knob, slider) in CORNER_KNOBS.iter().zip(&self.corner_sliders).take(to).skip(from) {
            let slider = slider.clone();
            let unit = knob.unit;
            let field = SettingField::render(move |_, _, cx| {
                let value = slider.read(cx).value().start().round();
                h_flex()
                    .w(px(260.0))
                    .gap_3()
                    .child(div().flex_1().child(Slider::new(&slider)))
                    .child(div().w(px(44.0)).text_sm().text_right().child(format!("{value:.0}{unit}")))
            });
            items.push(SettingItem::new(knob.title, field).description(knob.description));
        }
        items
    }

    /// The deck's icons: their tiles, and the names under them and in the chip.
    pub(super) fn deck_group(&self, labels: SettingItem) -> SettingGroup {
        let mut items = vec![labels];
        items.push(switch(
            "Name in the chip",
            "The chosen item's chip in the input shows its name beside its icon; off, it's just the icon in a circle.",
            Config::chip_label,
            "chipLabel",
        ));
        items.extend(self.knob_items(4, 8));
        SettingGroup::new().title("Deck icons").items(items)
    }

    /// The corners' settings, as sliders.
    pub(super) fn corners_group(&self, plates: SettingItem) -> SettingGroup {
        let mut items = vec![switch(
            "Corners rounded by hand",
            "Off: the panel's corners are as round as fits the chosen tab, which nests in them with the same room \
             all the way round. On: the panel's corners are as round as the slider below says, and each corner has \
             a handle to drag.",
            Config::bevel_corners,
            "bevelCorners",
        )];
        items.extend(self.knob_items(0, 4));
        items.extend(self.knob_items(8, 10));
        items.push(plates);
        let joined = [("0", "Joined"), ("2", "2 px"), ("4", "4 px"), ("6", "6 px"), ("10", "10 px"), ("16", "16 px")];
        items.push(number_choice(
            "Gaps",
            "Room between the panel and what sits beside it: the side buttons, the handles' plates, and the popup. \
             Joined puts them right against the panel, sharing its border.",
            &joined,
            |config| config.gap() as u64,
            "gap",
        ));
        let own = |title: &str, description: &str, key: &'static str, get: fn(&Config) -> u64| {
            let mut choices = vec![("1000", "Same as the gaps")];
            choices.extend(joined);
            number_choice(title, description, &choices, get, key)
        };
        items.push(own(
            "Side buttons' gap",
            "Room between the panel and the esc and open buttons.",
            "buttonGap",
            |config| own_gap(config, "buttonGap"),
        ));
        items.push(own("Handles' gap", "Room between the panels and the handles' plates.", "handleGap", |config| {
            own_gap(config, "handleGap")
        }));
        items.push(switch(
            "Square corners where parts meet",
            "With room between them, the panel's corner next to a side button is square. Joined parts always \
             meet square.",
            Config::square_joins,
            "squareJoins",
        ));
        SettingGroup::new().title("Corners and gaps").items(items)
    }

    /// The glow's settings, with a preview that shows it as it's set.
    pub(super) fn glow_group(&self) -> SettingGroup {
        let sliders = self.glow_sliders.clone();
        let since = self.glow_since;
        let preview =
            SettingItem::render(move |_, window, cx| glow_preview(slider_style(&sliders, cx), since, window, cx));
        let mut items = vec![preview];
        for (knob, slider) in GLOW_KNOBS.iter().zip(&self.glow_sliders) {
            let slider = slider.clone();
            let unit = if knob.key == "glowDepth" { " px" } else { "%" };
            let field = SettingField::render(move |_, _, cx| {
                let value = slider.read(cx).value().start().round();
                h_flex()
                    .w(px(260.0))
                    .gap_3()
                    .child(div().flex_1().child(Slider::new(&slider)))
                    .child(div().w(px(44.0)).text_sm().text_right().child(format!("{value:.0}{unit}")))
            });
            items.push(SettingItem::new(knob.title, field).description(knob.description));
        }
        let sliders = self.glow_sliders.clone();
        items.push(SettingItem::render(move |_, _, _| {
            let sliders = sliders.clone();
            h_flex().child(Button::new("glow-reset").label("Back to the default glow").small().on_click(
                move |_, window, cx| {
                    save(cx, |config| config.reset_glow());
                    let style = Store::get(cx).config.glow_style();
                    for (knob, slider) in GLOW_KNOBS.iter().zip(&sliders) {
                        slider.update(cx, |slider, cx| slider.set_value((knob.get)(&style).round(), window, cx));
                    }
                },
            ))
        }));
        SettingGroup::new()
            .title("Glow")
            .description(
                "The light that shines in from the popup's rim while an answer comes, and flashes when you switch deck items.",
            )
            .items(items)
    }

    /// How the liquid in the chosen tab's frame moves, as swipely's Animation tab: the liquid
    /// itself, what moves it, and what floats in it.
    pub(super) fn animation_page(&self) -> SettingPage {
        let mut page = SettingPage::new("Animation");
        let groups = [
            ("Body", "The gel the chosen tab is made of: how it's thrown from pill to pill, stretches and lands."),
            ("Liquid", "A real liquid, simulated inside the chosen tab's frame and held in by its outline."),
            (
                "Motion",
                "What else moves it: each switch shakes it, moving the launcher sloshes it, and typing pushes it.",
            ),
            (
                "Shallows",
                "The letters you type and the chosen tab's icon and label sit on the liquid: under them it runs \
                 shallow, and each new letter pushes it aside.",
            ),
            ("Sparkles and ink", "Flakes the liquid carries, and the ink each item pours in from its icon's colour."),
            (
                "Performance",
                "What the liquid may spend in Windows' Balanced mode: how fine it is, how often it steps, and how \
                 often it's drawn. Best performance uses the same detail at 120 fps.",
            ),
            (
                "Battery saver",
                "What the liquid may spend while Windows saves energy (Energy saver or Best power efficiency). \
                 Default keeps Oryx's own choice.",
            ),
        ];
        for (n, (group, description)) in groups.into_iter().enumerate() {
            let mut items = Vec::new();
            for (knob, slider) in oryx_win::goo::KNOBS.iter().zip(&self.goo_sliders).filter(|(k, _)| k.group == group) {
                if knob.exact {
                    let (key, min, max, get) = (knob.key, knob.min, knob.max, knob.get);
                    let field = SettingField::number_input(
                        NumberFieldOptions { min: min as f64, max: max as f64, step: 500.0 },
                        move |cx: &App| get(&Store::get(cx).config.goo_physics()).round() as f64,
                        move |value: f64, cx: &mut App| {
                            let value = value.round().clamp(min as f64, max as f64) as i64;
                            if Store::get(cx).config.signed_of(key) != Some(value) {
                                save(cx, |config| config.set_signed(key, value));
                            }
                        },
                    );
                    items.push(SettingItem::new(knob.title, field).description(knob.description));
                    continue;
                }
                let slider = slider.clone();
                let (unit, show) = (knob.unit, knob.show);
                let field = SettingField::render(move |_, _, cx| {
                    let value = slider.read(cx).value().start().round();
                    let text = show.map_or_else(|| format!("{value:.0}{unit}"), |show| show(value));
                    h_flex()
                        .w(px(340.0))
                        .gap_3()
                        .child(div().flex_1().child(Slider::new(&slider)))
                        .child(div().w(px(132.0)).text_sm().text_right().child(text))
                });
                items.push(SettingItem::new(knob.title, field).description(knob.description));
            }
            if n == groups.len() - 1 {
                let sliders = self.goo_sliders.clone();
                items.push(SettingItem::render(move |_, _, _| {
                    let sliders = sliders.clone();
                    h_flex().child(Button::new("goo-reset").label("Back to the default liquid").small().on_click(
                        move |_, window, cx| {
                            save(cx, |config| config.reset_goo());
                            let physics = Store::get(cx).config.goo_physics();
                            for (knob, slider) in oryx_win::goo::KNOBS.iter().zip(&sliders) {
                                slider.update(cx, |slider, cx| {
                                    slider.set_value((knob.get)(&physics).round(), window, cx)
                                });
                            }
                        },
                    ))
                }));
            }
            page = page.group(SettingGroup::new().title(group).description(description).items(items));
        }
        let engine_debug = switch(
            "Engine debug line",
            "Under the input, the frame-time governor as it runs (power mode, frame rate, step, liquid cells, the \
             frame's work against its budget) and how far the frame record has got. The record itself is always \
             kept, in %LOCALAPPDATA%\\Oryx\\engine-frames.csv.",
            Config::engine_debug,
            "engineDebug",
        );
        page.group(SettingGroup::new().title("Debug").item(engine_debug))
    }
}

/// The theme, where the launcher shows, when it closes, and how it takes keys and long prompts.
pub(super) fn general_look_items() -> [SettingItem; 7] {
    let theme = SettingItem::new(
        "Theme",
        SettingField::dropdown(
            options([("system", "Follow Windows"), ("light", "Light"), ("dark", "Dark")]),
            |cx: &App| Store::get(cx).config.theme().to_string().into(),
            |value: SharedString, cx: &mut App| {
                save(cx, |config| config.set_text("theme", if value == "system" { "" } else { &value }));
                store::apply_theme(None, cx);
                cx.refresh_windows();
            },
        ),
    );
    let stay = SettingItem::new(
        "When you click elsewhere",
        SettingField::dropdown(
            options([
                ("", "The launcher closes"),
                ("display", "It stays open if the click is on another display"),
                ("always", "It stays open until Esc"),
            ]),
            |cx: &App| Store::get(cx).config.stay_open().to_string().into(),
            |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("stayOpen", &value)),
        ),
    )
    .description(
        "Staying open, the launcher keeps its place over other windows; click it or press the hotkey to type again. \
         Esc, or opening something from it, closes it. Staying open until Esc, a round esc button beside the input \
         does the same as the key.",
    );
    let show_on = SettingItem::new(
        "Show the launcher on",
        SettingField::dropdown(
            options([
                ("", "The display with the cursor"),
                ("window", "The display with the window in use"),
                ("main", "The main display"),
            ]),
            |cx: &App| Store::get(cx).config.show_on().to_string().into(),
            |value: SharedString, cx: &mut App| save(cx, |config| config.set_text("showOn", &value)),
        ),
    )
    .description("With the desktop in front and no window in use, the cursor decides.");
    let esc_anywhere = switch(
        "Esc works from any app",
        "While the launcher shows, Esc closes the popup, then the launcher, even when another app is in front; \
         that app doesn't get it. Esc is that app's again once the launcher hides.",
        Config::esc_anywhere,
        "escAnywhere",
    );
    let esc_stick = number_choice(
        "Side buttons stick out",
        "The esc button (staying open until Esc) and the open button sit beside the input row as half pills; this \
         is how far they reach out from the launcher's sides.",
        &[("28", "28 px"), ("36", "36 px"), ("44", "44 px"), ("56", "56 px"), ("72", "72 px")],
        |config| config.esc_stick_out() as u64,
        "escStickOut",
    );
    let wrap = switch(
        "Wrap long prompts",
        "A prompt longer than the input wraps onto more lines at the launcher's width, up to 8, instead of running \
         on along one line. The line you type on stays put: the launcher grows upward, moving the deck up, as far as \
         the push zone's line near the top of the screen.",
        Config::wrap_prompts,
        "wrapPrompts",
    );
    let wheel = switch(
        "Wheel steps through items",
        "Each notch of the mouse wheel moves to the next item instead of scrolling: over the deck as Tab does, \
         scrolling a long row once it gets to the row's end; over the results as the arrow keys do.",
        Config::wheel_steps,
        "wheelSteps",
    );
    [theme, show_on, stay, esc_anywhere, esc_stick, wrap, wheel]
}

/// The answer popup: websites in it, phone pages, the open button, and dragging its handle.
pub(super) fn popup_look_items() -> [SettingItem; 5] {
    let popup = switch(
        "Websites open in the answer popup",
        "Tab to a website item, or click it, and its page shows under the launcher first; what you click there opens in the browser. Each website item can say otherwise in its settings.",
        Config::page_popup,
        "pagePopup",
    );
    let mobile = SettingItem::new(
        "Phone pages in a narrow popup",
        SettingField::dropdown(
            options([
                ("0", "Never"),
                ("400", "Narrower than 400"),
                ("480", "Narrower than 480"),
                ("560", "Narrower than 560"),
                ("640", "Narrower than 640"),
                ("720", "Narrower than 720"),
            ]),
            |cx: &App| Store::get(cx).config.mobile_below().to_string().into(),
            |value: SharedString, cx: &mut App| {
                if let Ok(value) = value.parse() {
                    save(cx, |config| config.set_number("mobileBelow", value));
                }
            },
        ),
    )
    .description(
        "Made narrower than this, the page popup asks sites for the pages they make for phones, and reloads; \
         wider again, it goes back to the computer pages.",
    );
    let push = SettingItem::new(
        "Push the launcher up",
        SettingField::dropdown(
            options([
                ("0", "Never"),
                ("3", "3% from the edge"),
                ("6", "6% from the edge (about 2 cm on 27\")"),
                ("10", "10% from the edge"),
                ("15", "15% from the edge"),
            ]),
            |cx: &App| Store::get(cx).config.push_zone().to_string().into(),
            |value: SharedString, cx: &mut App| {
                if let Ok(value) = value.parse() {
                    save(cx, |config| config.set_number("pushZone", value));
                }
            },
        ),
    )
    .description(
        "Dragging the handle under the answer down to this line stops its bottom edge and the cursor there; \
         dragging on lifts the whole launcher instead, so the answer grows upward, until its top is as near the \
         screen's top as the line is to the bottom. It's back in its place the next time it opens.",
    );
    let open_button = switch(
        "Open button",
        "A round button outside the input row's end, while a page or an answer shows: it opens the page in the \
         browser, as Return does, or the answer in the answer window.",
        Config::open_button,
        "openButton",
    );
    let side = switch(
        "Drag the launcher sideways",
        "Dragging the handle under the answer left or right moves the launcher, and it opens there from then on. \
         Double-click the handle to put it back in the middle.",
        Config::side_drag,
        "sideDrag",
    );
    [popup, mobile, open_button, push, side]
}

/// A small panel with the glow inside it as set, going through what it shows in the popup:
/// the waiting light, the neon while an answer is written, and its fade.
pub(super) fn glow_preview(
    style: oryx_win::glow::Style,
    since: std::time::Instant,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    use crate::win::launcher::{Glow, PANEL_RADIUS, glow_layers, inner_light};
    use oryx_win::glow::blend;
    const WAIT: f32 = 3.0;
    const WRITE: f32 = 7.0;
    const FADE: f32 = 1.6;
    const REST: f32 = 1.0;
    const SHIFT: f32 = 0.45;
    let secs = since.elapsed().as_secs_f32();
    let t = secs % (WAIT + WRITE + FADE + REST);
    let now = std::time::Instant::now();
    let layers = if t < WAIT {
        glow_layers(Glow::Waiting, secs, style, None)
    } else if t < WAIT + WRITE {
        let writing = glow_layers(Glow::Writing, secs, style, None);
        let mix = (t - WAIT) / SHIFT;
        if mix < 1.0 { blend(glow_layers(Glow::Waiting, secs, style, None), writing, mix) } else { writing }
    } else if t < WAIT + WRITE + FADE {
        let at = now - std::time::Duration::from_secs_f32(t - WAIT - WRITE);
        glow_layers(Glow::Ending(at), secs, style, None)
    } else {
        Vec::new()
    };
    window.request_animation_frame();
    let theme = cx.theme();
    div()
        .w_full()
        .flex()
        .justify_center()
        .py_2()
        .child(
            div()
                .relative()
                .w(px(420.0))
                .h(px(120.0))
                .child(
                    div()
                        .size_full()
                        .rounded(px(PANEL_RADIUS))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .p_4()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(
                            "The sky looks blue because air scatters short, blue wavelengths of sunlight \
                             much more than long, red ones.",
                        ),
                )
                .child(inner_light(&layers, [PANEL_RADIUS; 4])),
        )
        .into_any_element()
}
