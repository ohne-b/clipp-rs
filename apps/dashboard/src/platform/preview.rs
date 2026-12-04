use anyhow::Result;
use clipp_protocol::media::{media_command, media_dir, supervise};
use std::{
    io::Read,
    os::windows::io::OwnedHandle,
    path::Path,
    process::Stdio,
    sync::mpsc::{self, Receiver},
    thread,
};

pub const WIDTH: u32 = 320;
pub const HEIGHT: u32 = 180;
pub const FPS: u32 = 12;

pub struct Preview {
    pub frames: Receiver<Vec<u8>>,
    _decoder: OwnedHandle,
}

impl Preview {
    pub fn open(path: &Path) -> Result<Self> {
        let filter = format!(
            "fps={FPS},scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=increase:reset_sar=1,crop={WIDTH}:{HEIGHT}"
        );
        let mut child = media_command(&media_dir()?.join("ffmpeg.exe"))
            .args([
                "-nostdin",
                "-v",
                "error",
                "-stream_loop",
                "-1",
                "-threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-filter_threads",
                "1",
                "-vf",
                &filter,
                "-threads:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let decoder = supervise(&mut child)?;
        let mut output = child.stdout.take().expect("piped preview output");
        let (send, frames) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("clip-preview".into())
            .spawn(move || {
                loop {
                    let mut pixels = vec![0; (WIDTH * HEIGHT * 3) as usize];
                    if output.read_exact(&mut pixels).is_err() || send.send(pixels).is_err() {
                        break;
                    }
                }
                drop(output);
                let _ = child.wait();
            })?;
        Ok(Self {
            frames,
            _decoder: decoder,
        })
    }
}
