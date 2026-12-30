use super::{PlaybackView, Player, overlay::Overlay};
use crate::CropFrame;
use anyhow::Result;
use slint::{Color, Model};

#[derive(PartialEq)]
struct Style {
    frame: CropFrame,
    free: bool,
    scale: f32,
    accent: Color,
}

pub(super) struct Guides {
    overlay: Overlay,
    style: Option<Style>,
}

impl Player {
    pub(super) fn update_guides(
        &mut self,
        ui: &impl PlaybackView,
        moved: bool,
        region_changed: bool,
    ) -> Result<()> {
        let editor = ui.editor();
        if !editor.get_framing() {
            self.guides = None;
            return Ok(());
        }
        let scale = ui.window().scale_factor();
        let style = Style {
            frame: editor.get_frame(),
            free: editor.get_free_crop(),
            accent: ui.theme().get_accent(),
            scale,
        };
        let [_, _, width, height] = self.bounds;
        let guides = if let Some(guides) = &mut self.guides
            && !moved
        {
            guides
        } else {
            self.guides.insert(Guides {
                overlay: Overlay::new(ui, self.bounds)?,
                style: None,
            })
        };
        if region_changed || guides.style.is_none() {
            guides
                .overlay
                .surface
                .set_cutouts(width, height, self.cutouts)?;
        }
        if guides.style.as_ref() == Some(&style) {
            return Ok(());
        }
        let parts = editor.invoke_crop_guides(
            width as f32 / scale,
            height as f32 / scale,
            style.frame.clone(),
            style.free,
            style.accent,
        );
        let pixels = guides.overlay.clear_pixels();
        let px = |n: f32, max: i32| (n * scale).round().clamp(0., max as f32) as usize;
        for g in parts.iter() {
            let left = px(g.x, width);
            let right = px(g.x + g.width, width);
            let ink = g.ink;
            let alpha = ink.alpha();
            let channel = |c: u8| (u16::from(c) * u16::from(alpha) / 255) as u8;
            let bgra = [
                channel(ink.blue()),
                channel(ink.green()),
                channel(ink.red()),
                alpha,
            ];
            for y in px(g.y, height)..px(g.y + g.height, height) {
                let row = y * width as usize;
                pixels[row + left..row + right].fill(bgra);
            }
        }
        guides.overlay.present()?;
        guides.style = Some(style);
        Ok(())
    }
}
