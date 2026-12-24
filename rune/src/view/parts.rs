//! The launcher's parts as elements: the handles, the deck's pills, the input, the results, the cards and the answer panel.

use super::*;

/// Oryx's own icon, for the Oryx pill.
pub(super) fn search_icon() -> &'static rune::Pixels {
    static ICON: std::sync::OnceLock<rune::Pixels> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        crate::launcher::png_pixels(include_bytes!("../../../assets/oryx-128.png"))
            .map(|(pixels, _)| pixels)
            .unwrap_or_default()
    })
}

/// What an element under the mouse lights: `over` while the pointer is in it.
pub(super) fn hover(e: El, over: Over) -> El {
    e.on_hover_change(move |s: &mut State, inside: bool, _: &mut Tx| {
        if inside {
            s.over = Some(over);
        } else if s.over == Some(over) {
            s.over = None;
        }
    })
}

/// A handle's bar, 48 by 4, lighter while its handle is under the mouse.
pub(super) fn bar(x: f32, y: f32, lit: bool, p: &Palette) -> El {
    el().absolute(x, y).size(48.0, 4.0).radius(2.0).fill(if lit { p.muted } else { p.border })
}

/// A handle's plate: a half pill `radii`, `PLATE_WIDTH` wide, its flat side toward the panel.
pub(super) fn plate(s: &State, p: &Palette, at: (f32, f32), radii: [f32; 4]) -> Vec<El> {
    let config = &s.store.config;
    if !config.handle_plates() {
        return Vec::new();
    }
    let h = reveal::MARGIN_TOP - reveal::handle_gap();
    let radii = radii.map(|r| r.min(config.side_button_radius()));
    chrome::surface(
        &s.pics,
        (at.0, at.1, PLATE_WIDTH, h),
        (radii, config.corner_smoothing()),
        (p.background, Some(p.border)),
        s.geo.scale,
        (0.0, 0.0),
    )
}

/// The handle over the panel: dragging it moves the launcher; a double click puts it back.
pub(super) fn move_handle(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let lit = s.over == Some(Over::Move) || matches!(s.grip, Some(Grip::Move { .. }));
    let middle = g.left + g.width / 2.0;
    if s.store.config.handle_plates() {
        let h = reveal::MARGIN_TOP - reveal::handle_gap();
        out.extend(plate(s, p, (middle - PLATE_WIDTH / 2.0, g.root), [f32::MAX, f32::MAX, 0.0, 0.0]));
        out.push(bar(middle - 24.0, g.root + (h - 4.0) / 2.0, lit, p));
    } else {
        out.push(bar(middle - 24.0, g.root + (reveal::MARGIN_TOP - 4.0) / 2.0, lit, p));
    }
    let grip = el()
        .key("move-handle")
        .absolute(g.left, g.root)
        .size(g.width, reveal::MARGIN_TOP)
        .cursor(Cursor::Grab)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_move(d, tx));
    out.push(hover(grip, Over::Move));
}

/// The deck's pills, but the chosen one: filled, faded further from the tab, cut short of the
/// panel's curve.
pub(super) fn deck_pills(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    if g.pills.is_empty() {
        return;
    }
    let (cl, cr) = g.cut;
    let (ct, ch) = (g.top + 1.0, g.deck);
    let mut holder = el().absolute(cl, ct).size((cr - cl).max(0.0), ch).clip_rounded(0.0);
    for pill in g.pills.iter().filter(|pill| !pill.chosen) {
        for image in chrome::surface(
            &s.pics,
            (pill.x, pill.y, pill.w, pill.h),
            ([s.look.pill_round(); 4], s.store.config.tile_smoothing()),
            (p.secondary, None),
            g.scale,
            (cl, ct),
        ) {
            holder = holder.child(image.opacity(pill.shown));
        }
        if let Some(halo) = pin_halo(s, pill, (cl, ct)) {
            holder = holder.child(halo.opacity(pill.shown));
        }
        holder = holder.child(pill_face(s, p, pill, (cl, ct)).opacity(pill.shown));
    }
    out.push(holder.on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| s.wheel(true, e, tx)));
    for (fade, from_left) in g.fades.iter().zip([true, false]) {
        if let Some(bounds) = fade
            && let Some(e) = chrome::fade(&s.pics, *bounds, p.strip(), from_left, g.scale)
        {
            out.push(e);
        }
    }
}

/// Neon light inside a pinned pill that isn't chosen, where something is kept going, as the
/// tab's own glow is: the GPUI Oryx's halo, standing still.
pub(super) fn pin_halo(s: &State, pill: &Pill, origin: (f32, f32)) -> Option<El> {
    let item = s.deck.items.get(pill.index)?;
    if !s.pins.contains_key(&item.id) {
        return None;
    }
    let layers = oryx_win::glow::layers(oryx_win::glow::Light::Writing, 0.0, PIN_HALO, s.store.config.glow_style());
    if layers.is_empty() {
        return None;
    }
    let halo = layers.into_iter().fold(
        el().absolute(pill.x - origin.0, pill.y - origin.1).size(pill.w, pill.h).radius(s.look.pill_round()),
        |halo, layer| {
            let [r, g, b, a] = layer.color;
            halo.box_shadow(rune::Shadow {
                x: layer.offset[0],
                y: layer.offset[1],
                blur: layer.blur,
                spread: layer.spread,
                color: Color { r, g, b, a },
                inset: true,
            })
        },
    );
    Some(halo)
}

/// A pill's face: its icon and its label, clicked to choose it; placed in a parent at `origin`.
pub(super) fn pill_face(s: &State, p: &Palette, pill: &Pill, origin: (f32, f32)) -> El {
    let look = s.look;
    let index = pill.index;
    let icon = if index == s.search_index() {
        el().size(look.tile, look.tile).pixels_fit(search_icon(), SurfaceFit::Fit)
    } else {
        item_icon(s, p, index)
    };
    let mut body = row()
        .absolute(pill.x - origin.0, pill.y - origin.1)
        .size(pill.w, pill.h)
        .px(look.room - PILL_GAP / 2.0)
        .py(0.0)
        .gap(look.room)
        .items_center()
        .child(icon);
    if look.labels {
        body = body.child(text(s.pill_label(index)).font(SMALL).color(p.text).truncate().grow(1.0));
    } else {
        body = body.help(s.pill_label(index));
    }
    if pill.shown > 0.05 {
        let copy_x = pill.copy_x;
        body = body
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                if copy_x.is_some() {
                    s.deck_tab_x = copy_x;
                }
                if index == s.search_index() {
                    s.click_search();
                } else {
                    s.click_item(index, tx);
                }
            })
            .on_secondary_press(move |s: &mut State, _: PointerPress, _: &mut Tx| {
                // On the chosen pill it pins it; elsewhere it edits the item. The Oryx pill
                // isn't an item: nothing to pin or edit.
                if index == s.search_index() {
                } else if s.is_chosen(index) {
                    s.toggle_chip_pin();
                } else {
                    let item = s.deck.items.get(index).map(|item| item.id.clone());
                    crate::settings::open(item, s.settings_icons());
                }
            });
    }
    body
}

/// A deck item's icon on its rounded tile: the app's, the site's, or its glyph; an Ask item's
/// model version on a badge.
pub(super) fn item_icon(s: &State, p: &Palette, index: usize) -> El {
    let look = s.look;
    let size = look.tile;
    let Some(item) = s.deck.items.get(index) else { return el().size(size, size) };
    let config = &s.store.config;
    let file = oryx_win::deck::icon_file(item).and_then(crate::file_icon::get);
    let app = file.as_ref().or_else(|| oryx_win::deck::icon_app(item).and_then(|app| s.icons.get(app)));
    let site = oryx_win::deck::site_host(item).and_then(|host| s.site_icons.get(&host));
    let badge = oryx_win::sys::ai::ask_badge(item, config);
    let ask = badge.as_ref().and_then(|(host, _)| s.site_icons.get(*host));
    let mut tile = el().size(size, size).radius(look.tile_round()).fill(p.border).center();
    tile = if let Some(pixels) = app {
        tile.child(el().size(size * 0.7, size * 0.7).pixels_fit(pixels, SurfaceFit::Fit))
    } else if let Some(pixels) = site.or(ask) {
        tile.child(el().size(size * 0.6, size * 0.6).pixels_fit(pixels, SurfaceFit::Fit))
    } else {
        tile.child(text(oryx_win::deck::glyph(item)).font(TextStyle::new(size * 0.5, 400.0)).color(p.text))
    };
    let icon = match badge {
        Some((_, version)) if !version.is_empty() => {
            let lh = (size * 0.4).max(10.0);
            el().size(size, size).child(tile).child(
                el().absolute(size - 14.0, size - lh + 3.0).px(3.0).py(0.0).radius(4.0).fill(p.primary).child(
                    text(version.to_string())
                        .font(TextStyle::new((size * 0.3).max(8.0), 400.0).lh(lh))
                        .color(p.primary_text),
                ),
            )
        }
        _ => tile,
    };
    if !s.pins.contains_key(&item.id) {
        return icon;
    }
    // A pin on its top-right corner: a pinned item, kept as it was left.
    let pin = (size * 0.42).max(12.0);
    el().size(size, size).child(icon).child(
        el().absolute(size - pin * 0.7, -pin * 0.3)
            .size(pin, pin)
            .radius(pin / 2.0)
            .fill(p.background)
            .border(1.0, p.border)
            .center()
            .child(text("📌").font(TextStyle::new(pin * 0.62, 400.0).lh(pin))),
    )
}

/// The input's line: the prompt, and the answer as you type after its text or at its end.
pub(super) fn input(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let line = INPUT_LINE;
    let x = g.left + g.row_pad.0;
    let w = (g.width - g.row_pad.0 - g.row_pad.1).max(10.0);
    let middle = g.top + g.body_top + INPUT_HEIGHT / 2.0 - g.lift;
    let style = INPUT_STYLE;
    // The text sits at the field's bottom, the line being typed where one line's would be at the
    // row's bottom: a row made taller (its handle dragged) has room above the text, not below it
    // (Olex 2026-12-15: "text should stay at the bottom of input filed"). Past what the row holds
    // the field scrolls.
    let room = line + g.field_extra;
    let lines = s.prompt_lines(w).len().max(1) as f32;
    let tall = (lines * line).min(room);
    let field = text_input(&s.query, style)
        .key("query")
        .label("Search")
        .wrap_anywhere()
        .w(w)
        .h(tall)
        .color(p.text)
        .placeholder(s.placeholder(), p.muted)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _| s.typed())
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| s.key(ev, tx));
    out.push(field.absolute(x, middle - line / 2.0 + room - tall));
    if let Some(answer) = &s.answer
        && g.field_extra <= 0.0
        && !s.query.text.contains('\n')
    {
        let label = format!(" = {answer}");
        let typed = crate::words::text_width(&s.query.text, INPUT_STYLE);
        let width = crate::words::text_width(&label, INPUT_STYLE);
        let after = x + typed;
        let at = if after + width + 24.0 < x + w { after } else { x + w - width };
        out.push(text(label).font(style).color(p.muted).absolute(at, middle - line / 2.0));
    }
}

/// The prompt's lines in a field `width` wide, as the field wraps them: at spaces, and inside a
/// word only where the word alone is wider than the line. At most `INPUT_LINES`, the last ones.
pub(super) fn wrap_prompt(text: &str, width: f32) -> Vec<std::ops::Range<usize>> {
    let wide = |range: std::ops::Range<usize>| rune::text::measure(&text[range], &[], INPUT_STYLE, None).0;
    let mut lines = Vec::new();
    for (line, _) in rune::text::measure_lines(text, INPUT_STYLE, Some(width)) {
        // A word wider than the line breaks where it reaches the line's end.
        let mut start = line.start;
        while start < line.end && wide(start..line.end) > width + 0.5 {
            let cuts: Vec<usize> = text[start..line.end].char_indices().skip(1).map(|(i, _)| start + i).collect();
            let fits = cuts.partition_point(|&cut| wide(start..cut) <= width + 0.5);
            let cut = if fits == 0 { cuts.first().copied().unwrap_or(line.end) } else { cuts[fits - 1] };
            lines.push(start..cut);
            start = cut;
        }
        lines.push(start..line.end);
    }
    // A line break at the end starts a line with nothing on it yet.
    if text.ends_with('\n') && lines.last().is_none_or(|r| r.start < text.len()) {
        lines.push(text.len()..text.len());
    }
    if lines.is_empty() {
        lines.push(0..0);
    }
    let skip = lines.len().saturating_sub(INPUT_LINES);
    lines.drain(..skip);
    lines
}

/// The results, under the input: rows that open on a click and pin on a right click.
pub(super) fn results(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    if s.rows.is_empty() || s.reply.is_some() || s.page.is_some() {
        return;
    }
    let (x, w) = (g.left + 1.0, g.width - 2.0);
    out.push(el().absolute(x, g.list.0).size(w, 1.0).fill(p.border));
    let pins = s.store.config.pins();
    let query = s.text();
    let on = s.highlighted();
    let mut list = col().w(w - LIST_PADDING * 2.0);
    for (n, kind) in s.rows.iter().copied().enumerate() {
        let (image, sign, label, pinned) = match kind {
            Row::Entry(index) | Row::Meaning(index) => {
                let Some(entry) = s.catalog.entry(index) else { continue };
                let sign = if entry.id.starts_with("shortcut:") {
                    "⚡".to_string()
                } else if s.catalog.is_setting(index) {
                    "⚙".to_string()
                } else {
                    entry.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
                };
                (s.icons.get(&entry.id), sign, entry.name.clone(), pins.contains(&entry.id))
            }
            Row::SearchSettings => (None, "⚙".to_string(), format!("Search Settings for \"{query}\""), false),
            Row::Suggestion(i) => (None, "🔍".to_string(), s.suggestions.get(i).cloned().unwrap_or_default(), false),
        };
        let lit = on == Some(n);
        let fg = if lit { p.accent_text } else { p.text };
        let icon = match image {
            Some(pixels) => el().size(ICON, ICON).pixels_fit(pixels, SurfaceFit::Fit),
            None => el().size(ICON, ICON).radius(6.0).fill(p.border).center().child(text(sign).font(BODY).color(fg)),
        };
        let mut line = row()
            .key(format!("row/{n}"))
            .w_full()
            .h(ROW_HEIGHT)
            .px(12.0)
            .py(0.0)
            .gap(12.0)
            .items_center()
            .radius(g.match_round)
            .child(icon)
            .child(text(label).font(BODY).color(fg).truncate().grow(1.0));
        if matches!(kind, Row::Meaning(_)) {
            line = line.child(text("by meaning").font(TINY).color(fg).opacity(0.6));
        }
        if pinned {
            line = line.child(text("📌").font(TINY).opacity(0.7));
        }
        if lit {
            line = line.fill(p.accent);
        }
        list = list.child(
            line.on_press_tx(move |s: &mut State, tx: &mut Tx| s.open_row(n, tx))
                .on_secondary_press(move |s: &mut State, _: PointerPress, _: &mut Tx| s.toggle_pin_row(n)),
        );
    }
    let inner = (g.list.1 - 1.0 - LIST_PADDING * 2.0).max(0.0);
    out.push(
        col()
            .key("rows")
            .absolute(x + LIST_PADDING, g.list.0 + 1.0 + LIST_PADDING)
            .size(w - LIST_PADDING * 2.0, inner)
            .scroll(ScrollSpec::default())
            .on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| s.wheel(false, e, tx))
            .child(list),
    );
}

/// The hint where there are no results, and the status line at the panel's bottom.
pub(super) fn notes(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let (x, w) = (g.left + 1.0, g.width - 2.0);
    if let Some(hint) = &s.hint
        && s.rows.is_empty()
        && s.reply.is_none()
        && s.page.is_none()
    {
        out.push(el().absolute(x, g.list.0).size(w, 1.0).fill(p.border));
        out.push(
            row()
                .absolute(x, g.list.0 + 1.0)
                .size(w, ROW_HEIGHT + LIST_PADDING * 2.0 - 1.0)
                .px(16.0)
                .py(0.0)
                .items_center()
                .child(text(hint.clone()).font(BODY).color(p.muted).truncate()),
        );
    }
    if let Some(line) = &s.debug_line {
        out.push(text(line.clone()).font(TINY).color(p.muted).absolute(g.left + 14.0, g.top + 2.0));
    }
    if let Some((status, _)) = &s.status {
        out.push(
            row()
                .absolute(x, g.top + g.panel - 1.0 - STATUS_HEIGHT)
                .size(w, STATUS_HEIGHT)
                .px(16.0)
                .py(0.0)
                .items_center()
                .child(text(status.clone()).font(SMALL).color(p.muted).truncate()),
        );
    }
}

pub(super) fn markdown(k: &Kit, source: String, streaming: bool) -> El {
    Markdown::new(source)
        .selectable(true)
        .streaming(streaming)
        .on_link(|s: &mut State, url: &str| {
            let local = s
                .reply
                .as_ref()
                .and_then(|r| r.sources.as_ref())
                .into_iter()
                .flatten()
                .chain(s.card.as_ref().map(|c| c.passages.iter()).into_iter().flatten())
                .find(|p| p.url.replace(' ', "%20").replace(')', "%29") == url && !p.local.is_empty())
                .map(|p| p.local.clone());
            match local {
                Some(local) => s.show_page(local, s.text(), PageSource::Offline),
                None => launch::open_link(url),
            }
        })
        .build(k)
}

pub(super) fn dots() -> String {
    let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) / 400) % 3;
    ".".repeat(n as usize + 1)
}

pub(super) fn footer(words: String, p: &Palette) -> El {
    row()
        .w_full()
        .h(STATUS_HEIGHT)
        .px(16.0)
        .py(0.0)
        .items_center()
        .child(text(words).font(SMALL).color(p.muted).truncate())
}

/// The answer card: the passages found, and the answer from them as it's written.
pub(super) fn card(s: &State, p: &Palette, k: &Kit, height: f32) -> Option<El> {
    let card = s.card.as_ref()?;
    let mut out = col().key("card").w_full().h(height).padding(LIST_PADDING);
    if !card.passages.is_empty() {
        let mut list = col().w_full();
        for (n, passage) in card.passages.iter().enumerate() {
            let snippet: String = passage.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let (url, local) = (passage.url.clone(), passage.local.clone());
            let web = url.clone();
            list = list.child(
                col()
                    .key(format!("source/{n}"))
                    .w_full()
                    .px(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .child(
                        row()
                            .gap(8.0)
                            .child(text(passage.title.clone()).font(SMALL).color(p.text).truncate().grow(1.0))
                            .child(text(passage.book.clone()).font(TINY).color(p.muted)),
                    )
                    .child(text(snippet).font(TINY).color(p.muted).truncate())
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                        if local.is_empty() {
                            s.open_url(url.clone(), tx);
                        } else {
                            s.show_page(local.clone(), s.text(), PageSource::Offline);
                        }
                    })
                    .on_secondary_press(move |s: &mut State, _: PointerPress, tx: &mut Tx| s.open_url(web.clone(), tx)),
            );
        }
        out = out.child(col().w_full().h(CARD_SOURCES_HEIGHT).scroll(ScrollSpec::default()).child(list));
    }
    if card.phase == CardPhase::Waiting || !card.text.is_empty() {
        let body = if card.text.is_empty() {
            text(dots()).font(BODY).color(p.muted)
        } else {
            markdown(k, oryx_win::kiwix::link_citations(&card.text, &card.passages), card.phase.done_at().is_none())
        };
        out = out.child(col().w_full().grow(1.0).scroll(ScrollSpec { stick_bottom: true }).px(8.0).py(4.0).child(body));
    }
    let words = if card.passages.is_empty() {
        "From the model's own knowledge, unchecked  ·  Ctrl+Return opens the answer page"
    } else {
        "From your offline sources  ·  Ctrl+Return opens the answer page"
    };
    Some(out.child(footer(words.into(), p)))
}

/// The answer from an Ask item, as it's written, with where it's from.
pub(super) fn reply(s: &State, p: &Palette, k: &Kit, height: f32) -> Option<El> {
    let reply = s.reply.as_ref()?;
    let error = reply.error.as_ref().map(|error| text(error.clone()).font(BODY).color(p.danger).wrap());
    let body = if reply.text.is_empty() {
        error.unwrap_or_else(|| text(reply.waiting.clone().unwrap_or_else(dots)).font(BODY).color(p.muted))
    } else {
        let passages = reply.sources.as_deref().unwrap_or_default();
        let mut source = oryx_win::kiwix::link_citations(&reply.text, passages);
        if reply.done && !passages.is_empty() {
            let cited = oryx_win::kiwix::citations(&reply.text);
            let shown: Vec<usize> = if cited.iter().any(|&n| n <= passages.len()) {
                cited.into_iter().filter(|&n| n >= 1 && n <= passages.len()).collect()
            } else {
                (1..=passages.len()).collect()
            };
            source.push_str("\n\n---\n");
            for n in shown {
                let passage = &passages[n - 1];
                let url = passage.url.replace(' ', "%20").replace(')', "%29");
                source.push_str(&format!("\n\\[{n}\\] [{}]({url}) · {}  ", passage.title, passage.book));
            }
        }
        // An answer that broke off stays, with what went wrong under it.
        let said = markdown(k, source, !reply.done);
        match error {
            Some(error) => col().w_full().gap(8.0).child(said).child(error),
            None => said,
        }
    };
    let mut words = Vec::new();
    if let Some(model) = &reply.model {
        words.push(model.clone());
    }
    words.push(match reply.sources.as_deref() {
        Some([]) => "Not in your sources: from the model's own knowledge, unchecked".to_string(),
        Some(_) => "From your offline sources".to_string(),
        None => "From the model's own knowledge, unchecked".to_string(),
    });
    if reply.done && reply.error.is_none() {
        words.push("Return copies".into());
        words.push("Ctrl+Return opens the answer page".into());
    }
    words.push("Esc closes".into());
    Some(
        col()
            .key("reply")
            .w_full()
            .h(height)
            .child(col().w_full().grow(1.0).scroll(ScrollSpec { stick_bottom: true }).px(16.0).py(12.0).child(body))
            .child(el().w_full().h(1.0).fill(p.border))
            .child(footer(words.join("  ·  "), p)),
    )
}

/// The answer panel under the main one, one shape with it, and its handle under it.
pub(super) fn answer_panel(s: &State, p: &Palette, k: &Kit, out: &mut Vec<El>) {
    let g = &s.geo;
    if g.answer <= 0.0 || g.popup <= 0.0 {
        return;
    }
    let from = g.top + g.panel;
    let bounds = (g.left, from, g.width, g.popup);
    // The launcher draws over the page view's window, so its panel stays see-through there.
    let fill = if s.page.is_some() { CLEAR } else { p.background };
    out.extend(chrome::panel(&s.pics, bounds, &g.shape, fill, Some(p.border), g.scale));
    let inner = (g.left + 1.0, from, g.width - 2.0, (g.popup - 1.0).max(0.0));
    let content = if s.page.is_some() {
        None
    } else if s.reply.is_some() {
        reply(s, p, k, inner.3)
    } else {
        card(s, p, k, inner.3)
    };
    if let Some(content) = content {
        out.push(el().absolute(inner.0, inner.1).size(inner.2, inner.3).clip_rounded(0.0).child(content));
    }
    let config = &s.store.config;
    out.extend(chrome::shade(
        &s.pics,
        bounds,
        &g.shape,
        (config.edge_shadow(), config.edge_shadow_depth()),
        BLACK,
        g.scale,
    ));
    out.extend(chrome::panel(&s.pics, bounds, &g.shape, CLEAR, Some(p.border), g.scale));
    // Dragging the handle under it sets its height; a double click fits it to the text again.
    let top = from + g.popup;
    let middle = g.left + g.width / 2.0;
    let lit = s.over == Some(Over::Answer) || matches!(s.grip, Some(Grip::Answer { .. }));
    if config.handle_plates() {
        let h = reveal::MARGIN_TOP - reveal::handle_gap();
        let plate_top = top + HANDLE_HEIGHT - h;
        out.extend(plate(s, p, (middle - PLATE_WIDTH / 2.0, plate_top), [0.0, 0.0, f32::MAX, f32::MAX]));
        out.push(bar(middle - 24.0, plate_top + (h - 4.0) / 2.0, lit, p));
    } else {
        out.push(bar(middle - 24.0, top + (HANDLE_HEIGHT - 4.0) / 2.0, lit, p));
    }
    let grip = el()
        .key("answer-handle")
        .absolute(g.left, top)
        .size(g.width, HANDLE_HEIGHT)
        .cursor(Cursor::ResizeNs)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_answer(d, tx));
    out.push(hover(grip, Over::Answer));
}

/// A side button: the esc button closes as Esc does, the open button opens the page in the
/// browser or the answer in the answer window.
pub(super) fn side_button(s: &State, p: &Palette, side: &Side, button: SideButton, out: &mut Vec<El>) {
    let over = match button {
        SideButton::Esc => Over::Esc,
        SideButton::Open => Over::Open,
    };
    let fill = if s.over == Some(over) { p.secondary_hover } else { p.background };
    let g = &s.geo;
    out.extend(chrome::panel(
        &s.pics,
        (side.left, side.top, side.width, side.height),
        &side.outline,
        fill,
        Some(p.border),
        g.scale,
    ));
    let span = (side.round * 2.0).max(END_LABEL_MIN);
    let x = match button {
        SideButton::Esc => side.left,
        SideButton::Open => side.left + side.width - span,
    };
    let (glyph, tip) = match (button, s.page.is_some()) {
        (SideButton::Esc, _) => (&LOG_OUT, "Close (Esc)"),
        (SideButton::Open, true) => (&EXTERNAL_LINK, "Open in the browser"),
        (SideButton::Open, false) => (&MAXIMIZE, "Open in the answer window"),
    };
    out.push(el().absolute(x, side.top).size(span, side.height).center().child(icon(glyph, 14.0).color(p.muted)));
    let button = el()
        .key(match button {
            SideButton::Esc => "esc-button",
            SideButton::Open => "open-button",
        })
        .absolute(side.left, side.top)
        .size(side.width, side.height)
        .cursor(Cursor::Pointer)
        .help(tip)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            match (button, s.page.is_some()) {
                (SideButton::Esc, _) => s.dismiss(tx),
                (SideButton::Open, true) => s.submit(tx),
                (SideButton::Open, false) => s.open_answers_now(tx),
            }
        });
    out.push(hover(button, over));
}

/// The grips: along the sides, on the split, and the corners' bars and grips.
pub(super) fn grips(s: &State, p: &Palette, out: &mut Vec<El>) {
    let g = &s.geo;
    let height = g.height();
    for side in [-1.0f32, 1.0] {
        let x = if side < 0.0 { g.left - SIDE_GRIP / 2.0 } else { g.left + g.width - SIDE_GRIP / 2.0 };
        out.push(
            el().key(if side < 0.0 { "side-left" } else { "side-right" })
                .absolute(x, g.top)
                .size(SIDE_GRIP, height)
                .cursor(Cursor::ResizeEw)
                .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_side(side, d, tx)),
        );
    }
    if g.split && g.popup > 0.0 {
        let middle = (g.left + g.width / 2.0, g.top + g.panel - SPLIT_ROOM / 2.0);
        let lit = s.over == Some(Over::Split) || matches!(s.grip, Some(Grip::Split { .. }));
        out.push(bar(middle.0 - 24.0, middle.1 - 2.0, lit, p));
        let grip = el()
            .key("split-handle")
            .absolute(middle.0 - SPLIT_GRIP_WIDTH / 2.0, middle.1 - SPLIT_GRIP_HEIGHT / 2.0)
            .size(SPLIT_GRIP_WIDTH, SPLIT_GRIP_HEIGHT)
            .cursor(Cursor::ResizeNs)
            .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_split(d, tx));
        out.push(hover(grip, Over::Split));
    }
    let lines: Vec<(Vec<Point>, Color)> = g
        .marks
        .iter()
        .enumerate()
        .filter(|(_, mark)| mark.len() >= 2)
        .map(|(corner, mark)| {
            let on = s.rounding.is_some() || s.over == Some(Over::Corner(corner));
            (mark.clone(), if on { p.muted } else { p.border })
        })
        .collect();
    out.extend(chrome::lines(&s.pics, &lines, CORNER_MARK_WIDTH, g.scale));
    for (n, &(at, corner)) in g.grips.iter().enumerate() {
        let inward = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][corner];
        let grip = el()
            .key(format!("corner/{n}"))
            .absolute(at.0 - CORNER_GRIP / 2.0, at.1 - CORNER_GRIP / 2.0)
            .size(CORNER_GRIP, CORNER_GRIP)
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| s.drag_corner(inward, d, tx));
        out.push(hover(grip, Over::Corner(corner)));
    }
}
