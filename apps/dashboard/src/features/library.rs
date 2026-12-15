use crate::{
    ClipCard, ClipGroup, Dashboard,
    platform::{client::Page, local_time},
};
use clipp_protocol::Clip;
use heck::ToKebabCase;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use windows::Win32::Foundation::SYSTEMTIME;

fn date(local: &SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay)
}

pub(crate) fn render_page(ui: &Dashboard, page: &Page, view: i32) {
    let mut groups = Vec::new();
    let day_of = |clip: &Clip| {
        local_time(clip.created_ms)
            .as_ref()
            .map(date)
            .unwrap_or_default()
    };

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
        if !tiles.is_empty() {
            groups.push(ClipGroup {
                cards: ModelRc::new(VecModel::from(tiles)),
                ..Default::default()
            });
        }
    } else {
        for day in page.clips.chunk_by(|a, b| day_of(a) == day_of(b)) {
            groups.push(ClipGroup {
                heading: day_of(&day[0]).into(),
                cards: ModelRc::new(VecModel::from(day.iter().map(card).collect::<Vec<_>>())),
            });
        }
    }
    ui.set_clip_groups(ModelRc::new(VecModel::from(groups)));
    ui.set_previous_page(page.number != 0);
    ui.set_next_page(page.has_next);
    ui.set_page_label(format!("Page {}", page.number + 1).into());
}

pub(crate) fn render_details(ui: &Dashboard, clip: &Clip, opening_frame: Option<Image>) {
    let store = ui.global::<crate::Store>();
    let screenshot = clip.kind == "screenshot";
    let image = if screenshot {
        Image::load_from_path(&clip.path).ok()
    } else {
        None
    };
    store.set_selected_screenshot(screenshot);
    store.set_selected_image(image.unwrap_or_default());
    let mut selected = card(clip);
    if let Some(frame) = opening_frame {
        selected.thumbnail = frame;
        selected.has_thumbnail = true;
    }
    store.set_selected_clip(selected);
    store.set_selected_when(
        local_time(clip.created_ms)
            .as_ref()
            .map(display_time)
            .unwrap_or_default()
            .into(),
    );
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
    store.set_bookmark_seconds(ModelRc::new(VecModel::from(
        clip.bookmarks_ms
            .iter()
            .map(|ms| *ms as f32 / 1000.)
            .collect::<Vec<_>>(),
    )));
    ui.set_mark_options(ModelRc::new(VecModel::from(marks)));
    ui.set_mark_index(-1);
    ui.set_clip_duration(clip.duration_ms as f32 / 1000.0);
    store.set_bookmarks_open(false);
    ui.set_player_open(true);
}

fn card(clip: &Clip) -> ClipCard {
    let image = clip
        .thumbnail
        .as_ref()
        .and_then(|path| Image::load_from_path(path).ok());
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
        subtitle: Default::default(),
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
        1_000_000_000..1_000_000_000_000 => format!("{:.1} GB", bytes as f64 / 1e9),
        _ => format!("{:.1} TB", bytes as f64 / 1e12),
    }
}

fn display_time(time: &SYSTEMTIME) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Some(month) = MONTHS.get(usize::from(time.wMonth.wrapping_sub(1))) else {
        return recorded_at(time);
    };
    format!(
        "{} {month} {}  ·  {:02}:{:02}:{:02}",
        time.wDay, time.wYear, time.wHour, time.wMinute, time.wSecond
    )
}

fn recorded_at(time: &SYSTEMTIME) -> String {
    format!(
        "{} {:02}:{:02}:{:02}",
        date(time),
        time.wHour,
        time.wMinute,
        time.wSecond
    )
}

pub(crate) fn export_name(title: &str, created_ms: u64, screenshot: bool) -> String {
    // Use the time shown in the Library, even when exporting days later.
    let stamp = local_time(created_ms)
        .map(|time| recorded_at(&time).replace([' ', ':'], "-"))
        .unwrap_or_else(|| created_ms.to_string());
    let slug: String = title.to_kebab_case().chars().take(80).collect();
    let label = match slug.trim_end_matches('-') {
        "" if screenshot => "screenshot",
        "" => "clip",
        label => label,
    };
    let extension = if screenshot { "png" } else { "mp4" };
    format!("clipp-rs-{stamp}-{label}.{extension}")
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
        let time = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 4,
            wHour: 18,
            wMinute: 3,
            wSecond: 7,
            ..Default::default()
        };
        assert_eq!(display_time(&time), "4 Dec 2026  ·  18:03:07");
        assert_eq!(recorded_at(&time), "2026-12-04 18:03:07");
    }

    #[test]
    fn export_names_follow_library_time_and_use_kebab_case() {
        let created_ms = 1_796_408_587_000;
        let local = local_time(created_ms).unwrap();
        let prefix = format!(
            "clipp-rs-{}-{:02}-{:02}-{:02}",
            date(&local),
            local.wHour,
            local.wMinute,
            local.wSecond
        );
        assert_eq!(
            export_name("Replay clip", created_ms, false),
            format!("{prefix}-replay-clip.mp4")
        );
        assert_ne!(
            export_name("Replay clip", created_ms, false),
            export_name("Replay clip", created_ms + 1000, false)
        );
        assert_eq!(
            export_name("Café: GamePlay / TEST_1", created_ms, false),
            format!("{prefix}-café-game-play-test-1.mp4")
        );
        assert_eq!(
            export_name("Screenshot", created_ms, true),
            format!("{prefix}-screenshot.png")
        );
        assert_eq!(
            export_name("?!...", created_ms, false),
            format!("{prefix}-clip.mp4")
        );
        let long = format!("{} extra", "a".repeat(79));
        assert_eq!(
            export_name(&long, created_ms, false),
            format!("{prefix}-{}.mp4", "a".repeat(79))
        );
    }

    #[test]
    fn presents_file_sizes_and_clip_duration() {
        assert_eq!(file_size(54_900_000), "54.9 MB");
        assert_eq!(file_size(3_200_000_000), "3.2 GB");
        assert_eq!(file_size(1_200_000_000_000), "1.2 TB");
        assert!(file_size(0).is_empty());
        assert_eq!(timestamp(3661).as_str(), "1:01:01");
    }
}
