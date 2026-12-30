use super::{hwnd, wide};
use crate::platform::{PlaybackView, playback_view::set_position};
use anyhow::{Context, Result, ensure};
use slint::ComponentHandle;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, RECT},
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, IntersectRect, RGN_DIFF, SetWindowRgn,
    },
    Media::MediaFoundation::{
        CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFMediaEngineClassFactory,
        IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
        MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ERROR,
        MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY, MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR,
        MF_MEDIA_ENGINE_PLAYBACK_HWND, MF_VERSION, MFCreateAttributes, MFSTARTUP_FULL, MFShutdown,
        MFStartup, MFVideoNormalizedRect,
    },
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        SystemServices::SS_OWNERDRAW,
    },
    UI::{
        Shell::UrlCreateFromPathW,
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GWL_STYLE, GetWindowLongPtrW, HWND_TOP, RemovePropW,
            SW_SHOWNA, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOREDRAW, SWP_NOSIZE,
            SWP_NOZORDER, SetPropW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
            WINDOW_STYLE, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DISABLED,
        },
    },
};
use windows::core::{BSTR, Interface, Owned, PCWSTR, PWSTR, implement, w};

#[derive(Default)]
struct Events {
    ready: AtomicBool,
    error: AtomicU64,
}

impl Events {
    fn ready(&self) -> Result<bool> {
        if let Some(code) = self.error.load(Ordering::Acquire).checked_sub(1) {
            ensure!(code != 0, "Windows could not play this clip.");
            anyhow::bail!("Windows could not play this clip (0x{code:08X})");
        }
        Ok(self.ready.load(Ordering::Acquire))
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<Events>);

#[allow(non_snake_case)]
impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, param2: u32) -> windows::core::Result<()> {
        let event = event as i32;
        if event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0
            || event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY.0
        {
            self.0.ready.store(true, Ordering::Release);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.0.error.store(u64::from(param2) + 1, Ordering::Release);
        } else if event == MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR.0 {
            // Neither parameter is defined. Store the generic error (zero HRESULT plus one).
            self.0.error.store(1, Ordering::Release);
        }
        Ok(())
    }
}

mod crop;
mod edge;
mod overlay;

struct Surface(HWND);

#[derive(Clone, Copy, PartialEq)]
struct OverlayCutout {
    bounds: RECT,
    diameter: i32,
}

impl Surface {
    fn set_cutouts(
        &self,
        width: i32,
        height: i32,
        cutouts: [Option<OverlayCutout>; 2],
    ) -> Result<()> {
        if cutouts.iter().all(Option::is_none) {
            ensure!(
                unsafe { SetWindowRgn(self.0, None, true) } != 0,
                "Restore the video window region"
            );
            return Ok(());
        }
        let video = unsafe { Owned::new(CreateRectRgn(0, 0, width, height)) };
        ensure!(!video.is_invalid(), "Create the video clipping region");
        for cutout in cutouts.into_iter().flatten() {
            let r = cutout.bounds;
            let overlay = unsafe {
                Owned::new(CreateRoundRectRgn(
                    r.left,
                    r.top,
                    // CreateRoundRectRgn trims a pixel from the right and bottom.
                    r.right + 1,
                    r.bottom + 1,
                    cutout.diameter,
                    cutout.diameter,
                ))
            };
            ensure!(!overlay.is_invalid(), "Create the control clipping region");
            ensure!(
                unsafe { CombineRgn(Some(*video), Some(*video), Some(*overlay), RGN_DIFF) }.0 != 0,
                "Subtract the controls from the video window"
            );
        }
        ensure!(
            unsafe { SetWindowRgn(self.0, Some(*video), true) } != 0,
            "Set the video window region"
        );
        // A successful SetWindowRgn transfers ownership to Windows.
        std::mem::forget(video);
        Ok(())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn overlay_cutout(
    [x, y, width, height]: [i32; 4],
    [left, top, overlay_width, overlay_height]: [f32; 4],
    scale: f32,
) -> Option<RECT> {
    let video = RECT {
        right: width,
        bottom: height,
        ..RECT::default()
    };
    let overlay = RECT {
        left: (left * scale).floor() as i32 - x,
        top: (top * scale).floor() as i32 - y,
        right: ((left + overlay_width) * scale).ceil() as i32 - x,
        bottom: ((top + overlay_height) * scale).ceil() as i32 - y,
    };
    let mut cutout = RECT::default();
    unsafe { IntersectRect(&mut cutout, &video, &overlay) }
        .as_bool()
        // GDI clips the subtraction to the video. Rounding the intersection here
        // would create extra corners where a straight overlay edge crosses the video.
        .then_some(overlay)
}

pub(crate) struct MediaFoundation;
pub(crate) type PlaybackRuntime = MediaFoundation;

impl MediaFoundation {
    fn start() -> Result<Self> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

pub(super) struct MediaPlayback {
    pub(super) engine: IMFMediaEngineEx,
    events: Arc<Events>,
}

impl MediaPlayback {
    pub(super) fn open(
        path: &Path,
        media: &mut Option<MediaFoundation>,
        window: Option<HWND>,
        muted: bool,
        volume: u8,
    ) -> Result<Self> {
        ensure!(path.is_file(), "The clip file is missing or inaccessible.");
        if media.is_none() {
            *media = Some(MediaFoundation::start().context("Start Windows Media Foundation")?);
        }
        let events = Arc::new(Events::default());
        let callback: IMFMediaEngineNotify = Notify(events.clone()).into();
        let path = wide(path.as_os_str());
        let mut url = vec![0u16; path.len() * 12 + 32];
        let mut len = url.len() as u32;
        unsafe {
            UrlCreateFromPathW(PCWSTR(path.as_ptr()), PWSTR(url.as_mut_ptr()), &mut len, 0)?;
            let mut attributes: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attributes, 2)?;
            let attributes = attributes.context("Create playback attributes")?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)?;
            if let Some(hwnd) = window {
                attributes.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, hwnd.0 as usize as u64)?;
            } else {
                use windows::Win32::{
                    Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    Media::MediaFoundation::MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                };
                attributes.SetUINT32(
                    &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
                )?;
            }
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = factory.CreateInstance(0, &attributes)?;
            let engine = engine.cast::<IMFMediaEngineEx>().inspect_err(|_| {
                let _ = engine.Shutdown();
            })?;
            let playback = Self { engine, events };
            playback.engine.SetMuted(muted)?;
            playback.engine.SetVolume(f64::from(volume) / 100.0)?;
            if window.is_none() {
                playback.engine.SetLoop(true)?;
            }
            playback.engine.SetAutoPlay(true)?;
            playback
                .engine
                .SetSource(&BSTR::from_wide(&url[..len as usize]))?;
            Ok(playback)
        }
    }

    pub(super) fn ready(&self) -> Result<bool> {
        self.events.ready()
    }
}

impl Drop for MediaPlayback {
    fn drop(&mut self) {
        let _ = unsafe { self.engine.Shutdown() };
    }
}

pub struct Player {
    playback: MediaPlayback,
    silent_edit: bool,
    start_progress: Option<f32>,
    surface: Surface,
    edges: [Option<Surface>; 2],
    bounds: [i32; 4],
    cutouts: [Option<OverlayCutout>; 2],
    aspect: Option<f64>,
    crop: MFVideoNormalizedRect,
    guides: Option<crop::Guides>,
    visible: bool,
    probe: Option<HWND>,
}

impl Player {
    pub fn open(
        ui: &impl ComponentHandle,
        path: &Path,
        media: &mut Option<MediaFoundation>,
        start_progress: Option<f32>,
        muted: bool,
        volume: u8,
    ) -> Result<Self> {
        let parent = hwnd(ui)?;
        let probe = (clipp_protocol::scope()? != "app").then_some(parent);
        unsafe {
            let parent_style = GetWindowLongPtrW(parent, GWL_STYLE);
            SetWindowLongPtrW(parent, GWL_STYLE, parent_style | WS_CLIPCHILDREN.0 as isize);
        }
        let surface = Surface(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("Static"),
                w!("Clip playback"),
                // Let the dashboard handle clicks on the picture while this child renders video.
                WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED | WINDOW_STYLE(SS_OWNERDRAW.0),
                0,
                0,
                1,
                1,
                Some(parent),
                None,
                None,
                None,
            )?
        });
        Ok(Self {
            silent_edit: false,
            playback: MediaPlayback::open(path, media, Some(surface.0), muted, volume)?,
            start_progress,
            edges: [None, None],
            surface,
            bounds: [0; 4],
            cutouts: [None, None],
            aspect: None,
            crop: MFVideoNormalizedRect::default(),
            guides: None,
            visible: false,
            probe,
        })
    }

    fn resize(&mut self, ui: &impl PlaybackView) -> Result<()> {
        let scale = ui.window().scale_factor();
        let [x, y, width, height] = ui.video_rect().map(|px| (px * scale).round() as i32);
        let frame = ui.editor().get_video_frame();
        let crop = MFVideoNormalizedRect {
            left: frame.x,
            top: frame.y,
            right: (frame.x + frame.width).min(1.),
            bottom: (frame.y + frame.height).min(1.),
        };
        let aspect = (frame.aspect > 0.)
            .then_some(f64::from(frame.aspect))
            .or(self.aspect);
        let bounds = if let Some(aspect) = aspect {
            let w = width
                .min((f64::from(height) * aspect).round() as i32)
                .max(1);
            let h = height
                .min((f64::from(width) / aspect).round() as i32)
                .max(1);
            [x + (width - w) / 2, y + (height - h) / 2, w, h]
        } else {
            [x, y, width, height]
        };
        let [x, y, width, height] = bounds;
        let previous = self.bounds;
        let moved = previous != bounds;
        if moved {
            unsafe {
                SetWindowPos(
                    self.surface.0,
                    Some(HWND_TOP),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            // Cover the vacated video margins before UpdateVideoStream can
            // block on the decoder. The child clips the overlapping area.
            if self.visible {
                super::backdrop::fill(hwnd(ui)?, previous, ui.theme().get_player());
            }
        }
        if moved || crop != self.crop {
            let rect = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            unsafe {
                self.playback
                    .engine
                    .UpdateVideoStream(Some(&crop), Some(&rect), None)?
            };
            self.crop = crop;
            self.bounds = bounds;
        }
        let cutouts = ui.overlays().map(|overlay| {
            if overlay.width <= 0. {
                return None;
            }
            overlay_cutout(
                bounds,
                [overlay.x, overlay.y, overlay.width, overlay.height],
                scale,
            )
            .map(|bounds| OverlayCutout {
                bounds,
                diameter: (2.0 * overlay.radius * scale).round() as i32,
            })
        });
        let region_changed =
            self.cutouts != cutouts || (moved && cutouts.iter().any(Option::is_some));
        if region_changed {
            let fullscreen = ui.playback().get_player_fullscreen();
            let mut openings = cutouts;
            for (index, cutout) in cutouts.into_iter().enumerate() {
                if moved || self.cutouts[index] != cutout {
                    // The compositor blends the rim around the binary GDI region.
                    self.edges[index] = cutout
                        .filter(|_| fullscreen || index == 1)
                        .and_then(|panel| edge::create(ui, panel, x, y).ok());
                }
                if self.edges[index].is_some() {
                    openings[index] = cutout.map(OverlayCutout::inset);
                }
            }
            self.surface.set_cutouts(width, height, openings)?;
            self.cutouts = cutouts;
        }
        self.update_guides(ui, moved, region_changed)?;
        if self.visible && (moved || region_changed) {
            repaint_exposed(ui, previous);
        }
        Ok(())
    }

    pub fn hide(&self, ui: &impl ComponentHandle) {
        if self.visible {
            unsafe {
                // Slint repaints the exposed area. An intervening system erase can flash white.
                let _ = SetWindowPos(
                    self.surface.0,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_HIDEWINDOW
                        | SWP_NOREDRAW
                        | SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE,
                );
            }
            repaint_exposed(ui, self.bounds);
        }
    }

    pub fn tick(&mut self, ui: &impl PlaybackView) -> Result<()> {
        if !self.playback.ready()? {
            return Ok(());
        }
        let store = ui.playback();
        if !self.visible {
            ensure!(
                unsafe { self.playback.engine.HasVideo().as_bool() },
                "Windows could not decode a video stream in this clip."
            );
            let (mut width, mut height) = (0, 0);
            let _ = unsafe {
                self.playback
                    .engine
                    .GetVideoAspectRatio(Some(&mut width), Some(&mut height))
            };
            if width > 0 && height > 0 {
                self.aspect = Some(f64::from(width) / f64::from(height));
            }
            if let Some(progress) = self.start_progress.take().filter(|p| *p > 0.) {
                self.seek(progress)?;
            }
            // Keep the preview frame visible until the initial seek has settled.
            if unsafe { self.playback.engine.IsSeeking().as_bool() } {
                return Ok(());
            }
            self.resize(ui)?;
            self.visible = true;
            unsafe {
                let _ = ShowWindow(self.surface.0, SW_SHOWNA);
            }
            store.set_playback_has_audio(unsafe { self.playback.engine.HasAudio().as_bool() });
            store.set_playback_ready(true);
        } else {
            self.resize(ui)?;
        }
        let duration = unsafe { self.playback.engine.GetDuration() };
        let position = unsafe { self.playback.engine.GetCurrentTime() };
        set_position(&store, position, duration);
        if position.is_finite()
            && position > 0.0
            && let Some(hwnd) = self.probe
        {
            let milliseconds = (position * 1000.0) as usize;
            let _ = unsafe {
                SetPropW(
                    hwnd,
                    w!("ClippRS.PlaybackMilliseconds"),
                    Some(HANDLE(milliseconds as *mut _)),
                )
            };
        }
        store.set_playing(self.playing());
        Ok(())
    }

    pub fn cycle_speed(&self) -> Result<f32> {
        let engine = &self.playback.engine;
        let rate = match unsafe { engine.GetPlaybackRate() } {
            1.0 => 0.75,
            0.75 => 0.5,
            0.5 => 0.25,
            0.25 => 2.0,
            2.0 => 1.5,
            _ => 1.0,
        };
        // Media Foundation restores the default rate when playback resumes.
        unsafe {
            engine.SetPlaybackRate(rate)?;
            engine.SetDefaultPlaybackRate(rate)?;
        }
        Ok(rate as f32)
    }

    pub fn toggle(&self) -> Result<()> {
        unsafe {
            if self.playback.engine.IsEnded().as_bool() {
                self.playback.engine.SetCurrentTime(0.0)?;
                self.playback.engine.Play()?;
            } else if self.playback.engine.IsPaused().as_bool() {
                self.playback.engine.Play()?;
            } else {
                self.playback.engine.Pause()?;
            }
        }
        Ok(())
    }

    pub fn position(&self) -> f64 {
        unsafe { self.playback.engine.GetCurrentTime() }
    }

    pub fn pause(&self) -> Result<()> {
        unsafe { self.playback.engine.Pause()? };
        Ok(())
    }

    pub fn play_from(&self, seconds: f64) -> Result<()> {
        self.seek_seconds(seconds)?;
        unsafe { self.playback.engine.Play()? };
        Ok(())
    }

    pub fn playing(&self) -> bool {
        unsafe {
            !self.playback.engine.IsPaused().as_bool() && !self.playback.engine.IsEnded().as_bool()
        }
    }

    pub fn seeking(&self) -> bool {
        unsafe { self.playback.engine.IsSeeking().as_bool() }
    }

    pub fn select_audio(
        &mut self,
        info: &crate::platform::filmstrip::Info,
        selected: usize,
        muted: bool,
    ) -> Result<()> {
        let engine = &self.playback.engine;
        self.silent_edit = selected >= info.audio.len();
        self.set_muted(muted)?;
        if self.silent_edit || info.audio.len() < 2 {
            return Ok(());
        }
        unsafe {
            ensure!(
                engine.GetNumberOfStreams()? == info.streams,
                "Different stream ordering"
            );
            for (index, (stream, _)) in info.audio.iter().enumerate() {
                engine.SetStreamSelection(*stream, selected == index)?;
            }
            engine.ApplyStreamSelections()?;
        }
        Ok(())
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        unsafe { self.playback.engine.SetMuted(muted || self.silent_edit)? };
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn volume_for_test(&self) -> f64 {
        unsafe { self.playback.engine.GetVolume() }
    }

    pub fn set_volume(&self, volume: u8) -> Result<()> {
        unsafe { self.playback.engine.SetVolume(f64::from(volume) / 100.0)? };
        Ok(())
    }

    pub fn seek(&self, ratio: f32) -> Result<()> {
        let duration = unsafe { self.playback.engine.GetDuration() };
        if duration.is_finite() && duration > 0.0 && ratio.is_finite() {
            self.seek_seconds(f64::from(ratio.clamp(0.0, 1.0)) * duration)?;
        }
        Ok(())
    }

    pub fn seek_seconds(&self, seconds: f64) -> Result<()> {
        let duration = unsafe { self.playback.engine.GetDuration() };
        if duration.is_finite() && duration > 0.0 && seconds.is_finite() {
            unsafe {
                self.playback
                    .engine
                    .SetCurrentTime(seconds.clamp(0.0, duration))?;
            }
        }
        Ok(())
    }
}

// Slint may have already painted its back buffer while Windows clipped the video child.
fn repaint_exposed(ui: &impl ComponentHandle, bounds: [i32; 4]) {
    use slint::private_unstable_api::re_exports::{LogicalRect, WindowInner};
    let [x, y, w, h] = bounds.map(|px| px as f32 / ui.window().scale_factor());
    let exposed = LogicalRect::new((x, y).into(), (w, h).into());
    WindowInner::from_pub(ui.window())
        .window_adapter()
        .renderer()
        .mark_dirty_region(exposed.into());
    ui.window().request_redraw();
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(hwnd) = self.probe {
            let _ = unsafe { RemovePropW(hwnd, w!("ClippRS.PlaybackMilliseconds")) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_media_engine_errors_supply_a_playback_hresult() -> Result<()> {
        let hresult = 0xC00D36C4;
        let generic = "Windows could not play this clip.";
        let specific = "Windows could not play this clip (0xC00D36C4)";
        for (event, param2, expected) in [
            (MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR, hresult, generic),
            (MF_MEDIA_ENGINE_EVENT_ERROR, 0, generic),
            (MF_MEDIA_ENGINE_EVENT_ERROR, hresult, specific),
        ] {
            let events = Arc::new(Events::default());
            let callback: IMFMediaEngineNotify = Notify(events.clone()).into();
            unsafe { callback.EventNotify(event.0 as u32, 0, param2)? };
            assert_eq!(events.ready().unwrap_err().to_string(), expected);
        }
        Ok(())
    }

    #[test]
    fn recorder_overlay_cutout_uses_video_local_pixels() {
        let menu = [58.5, 50.5, 120.0, 60.0];
        let scale = 1.25;
        assert_eq!(
            overlay_cutout([80, 100, 200, 200], menu, scale),
            Some(RECT {
                left: -7,
                top: -37,
                right: 144,
                bottom: 39
            })
        );
        assert_eq!(
            overlay_cutout([80, 100, 110, 31], menu, scale),
            Some(RECT {
                left: -7,
                top: -37,
                right: 144,
                bottom: 39
            })
        );
        assert_eq!(overlay_cutout([224, 100, 200, 200], menu, scale), None);
    }
}
