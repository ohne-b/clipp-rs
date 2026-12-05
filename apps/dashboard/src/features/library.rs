use crate::{
    ClipCard, ClipRow, Dashboard,
    app::{SCREENSHOTS, TRASH},
    platform::{client::Page, local_time},
};
use clipp_protocol::Clip;
use slint::{ComponentHandle, Image, ModelExt, ModelRc, SharedString, VecModel};
use windows::Win32::Foundation::SYSTEMTIME;

fn date(local: &SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay)
}

pub(crate) fn render_page(ui: &Dashboard, page: &Page, view: i32) {
    let count = page.total;
    let mut rows = Vec::new();
    let day_of = |clip: &Clip| {
        local_time(clip.created_ms)
            .as_ref()
            .map(date)
            .unwrap_or_default()
    };
    for day in page.clips.chunk_by(|a, b| day_of(a) == day_of(b)) {
        for (index, row) in day.chunks(3).enumerate() {
            let heading = if index == 0 {
                day_of(&row[0])
            } else {
                String::new()
            };
            rows.push((heading, row.to_vec()));
        }
    }
    ui.set_rows(ModelRc::new(VecModel::from(rows).map(|(heading, row)| {
        let tile = |clip: &Clip| card(clip, false);
        ClipRow {
            heading: heading.into(),
            first: tile(&row[0]),
            second: row.get(1).map(tile).unwrap_or_default(),
            third: row.get(2).map(tile).unwrap_or_default(),
        }
    })));
    if view == crate::app::GAMES {
        let tiles: Vec<_> = page
            .catalog
            .iter()
            .map(|g| {
                let thumb = g
                    .thumbnail
                    .as_deref()
                    .and_then(|p| Image::load_from_path(p).ok());
                ClipCard {
                    id: g.name.as_str().into(),
                    title: g.name.as_str().into(),
                    game: g.name.as_str().into(),
                    subtitle: format!(
                        "{} {}",
                        g.count,
                        if g.count == 1 { "clip" } else { "clips" }
                    )
                    .into(),
                    game_icon: g
                        .icon
                        .as_deref()
                        .and_then(|p| Image::load_from_path(p).ok())
                        .unwrap_or_default(),
                    has_thumbnail: thumb.is_some(),
                    thumbnail: thumb.unwrap_or_default(),
                    ..Default::default()
                }
            })
            .collect();
        let rows: Vec<_> = tiles
            .chunks(3)
            .map(|row| ClipRow {
                first: row[0].clone(),
                second: row.get(1).cloned().unwrap_or_default(),
                third: row.get(2).cloned().unwrap_or_default(),
                ..Default::default()
            })
            .collect();
        ui.set_rows(ModelRc::new(VecModel::from(rows)));
    }
    let noun = match view {
        crate::app::GAMES => "game",
        SCREENSHOTS => "screenshot",
        TRASH => "item",
        _ => "clip",
    };
    let suffix = if count == 1 { "" } else { "s" };
    ui.set_clip_count(format!("{count} {noun}{suffix}").into());
    ui.set_previous_page(page.number != 0);
    ui.set_next_page(page.has_next);
    ui.set_page_label(format!("Page {}", page.number + 1).into());
}

pub(crate) fn render_details(ui: &Dashboard, clip: &Clip) {
    let preview = card(clip, true);
    let store = ui.global::<crate::Store>();
    let screenshot = clip.kind == "screenshot";
    let image = if screenshot {
        Image::load_from_path(&clip.path).ok()
    } else {
        None
    };
    let mut subtitle = if let Some(image) = &image {
        let size = image.size();
        format!("{} · {} × {}", preview.subtitle, size.width, size.height).into()
    } else {
        preview.subtitle
    };
    if !preview.file_size.is_empty() {
        subtitle = format!("{subtitle} · {}", preview.file_size).into();
    }
    store.set_selected_screenshot(screenshot);
    store.set_selected_image(image.unwrap_or_default());
    ui.set_selected_title(preview.title);
    ui.set_selected_subtitle(subtitle);
    ui.set_selected_thumbnail(preview.thumbnail);
    ui.set_selected_has_thumbnail(preview.has_thumbnail);
    ui.set_selected_trashed(clip.trashed);
    let marks: Vec<SharedString> = clip
        .bookmarks_ms
        .iter()
        .enumerate()
        .map(|(index, milliseconds)| {
            format!(
                "{} · Bookmark {}",
                timestamp(milliseconds / 1000),
                index + 1
            )
            .into()
        })
        .collect();
    ui.set_mark_options(ModelRc::new(VecModel::from(marks)));
    ui.set_mark_index(-1);
    ui.set_clip_duration(clip.duration_ms as f32 / 1000.0);
    store.set_bookmarks_open(false);
    ui.set_player_open(true);
}

fn card(clip: &Clip, include_date: bool) -> ClipCard {
    let image = clip
        .thumbnail
        .as_ref()
        .and_then(|path| Image::load_from_path(path).ok());
    let kind = match clip.kind.as_str() {
        "session" => "Session",
        "clip" | "replay" => "Replay",
        "screenshot" => "Screenshot",
        _ => "Clip",
    };
    let mut subtitle = clip_subtitle(&clip.title, kind, local_time(clip.created_ms), include_date);
    if include_date && let Some(game) = &clip.game {
        subtitle = format!("{game} · {subtitle}");
    }
    ClipCard {
        favorite: clip.favorite,
        game: clip.game.as_deref().unwrap_or_default().into(),
        game_icon: clip
            .game_icon
            .as_deref()
            .and_then(|path| Image::load_from_path(path).ok())
            .unwrap_or_default(),
        id: clip.id.as_str().into(),
        title: clip.title.as_str().into(),
        subtitle: subtitle.into(),
        file_size: file_size(clip.bytes).into(),
        duration: if clip.kind == "screenshot" {
            SharedString::default()
        } else {
            timestamp(clip.duration_ms / 1000)
        },
        has_thumbnail: image.is_some(),
        thumbnail: image.unwrap_or_default(),
    }
}

pub(crate) fn file_size(bytes: u64) -> String {
    match bytes {
        0 => String::new(),
        1..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1000.),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

fn clip_subtitle(title: &str, kind: &str, local: Option<SYSTEMTIME>, include_date: bool) -> String {
    let Some(time) = local else {
        return kind.to_owned();
    };
    let clock = format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond);
    let when = if include_date {
        format!("{} {clock}", date(&time))
    } else {
        clock
    };
    if title.eq_ignore_ascii_case(kind) {
        when
    } else {
        format!("{kind} · {when}")
    }
}

pub(crate) fn export_name(title: &str, screenshot: bool) -> String {
    let clean: String = title
        .chars()
        .filter(|&ch| !ch.is_control() && !r#"<>:"/\|?*"#.contains(ch))
        .take(80)
        .collect();
    let extension = if screenshot { "png" } else { "mp4" };
    format!("clipp-rs - {}.{extension}", clean.trim_matches([' ', '.']))
}

pub(crate) fn timestamp(seconds: u64) -> SharedString {
    let (minutes, rest) = (seconds / 60, seconds % 60);
    if minutes >= 60 {
        format!("{}:{:02}:{rest:02}", minutes / 60, minutes % 60).into()
    } else {
        format!("{minutes}:{rest:02}").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_dates_distinguish_recordings_with_the_same_title() {
        let time = Some(SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 4,
            wHour: 18,
            wMinute: 3,
            wSecond: 7,
            ..Default::default()
        });
        assert_eq!(
            clip_subtitle("Session", "Session", time, true),
            "2026-12-04 18:03:07"
        );
        assert_eq!(
            clip_subtitle("Replay clip", "Replay", time, false),
            "Replay · 18:03:07"
        );
        assert_eq!(clip_subtitle("Game", "Clip", None, true), "Clip");
    }

    #[test]
    fn presents_safe_export_file_name_and_clip_duration() {
        assert_eq!(file_size(54_900_000), "54.9 MB");
        assert_eq!(file_size(3_200_000_000), "3.2 GB");
        assert!(file_size(0).is_empty());
        assert_eq!(export_name("Test: 1/2", false), "clipp-rs - Test 12.mp4");
        assert_eq!(export_name("Screenshot", true), "clipp-rs - Screenshot.png");
        assert_eq!(timestamp(3661).as_str(), "1:01:01");
    }
}
