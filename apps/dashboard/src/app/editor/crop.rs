use crate::{CropFrame, CropGuide, CropMode, CropRect, Editor};
use clipp_protocol::{Crop, CropAspect, VideoSize};
use slint::{Color, ModelRc, VecModel};

#[cfg(test)]
mod tests;

impl CropMode {
    fn aspect(self) -> CropAspect {
        match self {
            Self::Portrait => CropAspect::Portrait,
            Self::Square => CropAspect::Square,
            Self::Original | Self::Free => CropAspect::Free,
        }
    }
}

pub(super) fn request(editor: &Editor) -> Option<Crop> {
    let rect = editor.get_crop();
    editor.get_cropped().then(|| Crop {
        x: rect.x as u32,
        y: rect.y as u32,
        width: rect.width as u32,
        height: rect.height as u32,
        aspect: editor.get_crop_mode().aspect(),
    })
}

pub(super) fn setup(editor: &Editor, size: VideoSize) {
    let (w, h) = (size.width as f32, size.height as f32);
    editor.set_source_width((size.width & !1) as i32);
    editor.set_source_height((size.height & !1) as i32);
    editor.set_source_aspect(if w >= 2. && h >= 2. {
        w * size.pixel_aspect / h
    } else {
        0.
    });
    editor.invoke_select_crop(CropMode::Original, 100);
    editor.on_fit_crop(move |rect, mode, zoom| fit(size, rect, mode, zoom));
    editor.on_crop_guides(guides);
    editor.on_crop_frame(move |rect, mode| CropFrame {
        x: rect.x as f32 / w,
        y: rect.y as f32 / h,
        width: rect.width as f32 / w,
        height: rect.height as f32 / h,
        aspect: mode
            .aspect()
            .ratio()
            .unwrap_or(rect.width as f32 * size.pixel_aspect / rect.height as f32),
    });
}

// Keep the subject centered when changing presets or zooming near a picture edge.
fn fit(size: VideoSize, rect: CropRect, mode: CropMode, zoom: i32) -> CropRect {
    let Some(ratio) = mode.aspect().ratio() else {
        return rect;
    };
    let ratio = ratio / size.pixel_aspect;
    let scale = 100. / zoom as f32;
    let axis = |limit: u32, span: f32, start: i32, old: i32| {
        let max = (limit & !1) as i32;
        let length = ((span * scale / 2.).round() as i32 * 2).clamp(2, max);
        // Keep the anchor even so repeated one-percent zooms cannot accumulate rounding errors.
        let center = (start + old / 2) & !1;
        let pos = ((center - length / 2 + 1) & !1).clamp(0, max - length);
        (pos, length)
    };
    let (x, width) = axis(
        size.width,
        (size.width as f32).min(size.height as f32 * ratio),
        rect.x,
        rect.width,
    );
    let (y, height) = axis(
        size.height,
        (size.height as f32).min(size.width as f32 / ratio),
        rect.y,
        rect.height,
    );
    CropRect {
        x,
        y,
        width,
        height,
    }
}

// Both Slint and the native Windows video surface draw these logical rectangles.
fn guides(
    width: f32,
    height: f32,
    frame: CropFrame,
    free: bool,
    accent: Color,
) -> ModelRc<CropGuide> {
    let (x, y) = (width * frame.x, height * frame.y);
    let (w, h) = (width * frame.width, height * frame.height);
    let (right, bottom) = (x + w, y + h);
    let mut parts = Vec::with_capacity(24);
    let mut rect = |x, y, width, height, ink| {
        if width > 0. && height > 0. {
            parts.push(CropGuide {
                x,
                y,
                width,
                height,
                ink,
            });
        }
    };
    let shade = Color::from_argb_u8(160, 0, 0, 0);
    rect(0., 0., x, height, shade);
    rect(right, 0., width - right, height, shade);
    rect(x, 0., w, y, shade);
    rect(x, bottom, w, height - bottom, shade);

    let grid = Color::from_argb_u8(88, 255, 255, 255);
    let white = Color::from_rgb_u8(255, 255, 255);
    for i in [0., 1.] {
        rect(x + (i + 1.) * w / 3., y, 1., h, grid);
        rect(x, y + (i + 1.) * h / 3., w, 1., grid);
        rect(x + i * (w - 2.), y, 2., h, accent);
        rect(x, y + i * (h - 2.), w, 2., accent);
        if free {
            let grip = 16_f32.min(w / 4.).min(h / 4.);
            let edge_x = x + i * (w - 4.);
            let edge_y = y + i * (h - 4.);
            for j in [0., 1.] {
                rect(edge_x, y + j * (h - grip), 4., grip, white);
                rect(x + j * (w - grip), edge_y, grip, 4., white);
            }
            if grip >= 10. {
                rect(edge_x, y + h / 2. - 10., 4., 20., white);
                rect(x + w / 2. - 10., edge_y, 20., 4., white);
            }
        }
    }
    ModelRc::new(VecModel::from(parts))
}
