//! What lies on the liquid, for the engine's Shallows: the zone the engine makes of the letters
//! typed in the input and the chosen tab's icon and label, laid on the liquid's picture.

/// The engine's zone (`engine::host::Host::zone`): `w` × `h` pixels of 0..255, on the frame's box
/// from its top left, as the text was drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shoal {
    pub picture: Option<(u32, u32, std::sync::Arc<Vec<u8>>)>,
}

impl Shoal {
    /// The cover (0 to 1) at each pixel of a picture `width` × `height` pixels whose box's top
    /// left is at (`left`, `top`) pixels. Rows downward.
    pub fn pixels(&self, width: u32, height: u32, (left, top): (f32, f32)) -> Vec<f32> {
        let (w, h) = (width as usize, height as usize);
        let mut out = vec![0f32; w * h];
        if let Some((zw, zh, zone)) = &self.picture {
            placed(&mut out, (w, h), (*zw as usize, *zh as usize, zone), (left, top));
        }
        out
    }
}

/// The `zone` picture (`zw` × `zh`, 0..255) laid on `out` (`w` × `h`, 0..1) with its top left at
/// (`left`, `top`) pixels, read between its pixels where it falls between them.
fn placed(out: &mut [f32], (w, h): (usize, usize), (zw, zh, zone): (usize, usize, &[u8]), (left, top): (f32, f32)) {
    if zw == 0 || zh == 0 || zone.len() < zw * zh {
        return;
    }
    let at = |i: isize, j: isize| -> f32 {
        if i < 0 || j < 0 || i >= zw as isize || j >= zh as isize {
            0.0
        } else {
            f32::from(zone[j as usize * zw + i as usize]) / 255.0
        }
    };
    let (x0, y0) = ((left.floor().max(0.0) as usize).min(w), (top.floor().max(0.0) as usize).min(h));
    let (x1, y1) = (
        ((left + zw as f32).ceil().max(0.0) as usize + 1).min(w),
        ((top + zh as f32).ceil().max(0.0) as usize + 1).min(h),
    );
    for y in y0..y1 {
        let fy = y as f32 - top;
        let (j, ty) = (fy.floor() as isize, fy - fy.floor());
        for x in x0..x1 {
            let fx = x as f32 - left;
            let (i, tx) = (fx.floor() as isize, fx - fx.floor());
            let top_row = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
            let low_row = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
            out[y * w + x] = top_row + (low_row - top_row) * ty;
        }
    }
}

thread_local! {
    /// The last pixels made (each drawing thread its own), and what they were made for.
    static PIXELS: std::cell::RefCell<Option<(PixelKey, std::sync::Arc<Vec<f32>>)>> = const { std::cell::RefCell::new(None) };
}

type PixelKey = (usize, u32, u32, u32, u32);

/// [`Shoal::pixels`], made again only when the shoal or the picture changed: the liquid is drawn
/// every frame, its zone changes only as the text or the tab does.
pub fn pixels(
    shoal: &std::sync::Arc<Shoal>,
    width: u32,
    height: u32,
    at: (f32, f32),
) -> std::sync::Arc<Vec<f32>> {
    let key = (std::sync::Arc::as_ptr(shoal) as usize, width, height, at.0.to_bits(), at.1.to_bits());
    PIXELS.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((k, made)) = last.as_ref()
            && *k == key
        {
            return made.clone();
        }
        let made = std::sync::Arc::new(shoal.pixels(width, height, at));
        *last = Some((key, made.clone()));
        made
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_zone_lies_on_the_picture_where_the_text_was_drawn() {
        // The engine's zone (its text map's alpha) is laid on the liquid's picture from the
        // frame's box's top left, a pixel for a pixel: the look's edge sits on the letters.
        let zone: Vec<u8> = (0..6 * 4).map(|k| if k % 6 >= 2 && k / 6 >= 1 { 255 } else { 0 }).collect();
        let s = Shoal { picture: Some((6, 4, std::sync::Arc::new(zone))) };
        let px = s.pixels(20, 10, (3.0, 2.0));
        let at = |x: usize, y: usize| px[y * 20 + x];
        assert_eq!(at(3, 2), 0.0, "the box's top left: the zone's first pixel");
        assert_eq!(at(5, 3), 1.0, "covered where the zone is");
        assert_eq!(at(8, 5), 1.0);
        assert_eq!(at(9, 5), 0.0, "and nothing past the box");
        assert_eq!(at(0, 0), 0.0);
        let half = s.pixels(20, 10, (3.5, 2.0));
        assert!((half[3 * 20 + 5] - 0.5).abs() < 1e-6, "between its pixels, read between them");
    }
}
