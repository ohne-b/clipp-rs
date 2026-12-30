use super::*;
use crate::{
    media_process::invoke,
    storage::{tests::media_tools, video::QUICK_JOB},
};
use clipp_protocol::mixer::{RecordedMix, Source};

#[test]
fn mixer_round_trip_preserves_video_and_never_resurrects_muted_tracks() {
    let (ffmpeg, ffprobe) = media_tools();
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), ffmpeg.clone(), ffprobe).unwrap();
    let original = dir.path().join("media/Session-a.mp4");
    let mix = RecordedMix {
        system: Some(100),
        sources: vec![
            Source {
                level: 100,
                grouped: false,
                pre_fader: true,
            },
            Source {
                level: 70,
                grouped: true,
                pre_fader: true,
            },
        ],
    };
    let mut cmd = media_command(&ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=128x72:r=30:d=2",
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=0.1*sin(2*PI*400*t):s=48000:d=2",
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=0.5*sin(2*PI*800*t):s=48000:d=2",
        "-filter_complex",
        "[2:a]volume=0.7[chat];[1:a][chat]amix=inputs=2:normalize=0[mix]",
        "-map",
        "0:v",
        "-map",
        "[mix]",
        "-map",
        "1:a",
        "-map",
        "2:a",
        "-ac",
        "2",
        "-c:v",
        "libx264",
        "-c:a",
        "aac",
        "-b:a",
        "256k",
        "-metadata:s:a:0",
        "handler_name=Recording mix",
        "-metadata:s:a:1",
        "handler_name=Microphone",
        "-metadata:s:a:2",
        "handler_name=Discord",
    ]);
    mp4_metadata(&mut cmd, Some("Private"), Some(&mix));
    invoke(cmd.arg(&original), "fixture", QUICK_JOB).unwrap();
    lib.ingest_recording(&original, "session").unwrap();
    let bytes = fs::read(&original).unwrap();
    let info = lib.probe(&original).unwrap();
    assert_eq!(info.mix.levels(), [100, 100, 100, 70]);
    let edit = ClipEdit {
        id: "Session-a".into(),
        start_us: 0,
        end_us: info.duration_ms * 1000,
        audio: Some(EditAudio::Track(0)),
        crop: None,
        levels: vec![],
        quality: Quality::High,
        limit_mb: None,
        output: EditOutput::Clipboard,
    };
    let render = |request: &ClipEdit| {
        let RenderState::Clipboard(path) = lib.render(request, &Render::default()).unwrap() else {
            panic!()
        };
        assert_eq!(lib.probe(&path).unwrap().game, None);
        path
    };
    let hash = |path: &Path, map: &str| {
        invoke(
            media_command(&ffmpeg)
                .args(["-v", "error", "-i"])
                .arg(path)
                .args(["-map", map, "-c", "copy", "-f", "streamhash", "pipe:1"]),
            "hash",
            QUICK_JOB,
        )
        .unwrap()
    };
    let measure = |path: &Path, i: usize| {
        let pcm = invoke(
            media_command(&ffmpeg)
                .args(["-v", "error", "-ss", "0.25", "-i"])
                .arg(path)
                .args([
                    "-map",
                    &format!("0:a:{i}"),
                    "-t",
                    "0.25",
                    "-af",
                    "pan=mono|c0=c0",
                    "-ar",
                    "16000",
                    "-f",
                    "f32le",
                    "pipe:1",
                ]),
            "audio",
            QUICK_JOB,
        )
        .unwrap();
        let samples: Vec<_> = pcm
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
            .collect();
        assert_eq!(samples.len(), 4000);
        let tone = |hz: f32| {
            let mut sum = [0.; 2];
            for (i, s) in samples.iter().enumerate() {
                let (sin, cos) = (std::f32::consts::TAU * hz * i as f32 / 16000.).sin_cos();
                sum[0] += s * sin;
                sum[1] += s * cos;
            }
            sum[0].hypot(sum[1]) / 2000.
        };
        (
            tone(400.),
            tone(800.),
            samples.iter().map(|s| s.abs()).fold(0., f32::max),
        )
    };
    let default = render(&edit);
    assert_eq!(hash(&default, "0:a:0"), hash(&original, "0:a:0"));
    let (_, raw, _) = measure(&original, 2);
    let (_, recorded, _) = measure(&default, 0);
    assert!((recorded / raw - 0.7).abs() < 0.025);
    let solo = render(&ClipEdit {
        audio: Some(EditAudio::Track(2)),
        ..edit.clone()
    });
    assert!((measure(&solo, 0).1 / raw - 0.7).abs() < 0.025);

    let export = |ext: &str, track, levels| {
        let path = dir.path().join(format!("selection.{ext}"));
        let request = ClipEdit {
            audio: Some(EditAudio::Track(track)),
            start_us: 500_000,
            end_us: 1_500_000,
            levels,
            output: EditOutput::Audio { path: path.clone() },
            ..edit.clone()
        };
        assert_eq!(
            lib.render(&request, &Render::default()).unwrap(),
            RenderState::Exported
        );
        let tags = invoke(
            media_command(&lib.ffprobe)
                .args(["-v", "error", "-show_entries", "format_tags:stream_tags"])
                .arg(&path),
            "tags",
            QUICK_JOB,
        )
        .unwrap();
        let tags = String::from_utf8(tags).unwrap();
        for private in [
            "Private",
            "clipp_mix_v1",
            "Recording mix",
            "Microphone",
            "Discord",
        ] {
            assert!(!tags.contains(private), "{tags}");
        }
        measure(&path, 0)
    };
    let (voice, chat, _) = export("wav", 2, vec![]);
    assert!(voice < 0.001 && (chat / raw - 0.7).abs() < 0.025);
    let (voice, chat, _) = export("flac", 0, vec![100, 100, 0, 50]);
    assert!(voice < 0.001 && (chat / raw - 0.5).abs() < 0.025);
    let (voice, chat, _) = export("m4a", 1, vec![]);
    assert!(voice > 0.05 && chat < 0.001);

    // A single mixed file exposes only master. All-track edits carry a
    // post-fader baseline so a second edit never applies the 70% twice.
    let saved = |audio, levels| {
        let request = ClipEdit {
            audio: Some(audio),
            levels,
            output: EditOutput::Library {
                title: "Test edit".into(),
            },
            ..edit.clone()
        };
        let RenderState::Saved(id) = lib.render(&request, &Render::default()).unwrap() else {
            panic!()
        };
        lib.detail(&id).unwrap()
    };
    let mixed = saved(EditAudio::Track(0), vec![]);
    assert_eq!(lib.probe(&mixed.path).unwrap().mix.levels(), [100]);
    let quiet = render(&ClipEdit {
        id: mixed.id,
        end_us: mixed.duration_ms * 1000,
        levels: vec![50],
        ..edit.clone()
    });
    assert!((measure(&quiet, 0).1 / recorded - 0.5).abs() < 0.025);
    let clip = saved(EditAudio::All, vec![100, 100, 0, 70]);
    let baked = lib.probe(&clip.path).unwrap().mix;
    assert_eq!(baked.levels(), [100, 100, 0, 70]);
    assert!(baked.sources.iter().all(|s| !s.pre_fader));
    let mut reopen = ClipEdit {
        id: clip.id,
        end_us: clip.duration_ms * 1000,
        audio: Some(EditAudio::Track(2)),
        ..edit.clone()
    };
    assert!((measure(&render(&reopen), 0).1 / raw - 0.7).abs() < 0.025);
    reopen.levels = vec![100, 100, 0, 100];
    assert!((measure(&render(&reopen), 0).1 / raw - 1.).abs() < 0.025);

    // Remove only the mix tag to simulate an older post-fader recording.
    let legacy = dir.path().join("media/Session-b.mp4");
    invoke(
        media_command(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&clip.path)
            .args(["-map", "0", "-c", "copy", "-metadata", "clipp_mix_v1="])
            .arg(&legacy),
        "legacy fixture",
        QUICK_JOB,
    )
    .unwrap();
    lib.ingest_recording(&legacy, "session").unwrap();
    let older = lib.probe(&legacy).unwrap();
    assert_eq!(older.mix.levels(), [100, 100, 100]);
    let relative = render(&ClipEdit {
        id: "Session-b".into(),
        end_us: older.duration_ms * 1000,
        levels: vec![100, 0, 50],
        ..edit.clone()
    });
    assert!((measure(&relative, 0).1 / recorded - 0.5).abs() < 0.025);

    let mut adjusted = ClipEdit {
        levels: vec![100, 100, 0, 100],
        audio: Some(EditAudio::All),
        ..edit.clone()
    };
    let full = render(&adjusted);
    assert_eq!(hash(&full, "0:v"), hash(&original, "0:v"));
    let info = lib.probe(&full).unwrap();
    assert_eq!(info.mix.levels(), [100, 100, 0, 100]);
    assert_eq!(info.audio_tracks[2].name, "Discord");
    let (voice, chat, _) = measure(&full, 0);
    assert!(voice < 0.001 && (chat / raw - 1.).abs() < 0.025);
    assert_eq!(measure(&full, 1).2, 0.);
    assert!((measure(&full, 2).1 / raw - 1.).abs() < 0.025);
    adjusted.start_us = 500_000;
    adjusted.end_us = 1_500_000;
    adjusted.limit_mb = Some(2);
    adjusted.levels = vec![200, 100, 0, 200];
    let loud = render(&adjusted);
    let peak = measure(&loud, 0).2;
    assert!((0.93..=1.).contains(&peak), "limited peak {peak}");
    assert!(lib.probe(&loud).unwrap().duration_ms.abs_diff(1000) <= 35);
    adjusted.levels[0] = 0;
    let muted = render(&adjusted);
    for i in 0..3 {
        assert_eq!(measure(&muted, i).2, 0.);
    }
    adjusted.levels.pop();
    assert!(lib.render(&adjusted, &Render::default()).is_err());
    assert_eq!(fs::read(&original).unwrap(), bytes);
}
