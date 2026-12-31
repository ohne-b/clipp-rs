use super::{Api, STEREO_BYTES, WriterOptions, forward_audio};
use crate::capture::{
    spool::{self, Job},
    tracks,
    windows::audio::{BLOCK, interleave},
};
use anyhow::Result;
use clipp_protocol::{
    APPLICATION_AUDIO, ApplicationAudio, AudioTracks, MAX_AUDIO_TRACKS, Preferences, Settings,
    media::media_command,
};
use std::{path::Path, ptr, sync::mpsc, time::Instant};

// Use a child for the native HLS writer's relative filenames. No device,
// desktop, microphone or running application is opened.
#[test]
fn multitrack_replay_survives_recovery() -> Result<()> {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/media")
        .canonicalize()?;
    let settings = Settings {
        desktop_audio: APPLICATION_AUDIO.into(),
        microphone: "mic".into(),
        preferences: Some(Preferences {
            audio_tracks: AudioTracks::PerApplication,
            game_volume: Some(100),
            applications: (0..8)
                .map(|i| ApplicationAudio {
                    executable: format!("private/{i}/Chat.exe").into(),
                    volume: if i == 7 { 50 } else { 0 },
                })
                .collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    if std::env::var_os("CLIPP_AUDIO_TEST_CHILD").is_some() {
        return encode(&tools, &settings);
    }
    let audio = tracks::audio(&settings);
    let names = &audio.names;
    assert_eq!(&names[..4], ["Recording mix", "Game", "Microphone", "Chat"]);
    assert_eq!(names.last().unwrap(), "Chat (8)");
    let root = tempfile::tempdir()?;
    let run = root.path().join("run");
    std::fs::create_dir(&run)?;
    let status = media_command(&std::env::current_exe()?)
        .current_dir(&run)
        .env("CLIPP_AUDIO_TEST_CHILD", "1")
        .arg("multitrack_replay_survives_recovery")
        .status()?;
    assert!(status.success());
    let job = Job::with_audio(root.path(), "Clip", spool::id(), 1, Some(2.75), None, audio)?;
    let mut job = Job::load(job.dir)?;
    job.recover(&run, Instant::now())?;
    let (path, _) = spool::export(&job.dir, &tools, root.path())?;
    for (track, hz) in [(0, 800), (1, 400), (2, 600), (3, 0), (10, 800)] {
        let out = media_command(&tools.join("ffmpeg.exe"))
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args([
                "-ss",
                "0.25",
                "-t",
                "1",
                "-map",
                &format!("0:a:{track}"),
                "-af",
                "pan=mono|c0=c0",
                "-ar",
                "16000",
                "-f",
                "f32le",
                "-",
            ])
            .output()?;
        assert!(
            out.status.success(),
            "track {track}, {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout.len(), 64000);
        let samples: Vec<_> = out
            .stdout
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
            .collect();
        if track == 0 || track == 10 {
            // The 800 Hz source exceeds unity before the 50% mix gain.
            let (mut sin, mut cos) = (0., 0.);
            for (i, &sample) in samples.iter().enumerate() {
                let (s, c) = (std::f64::consts::TAU * (i * hz) as f64 / 16000.).sin_cos();
                sin += f64::from(sample) * s;
                cos += f64::from(sample) * c;
            }
            let amplitude = sin.hypot(cos) * 2. / samples.len() as f64;
            let expected = if track == 0 { 0.75 } else { 1.5 };
            assert!(
                (amplitude - expected).abs() < 0.04,
                "track {track}: {amplitude}"
            );
        }
        if track == 0 {
            continue;
        }
        let crossings = samples
            .windows(2)
            .filter(|s| (s[0] > 0.) != (s[1] > 0.))
            .count();
        assert!(crossings.abs_diff(2 * hz) < 6, "track {track}: {crossings}");
    }
    Ok(())
}

fn encode(tools: &Path, settings: &Settings) -> Result<()> {
    let api = Api::open(tools)?;
    let layout = tracks::layout(settings);
    let (_, gains) = tracks::isolated_inputs(settings);
    let n = layout.len();
    assert_eq!(n, MAX_AUDIO_TRACKS);
    let mut data = vec![0; 48000 * 3 * n * STEREO_BYTES];
    let mut sources = vec![[[0.; 2]; BLOCK]; 9];
    for (block, bytes) in data.chunks_exact_mut(BLOCK * n * STEREO_BYTES).enumerate() {
        let tone = |hz: f32, level: f32| {
            std::array::from_fn(|i| {
                let t = (block * BLOCK + i) as f32 / 48000.;
                [(std::f32::consts::TAU * hz * t).sin() * level; 2]
            })
        };
        sources[0] = tone(400., 0.125);
        sources[1] = tone(1200., 0.125); // Muted application.
        sources[8] = tone(800., 1.5); // Two 0.75 streams on one track.
        interleave(
            &layout,
            &gains,
            &[[0.; 2]; BLOCK],
            &tone(600., 0.125),
            &sources,
            &[],
            bytes,
        );
    }
    let (tx, rx) = mpsc::sync_channel(150);
    forward_audio(&data[..], 0, n, tx)?;
    let mut source = ptr::null_mut();
    let mut frame = ptr::null_mut();
    let mut writer = ptr::null_mut();
    let options = WriterOptions {
        fps: 30,
        video_kbps: 500,
        tracks: n as i32,
        audio_kbps: 256,
        performance: 0,
        hdr: 0,
        width: 128,
        height: 128,
    };
    unsafe {
        api.check((api.source)(
            c"color=size=128x128:rate=30".as_ptr(),
            -1,
            &mut source,
        ))?;
        api.check((api.next)(source, &mut frame, &mut 0))?;
        api.check((api.writer)(
            frame,
            c"libx264".as_ptr(),
            &options,
            &mut writer,
        ))?;
        let mut samples = 0;
        for i in 0..90 {
            api.check((api.video)(writer, frame, i))?;
            while samples < (i + 1) * 1600 {
                api.write_audio(writer, rx.recv()?, n, &mut samples)?;
            }
        }
        api.check((api.finish)(writer))?;
        (api.release)(frame);
    }
    Ok(())
}
