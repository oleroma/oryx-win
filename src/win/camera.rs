//! The camera: opens the IR or the colour camera through Windows' frame readers and hands out the
//! newest frame. It's shared read-only, so Windows Hello and video calls keep working beside it.
//! Presence uses it now; hand tracking can take frames from the same reader later.

use anyhow::{Context, bail};
use windows::Graphics::Imaging::SoftwareBitmap;
use windows::Media::Capture::Frames::{
    MediaFrameReader, MediaFrameReaderAcquisitionMode, MediaFrameReaderStartStatus, MediaFrameSourceGroup,
    MediaFrameSourceInfo, MediaFrameSourceKind,
};
use windows::Media::Capture::{
    MediaCapture, MediaCaptureInitializationSettings, MediaCaptureMemoryPreference, MediaCaptureSharingMode,
    MediaStreamType, StreamingCaptureMode,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The Windows Hello camera: greyscale, lit by its own IR light, so it sees in the dark.
    Infrared,
    Color,
}

impl Kind {
    pub fn parse(text: &str) -> Kind {
        if text == "color" { Kind::Color } else { Kind::Infrared }
    }

    fn source_kind(self) -> MediaFrameSourceKind {
        match self {
            Kind::Infrared => MediaFrameSourceKind::Infrared,
            Kind::Color => MediaFrameSourceKind::Color,
        }
    }
}

pub struct Camera {
    capture: MediaCapture,
    reader: MediaFrameReader,
    pub name: String,
    pub kind: Kind,
}

/// The camera group with a source of this kind, and that source. A group with fewer sources
/// wins: the IR camera on its own rather than a group that pairs it with the colour one.
fn find(kind: Kind) -> anyhow::Result<(MediaFrameSourceGroup, MediaFrameSourceInfo)> {
    let groups = MediaFrameSourceGroup::FindAllAsync()?.join()?;
    let mut best: Option<(u32, MediaFrameSourceGroup, MediaFrameSourceInfo)> = None;
    for g in 0..groups.Size()? {
        let group = groups.GetAt(g)?;
        let infos = group.SourceInfos()?;
        let count = infos.Size()?;
        for i in 0..count {
            let info = infos.GetAt(i)?;
            let video = matches!(info.MediaStreamType()?, MediaStreamType::VideoRecord | MediaStreamType::VideoPreview);
            if video && info.SourceKind()? == kind.source_kind() && best.as_ref().is_none_or(|(n, ..)| count < *n) {
                best = Some((count, group.clone(), info));
                break;
            }
        }
    }
    best.map(|(_, group, info)| (group, info)).with_context(|| match kind {
        Kind::Infrared => "no IR camera",
        Kind::Color => "no camera",
    })
}

impl Camera {
    /// Opens the camera of this kind and starts reading frames. Call on an MTA thread: it waits
    /// for Windows.
    pub fn open(kind: Kind) -> anyhow::Result<Camera> {
        let (group, info) = find(kind)?;
        let name = group.DisplayName()?.to_string();
        let settings = MediaCaptureInitializationSettings::new()?;
        settings.SetSourceGroup(&group)?;
        settings.SetSharingMode(MediaCaptureSharingMode::SharedReadOnly)?;
        settings.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
        settings.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
        let capture = MediaCapture::new()?;
        capture.InitializeWithSettingsAsync(&settings)?.join().with_context(|| format!("couldn't open {name}"))?;
        let source = capture.FrameSources()?.Lookup(&info.Id()?)?;
        let reader = capture.CreateFrameReaderAsync(&source)?.join()?;
        reader.SetAcquisitionMode(MediaFrameReaderAcquisitionMode::Realtime)?;
        let status = reader.StartAsync()?.join()?;
        if status != MediaFrameReaderStartStatus::Success {
            _ = capture.Close();
            bail!("{name} didn't start ({status:?})");
        }
        if let Ok(format) = source.CurrentFormat() {
            let video = format.VideoFormat()?;
            log::info!(
                "camera: {name} on, {} {}x{}",
                format.Subtype().map(|s| s.to_string()).unwrap_or_default(),
                video.Width()?,
                video.Height()?
            );
        }
        Ok(Camera { capture, reader, name, kind })
    }

    /// The newest frame, if one came since the camera opened.
    pub fn latest(&self) -> Option<SoftwareBitmap> {
        let frame = self.reader.TryAcquireLatestFrame().ok()?;
        let bitmap = frame.VideoMediaFrame().and_then(|v| v.SoftwareBitmap());
        // Gives the frame's buffer back to the reader; the bitmap keeps its own reference.
        _ = frame.Close();
        bitmap.ok()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        if let Ok(stop) = self.reader.StopAsync() {
            _ = stop.join();
        }
        _ = self.reader.Close();
        _ = self.capture.Close();
        log::info!("camera: {} off", self.name);
    }
}
