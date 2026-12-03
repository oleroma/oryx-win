//! How the launcher looks: the panel with the deck above the input and the popup below it, as
//! the GPUI Oryx lays them out. Where the deck's pills and the input's well go is worked out in
//! `State::lay_out` (each frame), so the goo's tab knows where the chosen pill is; the view
//! draws from that.

use rune::{
    Color, Cx, El, KeyEvent, PointerPress, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, row, text, text_input,
};
use rune_kit::Kit;
use rune_kit::markdown::Markdown;

use oryx_win::sys::{handoff, launch};

use crate::launcher::{
    DECK_PADDING, ICON, INPUT_HEIGHT, LIST_PADDING, MARGIN, MOST_ROWS, PILL_GAP, PILL_LABEL_MAX, PILL_LABEL_SIZE, Pill,
    ROW_HEIGHT, Row, SEARCH_LABEL, STATUS_HEIGHT, State, WELL_INSET,
};

/// The launcher's colours, from Settings → Look's theme (or Windows' when it follows Windows).
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub panel: Color,
    pub well: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub pill: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub danger: Color,
}

impl Palette {
    pub fn of(s: &State) -> Palette {
        let dark = match s.store.config.theme() {
            "light" => false,
            "dark" => true,
            _ => s.system_dark,
        };
        Palette::new(dark)
    }

    pub fn new(dark: bool) -> Palette {
        let k = Kit::neutral(dark);
        let c = &k.c;
        Palette {
            dark,
            panel: c.bg_base,
            well: c.bg_base,
            border: c.border_muted,
            text: c.text_base,
            muted: c.text_muted,
            faint: c.text_faint,
            pill: c.layer_02,
            accent: if dark { rgb(0.18, 0.42, 0.85) } else { rgb(0.22, 0.48, 0.95) },
            accent_text: Color::WHITE,
            danger: if dark { rgb(1.0, 0.45, 0.42) } else { rgb(0.78, 0.12, 0.1) },
        }
    }
}

const fn rgb(r: f32, g: f32, b: f32) -> Color {
    Color { r, g, b, a: 1.0 }
}

const INPUT: TextStyle = TextStyle::new(crate::words::SIZE, 500.0);
const ROW_TEXT: TextStyle = TextStyle::new(14.0, 400.0);
const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
const PILL_TEXT: TextStyle = TextStyle::new(PILL_LABEL_SIZE, 500.0);
const CARD_SOURCES_HEIGHT: f32 = 132.0;
const REPLY_HEIGHT: f32 = 320.0;
const CARD_TEXT_HEIGHT: f32 = 160.0;

impl State {
    /// How tall the deck is: its rows of pills with room round them; none with no deck.
    pub fn deck_height(&self) -> f32 {
        let rows = self.deck_rows().len();
        if self.deck.items.is_empty() {
            return 0.0;
        }
        rows as f32 * self.look.cell_height() + DECK_PADDING
    }

    /// Lays the deck out (the chosen pill's row last, next to the input; a row too long slid so
    /// the chosen pill shows), and hands the goo where the well and the tab go.
    pub fn lay_out(&mut self) {
        let look = self.look;
        let width = self.panel_width;
        let deck = !self.deck.items.is_empty();
        let mut rows = self.deck_rows();
        if !deck {
            rows.clear();
        }
        if let Some(at) = rows.iter().position(|row| row.iter().any(|&i| self.is_chosen(i))) {
            let chosen = rows.remove(at);
            rows.push(chosen);
        }
        let room = width - 2.0 * DECK_PADDING;
        let mut pills = Vec::new();
        let mut tab = None;
        for (r, items) in rows.iter().enumerate() {
            let top = DECK_PADDING + r as f32 * look.cell_height() + PILL_GAP / 2.0;
            let mut x = PILL_GAP / 2.0;
            let mut placed = Vec::new();
            let mut chosen = None;
            for &index in items {
                let w = look.pill_width(&self.pill_label(index));
                if self.is_chosen(index) {
                    chosen = Some((x, x + w));
                }
                placed.push((index, x, x + w));
                x += w + PILL_GAP;
            }
            let length = x - PILL_GAP / 2.0;
            let view = self.deck_slide(r, chosen, length, room);
            for (index, l, rr) in placed {
                let (left, right) = (DECK_PADDING + l - view, DECK_PADDING + rr - view);
                pills.push(Pill { index, left, right, top, row: r });
                if self.is_chosen(index) {
                    tab = Some((left, right, top));
                }
            }
        }
        self.pills = pills;
        let deck_h = self.deck_height();
        let top = if deck { deck_h } else { WELL_INSET };
        let well = [WELL_INSET, top, width - WELL_INSET, deck_h + INPUT_HEIGHT - WELL_INSET];
        let palette = Palette::of(self);
        self.publish(well, tab, &palette);
    }

    pub fn pill_label(&self, index: usize) -> String {
        match self.deck.items.get(index) {
            Some(item) => oryx_win::sys::ai::chip_label(item, &self.store.config),
            None => SEARCH_LABEL.to_string(),
        }
    }

    /// A deck item's picture: its app's icon, or its site's.
    fn pill_icon(&self, index: usize) -> Option<&rune::Pixels> {
        let item = self.deck.items.get(index)?;
        if let Some(icon) = oryx_win::deck::icon_app(item).and_then(|app| self.icons.get(app)) {
            return Some(icon);
        }
        let host = oryx_win::deck::site_host(item)
            .or_else(|| oryx_win::sys::ai::ask_badge(item, &self.store.config).map(|(h, _)| h.to_string()))?;
        self.site_icons.get(&host)
    }
}

/// A round tile with a letter or sign, for what has no picture.
fn glyph(sign: String, size: f32, round: f32, p: &Palette) -> El {
    el().size(size, size)
        .radius(round)
        .fill(p.pill)
        .center()
        .child(text(sign).font(TextStyle::new(size * 0.5, 600.0)).color(p.muted))
}

fn picture(pixels: &rune::Pixels, size: f32) -> El {
    el().size(size, size).pixels_fit(pixels, SurfaceFit::Fit)
}

fn deck(s: &State, p: &Palette) -> Vec<El> {
    let look = s.look;
    let mut out = Vec::new();
    for pill in &s.pills {
        let index = pill.index;
        let chosen = s.is_chosen(index);
        let inner = look.room - PILL_GAP / 2.0;
        let icon = if index == s.search_index() {
            glyph("O".into(), look.tile, look.tile_round(), p)
        } else {
            match s.pill_icon(index) {
                Some(pixels) => picture(pixels, look.tile),
                None => {
                    let label = s.pill_label(index);
                    let sign =
                        s.deck.items.get(index).map(oryx_win::deck::glyph).filter(|g| !g.is_empty()).unwrap_or_else(
                            || label.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(),
                        );
                    glyph(sign, look.tile, look.tile_round(), p)
                }
            }
        };
        let mut body = row().h(look.pill_height()).px(inner).py(0.0).gap(inner.max(6.0)).items_center().child(icon);
        if look.labels {
            body = body.child(
                text(s.pill_label(index))
                    .font(PILL_TEXT)
                    .color(if chosen { p.text } else { p.muted })
                    .truncate()
                    .max_w(PILL_LABEL_MAX),
            );
        }
        let mut pill_el = el()
            .key(format!("pill/{index}"))
            .absolute(pill.left, pill.top)
            .size(pill.right - pill.left, look.pill_height())
            .radius(look.pill_round())
            .child(body)
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                if index == s.search_index() {
                    s.click_search();
                } else {
                    s.click_item(index, tx);
                }
            });
        if !chosen {
            pill_el = pill_el.fill(p.pill).opacity(0.85);
        }
        out.push(pill_el);
    }
    out
}

fn input(s: &State, p: &Palette, deck_h: f32) -> El {
    let well_w = s.panel_width - 2.0 * WELL_INSET;
    let line = 28.0;
    let field = text_input(&s.query, INPUT.lh(line))
        .key("query")
        .label("Search")
        .single_line()
        .w(well_w - 2.0 * crate::words::PAD)
        .color(p.text)
        .placeholder(s.placeholder(), p.faint)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _| s.typed())
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| s.key(ev, tx));
    let mut parts = vec![field.absolute(WELL_INSET + crate::words::PAD, deck_h + (INPUT_HEIGHT - line) / 2.0)];
    if let Some(answer) = &s.answer {
        let typed = crate::words::text_width(&s.query.text, crate::words::SIZE);
        let x = WELL_INSET + crate::words::PAD + typed + 4.0;
        let label = format!(" = {answer}");
        let room = s.panel_width - WELL_INSET - crate::words::PAD - x;
        let width = crate::words::text_width(&label, crate::words::SIZE);
        let x = if width <= room { x } else { s.panel_width - WELL_INSET - crate::words::PAD - width };
        parts.push(text(label).font(INPUT.lh(line)).color(p.muted).absolute(x, deck_h + (INPUT_HEIGHT - line) / 2.0));
    }
    parts.into_iter().fold(el(), |e, c| e.child(c))
}

fn result_rows(s: &State, p: &Palette) -> Option<El> {
    if s.rows.is_empty() {
        return None;
    }
    let pins = s.store.config.pins();
    let query = s.text();
    let on = s.highlighted();
    let mut list = col().w_full().gap(0.0);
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
            Some(pixels) => picture(pixels, ICON),
            None => glyph(sign, ICON, 6.0, p),
        };
        let mut line = row()
            .key(format!("row/{n}"))
            .w_full()
            .h(ROW_HEIGHT)
            .px(12.0)
            .py(0.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .child(icon)
            .child(text(label).font(ROW_TEXT).color(fg).truncate().grow(1.0));
        if matches!(kind, Row::Meaning(_)) {
            line = line.child(text("by meaning").font(SMALL).color(fg).opacity(0.6));
        }
        if pinned {
            line = line.child(text("📌").font(SMALL).opacity(0.7));
        }
        if lit {
            line = line.fill(p.accent);
        }
        let line = line
            .on_press_tx(move |s: &mut State, tx: &mut Tx| s.open_row(n, tx))
            .on_secondary_press(move |s: &mut State, _: PointerPress, _: &mut Tx| s.toggle_pin_row(n));
        list = list.child(line);
    }
    let most = MOST_ROWS as f32 * ROW_HEIGHT;
    Some(
        col()
            .key("rows")
            .w_full()
            .padding(LIST_PADDING)
            .child(col().w_full().max_h(most).scroll(ScrollSpec::default()).child(list)),
    )
}

fn footer(words: String, p: &Palette) -> El {
    row()
        .w_full()
        .h(STATUS_HEIGHT)
        .px(12.0)
        .py(0.0)
        .items_center()
        .child(text(words).font(SMALL).color(p.muted).truncate())
}

fn markdown(k: &Kit, source: String, streaming: bool) -> El {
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
                Some(local) => s.show_page(local, s.text(), true),
                None => launch::open(url),
            }
        })
        .build(k)
}

fn card(s: &State, p: &Palette, k: &Kit) -> Option<El> {
    if !s.card_shows() {
        return None;
    }
    let card = s.card.as_ref()?;
    let mut out = col().key("card").w_full().padding(LIST_PADDING);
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
                            .child(text(passage.title.clone()).font(ROW_TEXT).color(p.text).truncate().grow(1.0))
                            .child(text(passage.book.clone()).font(SMALL).color(p.muted)),
                    )
                    .child(text(snippet).font(SMALL).color(p.muted).truncate())
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                        if local.is_empty() {
                            s.open_url(url.clone(), tx);
                        } else {
                            s.show_page(local.clone(), s.text(), true);
                        }
                    })
                    .on_secondary_press(move |s: &mut State, _: PointerPress, tx: &mut Tx| s.open_url(web.clone(), tx)),
            );
        }
        out = out.child(col().w_full().max_h(CARD_SOURCES_HEIGHT).scroll(ScrollSpec::default()).child(list));
    }
    if card.busy || card.answering || !card.text.is_empty() {
        let body = if card.text.is_empty() {
            text(dots()).font(ROW_TEXT).color(p.muted)
        } else {
            markdown(k, oryx_win::kiwix::link_citations(&card.text, &card.passages), card.done_at.is_none())
        };
        out = out.child(
            col()
                .w_full()
                .max_h(CARD_TEXT_HEIGHT)
                .scroll(ScrollSpec { stick_bottom: true })
                .px(8.0)
                .py(4.0)
                .border(1.0, p.border)
                .child(body),
        );
    }
    let words = if card.passages.is_empty() {
        "From the model's own knowledge, unchecked  ·  Ctrl+Return opens the answer page"
    } else {
        "From your offline sources  ·  Ctrl+Return opens the answer page"
    };
    Some(out.child(footer(words.into(), p)))
}

fn dots() -> String {
    let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) / 400) % 3;
    ".".repeat(n as usize + 1)
}

fn reply(s: &State, p: &Palette, k: &Kit) -> Option<El> {
    let reply = s.reply.as_ref()?;
    let body = if let Some(error) = &reply.error {
        text(error.clone()).font(ROW_TEXT).color(p.danger).wrap()
    } else if reply.text.is_empty() {
        text(reply.waiting.clone().unwrap_or_else(dots)).font(ROW_TEXT).color(p.muted)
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
        markdown(k, source, !reply.done)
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
            .child(
                col()
                    .w_full()
                    .max_h(REPLY_HEIGHT)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .px(16.0)
                    .py(12.0)
                    .child(body),
            )
            .child(el().w_full().h(1.0).fill(p.border))
            .child(footer(words.join("  ·  "), p)),
    )
}

/// The page view's place: an empty panel the WebView2 page is laid over.
fn page_room(s: &State) -> Option<El> {
    s.page.as_ref()?;
    let height = (s.store.config.answer_height() as f32).max(240.0);
    Some(el().key("page").w_full().h(height).on_layout(|s: &mut State, rect: [f32; 4]| s.place_page(rect)))
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = Palette::of(s);
    let k = Kit::neutral(p.dark);
    let _ = cx;
    let width = s.panel_width;
    let deck_h = s.deck_height();
    let radius = s.store.config.panel_radius();
    let top_h = deck_h + INPUT_HEIGHT;
    let mut panel = col()
        .key("panel")
        .w(width)
        .fill(p.panel)
        .radius(radius)
        .border(1.0, p.border)
        .clip_rounded(radius)
        // The goo: the input's well and the tab up to the chosen pill, drawn by the graphics card.
        .child(el().key("goo").effect(crate::gfx::SLOT).absolute(0.0, 0.0).size(width, top_h));
    for pill in deck(s, &p) {
        panel = panel.child(pill);
    }
    panel = panel.child(input(s, &p, deck_h)).child(el().w_full().h(top_h));
    let popup: Vec<El> = [
        page_room(s),
        reply(s, &p, &k),
        if s.page.is_none() && s.reply.is_none() { result_rows(s, &p) } else { None },
        if s.page.is_none() { card(s, &p, &k) } else { None },
    ]
    .into_iter()
    .flatten()
    .collect();
    if !popup.is_empty() {
        panel = panel.child(el().w_full().h(1.0).fill(p.border));
    }
    for part in popup {
        panel = panel.child(part);
    }
    let note = s.status.as_ref().map(|(t, _)| t.clone()).or_else(|| s.hint.clone());
    if let Some(note) = note {
        panel = panel.child(footer(note, &p));
    }
    el().padding(MARGIN).child(panel)
}

impl State {
    /// Opens an address in the browser, and hides.
    pub fn open_url(&mut self, url: String, tx: &mut Tx) {
        handoff::run(handoff::Job::Open(url), windows::Win32::Foundation::HWND(self.hwnd as _));
        self.hide(tx);
    }
}
