//! The icons Oryx's windows draw: GPUI Component's own set, plus a few of Oryx's.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

/// Oryx's extra icons, from Lucide (ISC license), as `icons/<name>.svg`.
const EXTRA: &[(&str, &[u8])] = &[
    ("icons/trash.svg", include_bytes!("../../assets/icons/trash.svg")),
    ("icons/log-out.svg", include_bytes!("../../assets/icons/log-out.svg")),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = EXTRA.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = gpui_kit_assets::Assets.list(path)?;
        names
            .extend(EXTRA.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| SharedString::from(*name)));
        Ok(names)
    }
}
