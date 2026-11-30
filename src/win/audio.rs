//! The goo's sound out of the speakers: a thread that plays the engine's synth
//! (`oryx_win::sound::Synth`) through WASAPI, as swipely's `LiveSynth` plays it through an
//! AudioTrack. Shared mode, event-driven, 32-bit float stereo at the synth's 48 kHz (Windows
//! converts it to the device's own format), 4 ms blocks into a buffer of about 16 ms. The stream
//! opens on the first sound and shuts after two seconds of quiet, so the card sleeps between.

use oryx_win::sound::{BLOCK, Cmd, RATE, Synth};
use std::sync::mpsc::{Sender, channel};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// The buffer Windows keeps for us, in 100 ns units: 16 ms.
const BUFFER_HNS: i64 = 160_000;
/// Quiet this many blocks (2 s) and the stream shuts.
const QUIET_BLOCKS: u32 = 500;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT: u16 = 3;

/// Starts the audio thread; the app sends it [`Cmd`]s through what this returns.
pub fn start() -> Sender<Cmd> {
    let (tx, rx) = channel();
    let spawned = std::thread::Builder::new().name("goo-sound".into()).spawn(move || {
        let mut synth = Synth::new(rx);
        // SAFETY: COM on this thread only, for the audio client.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            log::warn!("Goo sound: COM didn't start: {e}");
            return;
        }
        while synth.wait() {
            if let Err(e) = play(&mut synth) {
                log::warn!("Goo sound: {e}");
                // No sound card (or it went away): the notes are dropped, the next one tries again.
                synth.mixer.reset();
            }
        }
    });
    if let Err(e) = spawned {
        log::warn!("Goo sound: no thread: {e}");
    }
    tx
}

/// Opens the stream and plays until it has been quiet for [`QUIET_BLOCKS`].
fn play(synth: &mut Synth) -> windows::core::Result<()> {
    // SAFETY: plain WASAPI calls on COM objects this thread made; the buffer pointer is written
    // only within the frames GetBuffer gave.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: FLOAT,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER_HNS,
            0,
            &format,
            None,
        )?;
        let event = CreateEventW(None, false, false, None)?;
        let result = (|| {
            client.SetEventHandle(event)?;
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let mut pending: Vec<f32> = Vec::with_capacity(BLOCK * 4);
            let mut at = 0usize;
            let mut quiet = 0u32;
            let mut started = false;
            loop {
                let free = size - client.GetCurrentPadding()?;
                let mut left = free as usize;
                while left > 0 {
                    if at >= pending.len() {
                        if quiet >= QUIET_BLOCKS {
                            break;
                        }
                        let busy = synth.block();
                        quiet = if busy { 0 } else { quiet + 1 };
                        pending.clear();
                        pending.extend_from_slice(&synth.mixer.out[..BLOCK * 2]);
                        at = 0;
                    }
                    let n = left.min((pending.len() - at) / 2);
                    let data = render.GetBuffer(n as u32)? as *mut f32;
                    std::ptr::copy_nonoverlapping(pending.as_ptr().add(at), data, n * 2);
                    render.ReleaseBuffer(n as u32, 0)?;
                    at += n * 2;
                    left -= n;
                }
                if !started {
                    client.Start()?;
                    started = true;
                }
                if quiet >= QUIET_BLOCKS && at >= pending.len() {
                    // Let what's queued play out before shutting.
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    client.Stop()?;
                    return Ok(());
                }
                if WaitForSingleObject(event, 200) != WAIT_OBJECT_0 {
                    // The device stopped asking (unplugged, or the system took it): start again later.
                    client.Stop()?;
                    return Ok(());
                }
            }
        })();
        let _ = CloseHandle(event);
        result
    }
}
