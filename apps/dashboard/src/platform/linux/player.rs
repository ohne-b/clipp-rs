use crate::platform::{PlaybackView, filmstrip::Info};
use anyhow::{Context, Result, bail, ensure};
use gst::{ClockTime, State, prelude::*};
use gst_app::AppSink;
use gst_video::{VideoFrameRef, VideoInfo, prelude::*};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    cell::Cell,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) struct PlaybackRuntime {
    factory: gst::ElementFactory,
}

impl PlaybackRuntime {
    fn start() -> Result<Self> {
        gst::init()?;
        let factory =
            gst::ElementFactory::find("playbin").context("Install GStreamer playback plugins")?;
        Ok(Self { factory })
    }
}

// One outstanding repaint per player. A slow compositor must never queue the
// decoded video in the UI event loop. Hover previews pull on their own timer.
fn callbacks(ui: &impl PlaybackView) -> gst_app::AppSinkCallbacks {
    let weak = ui.as_weak();
    let pending = Arc::new(AtomicBool::new(false));
    let repaint = move |_: &AppSink| {
        if !pending.swap(true, Ordering::Relaxed) {
            let pending = pending.clone();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                // Keep the repaint pending while copying the frame. Otherwise a fast
                // producer can keep the event loop draining callbacks ahead of input.
                ui.refresh();
                pending.store(false, Ordering::Relaxed);
            });
        }
        Ok(gst::FlowSuccess::Ok)
    };
    gst_app::AppSinkCallbacks::builder()
        .new_preroll(repaint.clone())
        .new_sample(repaint)
        .build()
}

pub struct Player {
    pipeline: gst::Element,
    sink: AppSink,
    bus: gst::Bus,
    playing: Cell<bool>,
    seeking: Cell<bool>,
    ended: Cell<bool>,
    rate: Cell<f64>,
    start_progress: Option<f32>,
    silent_edit: bool,
}

impl Player {
    pub fn open(
        ui: &impl PlaybackView,
        path: &Path,
        media: &mut Option<PlaybackRuntime>,
        start_progress: Option<f32>,
        muted: bool,
        volume: u8,
    ) -> Result<Self> {
        let mut player = Self::load(Some(callbacks(ui)), path, media, muted, volume)?;
        player.start_progress = start_progress.filter(|v| *v > 0.);
        Ok(player)
    }

    pub(in crate::platform) fn load(
        callbacks: Option<gst_app::AppSinkCallbacks>,
        path: &Path,
        media: &mut Option<PlaybackRuntime>,
        muted: bool,
        volume: u8,
    ) -> Result<Self> {
        let runtime = match media {
            Some(m) => m,
            None => media.insert(PlaybackRuntime::start()?),
        };
        let mut caps = gst::Caps::builder("video/x-raw")
            .field("format", "RGBA")
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1));
        if callbacks.is_none() {
            caps = caps
                .field("width", gst::IntRange::new(1i32, 720))
                .field("height", gst::IntRange::new(1i32, 480));
        }
        let sink = AppSink::builder()
            .caps(&caps.build())
            .max_buffers(1)
            .drop(true)
            .sync(true)
            .wait_on_eos(false)
            .build();
        if let Some(callbacks) = callbacks {
            sink.set_callbacks(callbacks);
        }
        // Match FFmpeg's autorotation before the editor applies its crop.
        let orientation = gst::ElementFactory::make("videoflip")
            .property("video-direction", gst_video::VideoOrientationMethod::Auto)
            .build()
            .context("Install GStreamer Good plugins for video orientation")?;
        let pipeline = runtime
            .factory
            .create()
            .property("uri", gst::glib::filename_to_uri(path, None)?.as_str())
            .property("video-sink", &sink)
            .property("video-filter", &orientation)
            .property("mute", muted)
            .property("volume", f64::from(volume) / 100.)
            .build()?;
        let bus = pipeline.bus().context("Missing playback bus")?;
        let player = Self {
            pipeline,
            sink,
            bus,
            playing: Cell::new(true),
            seeking: Cell::new(false),
            ended: Cell::new(false),
            start_progress: None,
            silent_edit: false,
            rate: Cell::new(1.0),
        };
        player.pipeline.set_state(State::Playing)?;
        Ok(player)
    }

    pub(in crate::platform) fn frame(&mut self) -> Result<Option<Image>> {
        while let Some(message) = self.bus.pop() {
            match message.view() {
                gst::MessageView::Error(e) => bail!("Playback failed. {}", e.error()),
                gst::MessageView::Eos(_) => {
                    // A flushing seek after EOS resumes the pipeline unless it is paused.
                    self.pause()?;
                    self.ended.set(true);
                }
                gst::MessageView::AsyncDone(_) => {
                    ensure!(
                        self.pipeline.property::<i32>("n-video") > 0,
                        "No decodable video stream"
                    );
                    self.seeking.set(false);
                    if let Some(progress) = self.start_progress.take() {
                        self.seek(progress)?;
                    }
                }
                _ => {}
            }
        }
        if self.seeking() || self.start_progress.is_some() {
            return Ok(None);
        }
        // A sample pull discards the sink's preroll. After a paused seek
        // there is only a preroll buffer, until the user resumes playback.
        let sample = if self.playing() {
            self.sink.try_pull_sample(ClockTime::ZERO)
        } else {
            self.sink.try_pull_preroll(ClockTime::ZERO)
        };
        let Some(sample) = sample else {
            return Ok(None);
        };
        let caps = sample.caps().context("Missing video format")?;
        let info = VideoInfo::from_caps(caps)?;
        let frame = VideoFrameRef::from_buffer_ref_readable(
            sample.buffer().context("Missing video frame")?,
            &info,
        )?;
        let (width, height) = (frame.width(), frame.height());
        let stride = usize::try_from(frame.plane_stride()[0])?;
        let row = width as usize * 4;
        ensure!(stride >= row, "Invalid video stride");
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        for (src, dst) in frame
            .plane_data(0)?
            .chunks_exact(stride)
            .zip(pixels.make_mut_bytes().chunks_exact_mut(row))
        {
            dst.copy_from_slice(&src[..row]);
        }
        Ok(Some(Image::from_rgba8(pixels)))
    }

    pub(in crate::platform) fn duration(&self) -> f64 {
        self.pipeline
            .query_duration::<ClockTime>()
            .map_or(0., |t| t.seconds_f64())
    }

    pub fn position(&self) -> f64 {
        self.pipeline
            .query_position::<ClockTime>()
            .map_or(0., |t| t.seconds_f64())
    }

    pub fn playing(&self) -> bool {
        self.playing.get()
    }
    pub fn seeking(&self) -> bool {
        self.seeking.get()
    }

    pub fn toggle(&self) -> Result<()> {
        if self.ended.get() {
            self.play_from(0.)
        } else if self.playing() {
            self.pause()
        } else {
            self.resume()
        }
    }

    pub fn pause(&self) -> Result<()> {
        self.pipeline.set_state(State::Paused)?;
        self.playing.set(false);
        Ok(())
    }

    fn resume(&self) -> Result<()> {
        self.pipeline.set_state(State::Playing)?;
        self.playing.set(true);
        Ok(())
    }

    pub fn play_from(&self, seconds: f64) -> Result<()> {
        self.seek_seconds(seconds)?;
        self.resume()
    }

    pub fn seek(&self, ratio: f32) -> Result<()> {
        self.seek_seconds(self.duration() * f64::from(ratio.clamp(0., 1.)))
    }

    pub fn seek_seconds(&self, seconds: f64) -> Result<()> {
        self.seek_at_rate(seconds, self.rate.get())
    }

    fn seek_at_rate(&self, seconds: f64, rate: f64) -> Result<()> {
        let position = ClockTime::try_from_seconds_f64(seconds.clamp(0., self.duration()))?;
        self.pipeline.seek(
            rate,
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            position,
            gst::SeekType::None,
            ClockTime::NONE,
        )?;
        self.rate.set(rate);
        self.seeking.set(true);
        self.ended.set(false);
        Ok(())
    }

    pub fn cycle_speed(&self) -> Result<f32> {
        let rate = match self.rate.get() {
            1.0 => 0.75,
            0.75 => 0.5,
            0.5 => 0.25,
            0.25 => 2.0,
            2.0 => 1.5,
            _ => 1.0,
        };
        self.seek_at_rate(self.position(), rate)?;
        Ok(rate as f32)
    }

    pub(in crate::platform) fn has_audio(&self) -> bool {
        self.pipeline.property::<i32>("n-audio") > 0
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.pipeline
            .set_property("mute", muted || self.silent_edit);
        Ok(())
    }
    pub fn set_volume(&self, volume: u8) -> Result<()> {
        self.pipeline
            .set_property("volume", f64::from(volume) / 100.);
        Ok(())
    }

    pub fn select_audio(&mut self, info: &Info, selected: usize, muted: bool) -> Result<()> {
        self.silent_edit = selected >= info.audio.len();
        self.set_muted(muted)?;
        if !self.silent_edit && info.audio.len() > 1 {
            ensure!(
                self.pipeline.property::<i32>("n-audio") as usize == info.audio.len(),
                "Some audio tracks could not be decoded"
            );
            self.pipeline.set_property("current-audio", selected as i32);
        }
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    fn next_image(player: &mut Player) -> Result<Image> {
        let start = Instant::now();
        loop {
            if let Some(frame) = player.frame()? {
                return Ok(frame);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(8),
                "Timed out waiting for video"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn decodes_seeks_and_resumes_a_synthetic_clip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("test video #1.mp4");
        let status = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25",
                "-t",
                "4",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
            ])
            .arg(&path)
            .status()?;
        ensure!(status.success(), "Generate a synthetic test clip");
        let mut player = Player::load(None, &path, &mut None, true, 50)?;
        let image = next_image(&mut player)?;
        assert_eq!((image.size().width, image.size().height), (320, 180));
        assert!(!player.has_audio());
        player.pause()?;
        player.seek(0.5)?;
        next_image(&mut player)?;
        assert!((player.position() - 2.).abs() < 0.1);
        assert!(!player.playing());
        player.play_from(1.)?;
        next_image(&mut player)?;
        assert!(player.playing());
        player.seek(0.95)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while player.playing() {
            player.frame()?;
            ensure!(
                Instant::now() < deadline,
                "Timed out waiting for end of clip"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        player.seek(0.25)?;
        next_image(&mut player)?;
        assert!(!player.playing());
        assert_eq!(player.pipeline.current_state(), State::Paused);
        player.toggle()?;
        next_image(&mut player)?;
        assert!(player.playing());
        assert_eq!(player.cycle_speed()?, 0.75);
        drop(player);

        let rotated = tmp.path().join("portrait.mp4");
        let status = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-display_rotation", "90", "-i"])
            .arg(path)
            .args(["-c", "copy"])
            .arg(&rotated)
            .status()?;
        ensure!(
            status.success(),
            "Tag the test clip with a display rotation"
        );
        let mut player = Player::load(None, &rotated, &mut None, true, 50)?;
        let frame = next_image(&mut player)?;
        assert_eq!((frame.size().width, frame.size().height), (180, 320));
        Ok(())
    }
}
