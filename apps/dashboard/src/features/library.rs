use crate::{
    ClipCard, ClipRow, Dashboard,
    platform::{client::Page, date},
};
use clipp_protocol::Clip;
use slint::{ComponentHandle, Image, ModelExt, ModelRc, SharedString, VecModel};

pub(crate) fn render_page(ui: &Dashboard, page: &Page) {
    let count = page.total;
    let mut rows = Vec::new();
    for day in page
        .clips
        .chunk_by(|a, b| date(a.created_ms) == date(b.created_ms))
    {
        for (index, row) in day.chunks(3).enumerate() {
            let heading = if index == 0 {
                date(row[0].created_ms)
            } else {
                String::new()
            };
            rows.push((heading, row.to_vec()));
        }
    }
    ui.set_rows(ModelRc::new(VecModel::from(rows).map(|(heading, row)| {
        ClipRow {
            heading: heading.into(),
            first: card(&row[0]),
            second: row.get(1).map(card).unwrap_or_default(),
            third: row.get(2).map(card).unwrap_or_default(),
        }
    })));
    ui.set_clip_count(format!("{count} {}", if count == 1 { "clip" } else { "clips" }).into());
    ui.set_previous_page(page.number != 0);
    ui.set_next_page(page.has_next);
    ui.set_page_label(format!("Page {}", page.number + 1).into());
}

pub(crate) fn render_details(ui: &Dashboard, clip: &Clip) {
    let preview = card(clip);
    ui.set_selected_title(preview.title);
    ui.set_selected_subtitle(format!("{}  ·  {}", preview.subtitle, date(clip.created_ms)).into());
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
    ui.global::<crate::Store>().set_bookmarks_open(false);
    ui.set_player_open(true);
}

fn card(clip: &Clip) -> ClipCard {
    let image = clip
        .thumbnail
        .as_ref()
        .and_then(|path| Image::load_from_path(path).ok());
    let kind = match clip.kind.as_str() {
        "session" => "Session",
        "clip" | "replay" => "Replay",
        _ => "Clip",
    };
    ClipCard {
        id: clip.id.as_str().into(),
        title: clip.title.as_str().into(),
        subtitle: kind.into(),
        duration: timestamp(clip.duration_ms / 1000),
        has_thumbnail: image.is_some(),
        thumbnail: image.unwrap_or_default(),
    }
}

pub(crate) fn export_name(title: &str) -> String {
    let clean: String = title
        .chars()
        .filter(|&ch| !ch.is_control() && !r#"<>:"/\|?*"#.contains(ch))
        .take(80)
        .collect();
    format!("clipp-rs - {}.mp4", clean.trim_matches([' ', '.']))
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
    fn presents_safe_export_file_name_and_clip_duration() {
        assert_eq!(export_name("Test: 1/2"), "clipp-rs - Test 12.mp4");
        assert_eq!(timestamp(3661).as_str(), "1:01:01");
    }
}
