use super::{
    Library, checked,
    files::{publish_new, unique_suffix, valid_media_name},
    ingest::epoch_millis,
};
use crate::{media_process::mp4_metadata, work::Render};
use clipp_protocol::{
    Clip, ClipEdit, EditOutput, MAX_EDIT_TITLE_CHARS, Quality, RenderState,
    media::{file_input, media_command, run_media},
};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::Path,
    time::{Duration, SystemTime},
};

impl Library {
    pub(crate) fn render(&self, edit: &ClipEdit, job: &Render) -> Result<RenderState, String> {
        let source = self.detail(&edit.id)?;
        if source.trashed || source.kind == "screenshot" {
            return Err("Choose a video in the library".into());
        }
        if edit.start_us >= edit.end_us
            || edit.end_us > source.duration_ms.saturating_mul(1000)
            || edit.audio.is_some_and(|track| track >= 32)
        {
            return Err("Invalid video range or audio track".into());
        }
        let id = format!("Edit-{}", unique_suffix());
        let filename = format!("{id}.mp4");
        let target = match &edit.output {
            EditOutput::Library { title } => {
                if title.trim().is_empty()
                    || title.chars().count() > MAX_EDIT_TITLE_CHARS
                    || title.contains(char::is_control)
                {
                    return Err(format!(
                        "Choose a clip title of 1–{MAX_EDIT_TITLE_CHARS} characters"
                    ));
                }
                self.root.join("media").join(&filename)
            }
            EditOutput::Clipboard => {
                checked(fs::create_dir_all(self.root.join("shares")))?;
                self.clean_share_cache();
                self.root.join("shares").join(&filename)
            }
            EditOutput::Export { path } => {
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
                {
                    return Err("Choose an MP4 file".into());
                }
                path.clone()
            }
        };
        if checked(target.try_exists())? {
            return Err("That file already exists. Choose a new name.".into());
        }
        let staging = target.with_file_name(format!("{id}.part"));
        let result = (|| {
            let bytes = self.encode_selection(&source, &staging, edit, job)?;
            checked(
                File::options()
                    .write(true)
                    .open(&staging)
                    .and_then(|f| f.sync_all()),
            )?;
            let output = self.probe(&staging)?;
            let duration = (edit.end_us - edit.start_us) / 1000;
            if !output.h264
                || !output.aac
                || output.audio_tracks != usize::from(edit.audio.is_some())
                || output.duration_ms.abs_diff(duration) > 125
            {
                return Err(
                    "Could not verify the rendered clip. Try adjusting the selection.".into(),
                );
            }
            if job.cancelled() {
                return Err("Render cancelled".into());
            }
            match &edit.output {
                EditOutput::Library { title } => {
                    let marks: Vec<_> = source
                        .bookmarks_ms
                        .iter()
                        .map(|ms| ms.saturating_mul(1000))
                        .filter(|us| (edit.start_us..edit.end_us).contains(us))
                        .map(|us| (us - edit.start_us) / 1000)
                        .collect();
                    let sidecar = target.with_extension("bookmarks.json");
                    if !marks.is_empty() {
                        let data = serde_json::json!({"timestamps_ms": marks});
                        let mut file = checked(File::create_new(&sidecar))?;
                        checked(
                            file.write_all(data.to_string().as_bytes())
                                .and_then(|_| file.sync_all()),
                        )?;
                    }
                    let clip = Clip {
                        id,
                        title: title.trim().to_owned(),
                        path: target,
                        bytes,
                        duration_ms: output.duration_ms,
                        kind: "clip".into(),
                        created_ms: epoch_millis(SystemTime::now()),
                        favorite: false,
                        trashed: false,
                        thumbnail: None,
                        game: source.game,
                        game_icon: None,
                        bookmarks_ms: marks,
                    };
                    if let Err(error) = self.publish_video(&clip, &filename, &staging, None) {
                        if !clip.path.exists() && !clip.bookmarks_ms.is_empty() {
                            let _ = fs::remove_file(sidecar);
                        }
                        return Err(error);
                    }
                    Ok(RenderState::Saved(clip.id))
                }
                EditOutput::Export { .. } => {
                    checked(publish_new(&staging, &target))?;
                    Ok(RenderState::Exported)
                }
                EditOutput::Clipboard => {
                    checked(publish_new(&staging, &target))?;
                    Ok(RenderState::Clipboard(target))
                }
            }
        })();
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        result
    }

    pub(super) fn clean_share_cache(&self) {
        let Ok(dir) = self.managed_dir("shares") else {
            return;
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for file in entries.flatten() {
            let path = file.path();
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if id.starts_with("Edit-")
                && valid_media_name(id, &format!("{id}.mp4"))
                && file.file_type().is_ok_and(|t| t.is_file())
                && (path.extension().is_some_and(|s| s == "part")
                    || (path.extension().is_some_and(|s| s == "mp4")
                        && file
                            .metadata()
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|time| time.elapsed().ok())
                            .is_some_and(|age| age >= Duration::from_secs(86400))))
            {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn encode_selection(
        &self,
        source: &Clip,
        staging: &Path,
        edit: &ClipEdit,
        job: &Render,
    ) -> Result<u64, String> {
        let duration = edit.end_us - edit.start_us;
        let (crf, height, audio_rate) = match edit.quality {
            Quality::High => ("18", None, 192),
            Quality::Balanced => ("22", Some(1080), 160),
            Quality::Compact => ("26", Some(720), 96),
        };
        let mut budget = video_budget(edit, audio_rate)?;
        for _ in 0..3 {
            if job.cancelled() {
                return Err("Render cancelled".into());
            }
            let mut command = media_command(&self.ffmpeg);
            command.args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-n",
                "-nostats",
                "-progress",
                "pipe:1",
                "-filter_threads",
                "1",
                "-threads",
                "2",
                "-ss",
                &format!("{}us", edit.start_us),
            ]);
            file_input(&mut command, &source.path, "mov").args([
                "-t",
                &format!("{duration}us"),
                "-map",
                "0:V:0",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "libx264",
                "-threads:v",
                "3",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
                "-fps_mode",
                "vfr",
                "-crf",
                crf,
            ]);
            // Native-resolution exports can queue several full 4K frames.
            // Keep lookahead parallel with two queued inputs and preserve the
            // preset's rate control depth.
            if height.is_none() {
                command.args(["-x264-params", "sync-lookahead=2"]);
            }
            let scale = height.map_or_else(
                || "scale=ceil(iw/2)*2:ceil(ih/2)*2".into(),
                |h| format!("scale=-2:min({h}\\,ceil(ih/2)*2)"),
            );
            command.args(["-vf", &scale]);
            if let Some((_, rate)) = budget {
                // Leave headroom for the initial VBV burst, container and encoder delay.
                command.args([
                    "-maxrate",
                    &format!("{rate}k"),
                    "-bufsize",
                    &format!("{}k", rate / 2),
                ]);
            }
            if let Some(index) = edit.audio {
                command.args([
                    "-map",
                    &format!("0:a:{index}"),
                    "-c:a",
                    "aac",
                    "-b:a",
                    &format!("{audio_rate}k"),
                    "-ac",
                    "2",
                    "-disposition:a:0",
                    "default",
                ]);
            } else {
                command.arg("-an");
            }
            // Only library derivatives retain the game's private catalog metadata.
            let game = matches!(edit.output, EditOutput::Library { .. })
                .then_some(source.game.as_deref())
                .flatten();
            mp4_metadata(&mut command, game);
            let timeout = Duration::from_secs((duration / 100000).clamp(60, 12 * 3600));
            run_media(
                command.args(["-f", "mp4"]).arg(staging),
                "FFmpeg",
                timeout,
                || job.cancelled(),
                |stdout| {
                    for line in BufReader::new(stdout).lines() {
                        if let Some(us) = line?
                            .strip_prefix("out_time_us=")
                            .and_then(|v| v.parse::<u64>().ok())
                        {
                            job.progress((us.saturating_mul(100) / duration) as u32);
                        }
                    }
                    Ok(Vec::new())
                },
            )?;
            if job.cancelled() {
                return Err("Render cancelled".into());
            }
            let bytes = checked(fs::metadata(staging))?.len();
            let Some((limit, rate)) = budget else {
                return Ok(bytes);
            };
            if bytes <= limit {
                return Ok(bytes);
            }
            checked(fs::remove_file(staging))?;
            budget = Some((limit, (rate * limit / bytes * 9 / 10).max(64)));
        }
        Err("The clip exceeds the size limit. Shorten it or raise the limit.".into())
    }
}

fn video_budget(edit: &ClipEdit, audio_rate: u64) -> Result<Option<(u64, u64)>, String> {
    let Some(mb) = edit.limit_mb else {
        return Ok(None);
    };
    if !(1..=4096).contains(&mb) {
        return Err("Enter a size from 1 to 4096 MB".into());
    }
    let bytes = u64::from(mb) * 1_000_000;
    let kbps = (bytes - 8192) * 7600 / (edit.end_us - edit.start_us);
    let rate = kbps.saturating_sub(if edit.audio.is_some() { audio_rate } else { 0 });
    if rate < 80 {
        return Err("The size limit is too small. Shorten the clip or raise the limit.".into());
    }
    Ok(Some((bytes, rate.min(100_000))))
}
