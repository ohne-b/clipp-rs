use super::{Api, WriterOptions};
use anyhow::Result;
use std::{fs, path::Path, process::Command, ptr};

/// Exercise the actual adapter, including the FP16 unpack, PQ transform,
/// encoder and fMP4 muxer. Run it in a child because FFmpeg writes relative
/// to the current directory and the capture source lives until process exit.
#[test]
#[ignore = "requires scripts/fetch-media.ps1 and an AVX/F16C CPU"]
fn hdr_preserves_highlights() -> Result<()> {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/media")
        .canonicalize()?;
    if std::env::var_os("CLIPP_HDR_TEST_CHILD").is_some() {
        return encode_ramp(&tools);
    }

    for height in [128, 256] {
        check_ramp(&tools, height)?;
    }
    Ok(())
}

fn check_ramp(tools: &Path, height: usize) -> Result<()> {
    let dir = tempfile::tempdir()?;
    // scRGB 0, 1, 2, 4, 8, 12.5 in half precision. 1.0 corresponds to 80 nits.
    let row: Vec<_> = [0u16, 0x3c00, 0x4000, 0x4400, 0x4800, 0x4a40]
        .into_iter()
        .flat_map(|v| [v, v, v, 0x3c00].repeat(64))
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(dir.path().join("ramp.raw"), row.repeat(128))?;
    let status = Command::new(std::env::current_exe()?)
        .current_dir(dir.path())
        .env("CLIPP_HDR_TEST_CHILD", height.to_string())
        .args(["--ignored", "hdr_preserves_highlights"])
        .status()?;
    assert!(status.success());
    let decoded = Command::new(tools.join("ffmpeg.exe"))
        .current_dir(dir.path())
        .args([
            "-v",
            "error",
            "-i",
            "current.m3u8",
            "-frames:v",
            "1",
            "-pix_fmt",
            "yuv420p10le",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    assert!(decoded.status.success());
    assert_eq!(decoded.stdout.len(), 384 * height * 3);
    if height > 128 {
        let top = u16::from_le_bytes(decoded.stdout[700..702].try_into()?);
        assert!(top.abs_diff(64) <= 5, "expected black padding, got {top}");
    }
    for (i, expected) in [64, 490, 551, 615, 680, 723].into_iter().enumerate() {
        let x = 2 * (height / 2 * 384 + 32 + 64 * i);
        let y = u16::from_le_bytes(decoded.stdout[x..x + 2].try_into()?);
        assert!(y.abs_diff(expected) <= 5, "stripe {i}: {y} vs {expected}");
    }
    Ok(())
}

fn encode_ramp(tools: &Path) -> Result<()> {
    let api = Api::open(tools)?;
    let mut source = ptr::null_mut();
    let mut frame = ptr::null_mut();
    let mut writer = ptr::null_mut();
    let mut pts = 0;
    let graph =
        cr"movie=ramp.raw:f=rawvideo:format_opts='video_size=384x128\:pixel_format=rgbaf16le'";
    let options = WriterOptions {
        fps: 30,
        video_kbps: 6000,
        tracks: 0,
        audio_kbps: 256,
        performance: 0,
        hdr: 1,
        width: 384,
        height: std::env::var("CLIPP_HDR_TEST_CHILD")?.parse()?,
    };
    unsafe {
        api.check((api.source)(graph.as_ptr(), -1, &mut source))?;
        api.check((api.next)(source, &mut frame, &mut pts))?;
        assert!(!frame.is_null());
        api.check((api.writer)(
            frame,
            c"libx265".as_ptr(),
            &options,
            &mut writer,
        ))?;
        for i in 0..34 {
            api.check((api.video)(writer, frame, i))?;
        }
        api.check((api.finish)(writer))?;
        (api.release)(frame);
    }
    Ok(())
}
