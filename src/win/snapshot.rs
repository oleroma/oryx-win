//! The snapshot build's `--snapshot <folder>`: draws the launcher's states into PNG files
//! without showing a window, so its look can be checked on the PC after a build. Each state is
//! drawn a few times, a moment apart, to show the animation. Every picture comes three ways:
//! as drawn (see-through), over a dark desktop and over a light one.

use super::launcher::{Launcher, Scene};
use super::store::Store;
use super::{assets, catalog, paths};
use gpui::{App, size};
use oryx_win::config::Config;
use std::path::PathBuf;
use std::time::Duration;

pub fn run(dir: PathBuf) {
    super::logger::init(&dir);
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("snapshot: {err}");
        return;
    }
    let config_path = paths::config_file();
    let config = Config::load(&config_path).config;
    let (cached_apps, cached_icons) = catalog::load_cached();
    gpui_platform::application().with_assets(assets::Assets).run(move |cx: &mut App| {
        gpui_component::init(cx);
        // Read only: the snapshot never saves the config.
        cx.set_global(Store::new(config, std::env::temp_dir().join("oryx-snapshot-config.json")));
        let (window, launcher) = match Launcher::open(cached_apps, cached_icons, cx) {
            Ok(opened) => opened,
            Err(err) => {
                log::error!("snapshot: no launcher window: {err:#}");
                cx.quit();
                return;
            }
        };
        cx.spawn(async move |cx| {
            let scenes = [Scene::Typed, Scene::Waiting, Scene::Writing, Scene::Ending, Scene::Reply];
            for scene in scenes {
                _ = window.update(cx, |_, window, cx| {
                    launcher.update(cx, |l, cx| l.stage(scene, window, cx));
                    let height = launcher.read(cx).desired_height();
                    let width = window.bounds().size.width;
                    window.resize(size(width, gpui::px(height)));
                });
                for frame in 0..4 {
                    cx.background_executor().timer(Duration::from_millis(if frame == 0 { 150 } else { 700 })).await;
                    let shot = window.update(cx, |_, window, cx| {
                        window.refresh();
                        _ = window.draw(cx);
                        window.render_to_image()
                    });
                    match shot {
                        Ok(Ok(image)) => save(&dir, &format!("{scene:?}-{frame}").to_lowercase(), image),
                        Ok(Err(err)) => log::error!("snapshot: {scene:?}: {err:#}"),
                        Err(err) => log::error!("snapshot: {scene:?}: {err:#}"),
                    }
                }
            }
            log::info!("snapshot: done, pictures in {}", dir.display());
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Saves a picture as drawn, and over a dark and a light desktop. The renderer's pixels are
/// premultiplied by their alpha.
fn save(dir: &std::path::Path, name: &str, image: image::RgbaImage) {
    let over = |desk: [f32; 3]| {
        let mut out = image::RgbaImage::new(image.width(), image.height());
        for (x, y, px) in image.enumerate_pixels() {
            // A gentle gradient, like a wallpaper, so the glow's spread is easy to see.
            let shade = 0.85 + 0.3 * (x as f32 / image.width() as f32) - 0.15 * (y as f32 / image.height() as f32);
            let a = px[3] as f32 / 255.0;
            let mix = |c: usize| (px[c] as f32 + desk[c] * shade * 255.0 * (1.0 - a)).clamp(0.0, 255.0) as u8;
            out.put_pixel(x, y, image::Rgba([mix(0), mix(1), mix(2), 255]));
        }
        out
    };
    let shots = [
        (format!("{name}-raw.png"), image.clone()),
        (format!("{name}-dark.png"), over([0.10, 0.12, 0.18])),
        (format!("{name}-light.png"), over([0.80, 0.82, 0.86])),
    ];
    for (file, picture) in shots {
        if let Err(err) = picture.save(dir.join(&file)) {
            log::error!("snapshot: saving {file}: {err}");
        }
    }
}
