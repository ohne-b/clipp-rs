use super::{Selector, frame::Frame};
use anyhow::{Result, ensure};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        composite::{ConnectionExt as _, Redirect},
        xfixes::{ConnectionExt as _, GetCursorImageReply},
        xproto::*,
    },
    rust_connection::RustConnection,
};

pub(super) struct Reader {
    x: RustConnection,
    source: Drawable,
    region: (i16, i16, u16, u16),
    cursor: bool,
    root: Window,
    window: Option<Window>,
}

impl Reader {
    pub fn open(selector: Selector, cursor: bool) -> Result<Self> {
        let (x, screen) = x11rb::connect(None)?;
        let root = x.setup().roots[screen].root;
        ensure!(
            x.setup().image_byte_order == ImageOrder::LSB_FIRST,
            "Unsupported X11 image byte order"
        );
        let (source, region, window) = match selector {
            Selector::Display(m) => (root, (m.x, m.y, m.width, m.height), None),
            Selector::Window(ticket) => {
                // Read the redirected backing pixmap. Cropping the root would
                // also capture other applications covering the selection.
                x.composite_query_version(0, 4)?.reply()?;
                let mask = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
                x.change_window_attributes(ticket.xid, &mask)?.check()?;
                x.composite_redirect_window(ticket.xid, Redirect::AUTOMATIC)?
                    .check()?;
                let pixmap = x.generate_id()?;
                x.composite_name_window_pixmap(ticket.xid, pixmap)?
                    .check()?;
                let g = x.get_geometry(pixmap)?.reply()?;
                selector.check()?;
                (pixmap, (0, 0, g.width, g.height), Some(ticket.xid))
            }
            _ => anyhow::bail!("Expected an X11 source"),
        };
        let cursor = cursor && x.xfixes_query_version(5, 0)?.reply().is_ok();
        Ok(Self {
            x,
            source,
            region,
            cursor,
            root,
            window,
        })
    }

    // XComposite gives a window a new backing pixmap when mapped or
    // resized. The previous pixmap remains readable but freezes in time.
    fn refresh_window(&mut self, window: Window) -> Result<()> {
        let mut remapped = false;
        while let Some(event) = self.x.poll_for_event()? {
            match event {
                Event::DestroyNotify(_) => anyhow::bail!("The selected window closed"),
                Event::MapNotify(_) => remapped = true,
                Event::ConfigureNotify(event)
                    if (event.width, event.height) != (self.region.2, self.region.3) =>
                {
                    remapped = true;
                }
                _ => {}
            }
        }
        if remapped {
            let pixmap = self.x.generate_id()?;
            self.x
                .composite_name_window_pixmap(window, pixmap)?
                .check()?;
            let size = self.x.get_geometry(pixmap)?.reply()?;
            ensure!(
                (size.width, size.height) == (self.region.2, self.region.3),
                "Window size changed. Restart capture"
            );
            self.x.free_pixmap(self.source)?;
            self.source = pixmap;
        }
        Ok(())
    }

    fn window_origin(&self, window: Window, cursor: &GetCursorImageReply) -> Option<(i16, i16)> {
        // XFixes reports the global pointer even if another app covers the
        // XComposite pixmap. Follow the topmost child at the sampled hotspot
        // through any window-manager frames before drawing it.
        let origin = self.x.translate_coordinates(window, self.root, 0, 0).ok()?;
        let mut parent = self.root;
        // Bound the work per frame. If an intervening window disappears or
        // the hierarchy is too deep, omit the cursor and keep recording.
        for _ in 0..16 {
            let hit = self
                .x
                .translate_coordinates(self.root, parent, cursor.x, cursor.y)
                .ok()?
                .reply()
                .ok()?;
            if hit.child == window {
                let pos = origin.reply().ok()?;
                return Some((pos.dst_x, pos.dst_y));
            }
            if hit.child == x11rb::NONE {
                break;
            }
            parent = hit.child;
        }
        None
    }

    pub fn next(&mut self) -> Result<Frame> {
        if let Some(window) = self.window {
            self.refresh_window(window)?;
        }
        let (x, y, w, h) = self.region;
        let reply = self
            .x
            .get_image(ImageFormat::Z_PIXMAP, self.source, x, y, w, h, u32::MAX)?;
        let cursor = self
            .cursor
            .then(|| self.x.xfixes_get_cursor_image())
            .transpose()?;
        let image = reply.reply()?;
        ensure!(
            matches!(image.depth, 24 | 32) && image.data.len() == w as usize * h as usize * 4,
            "Expected 32-bit X11 pixels"
        );
        let mut data = image.data;
        if let Some(cursor) = cursor {
            let cursor = cursor.reply()?;
            let origin = match self.window {
                Some(window) => self.window_origin(window, &cursor),
                None => Some((x, y)),
            };
            if let Some(origin) = origin {
                blend(&mut data, w, origin, &cursor);
            }
        }
        Frame::x11(w, h, data)
    }
}

fn blend(frame: &mut [u8], width: u16, origin: (i16, i16), cursor: &GetCursorImageReply) {
    let x = i32::from(cursor.x) - i32::from(origin.0) - i32::from(cursor.xhot);
    let y = i32::from(cursor.y) - i32::from(origin.1) - i32::from(cursor.yhot);
    let pitch = usize::from(width) * 4;
    for (row, line) in cursor
        .cursor_image
        .chunks(usize::from(cursor.width).max(1))
        .enumerate()
    {
        let Ok(dest_y) = usize::try_from(y + row as i32) else {
            continue;
        };
        let Some(pixels) = frame.get_mut(dest_y * pitch..(dest_y + 1) * pitch) else {
            continue;
        };
        for (col, pixel) in line.iter().enumerate() {
            let Ok(dest_x) = usize::try_from(x + col as i32) else {
                continue;
            };
            let Some(dest) = pixels.get_mut(dest_x * 4..dest_x * 4 + 3) else {
                continue;
            };
            let alpha = 255 - (pixel >> 24);
            for (dst, src) in dest.iter_mut().zip(pixel.to_le_bytes()) {
                *dst = src.saturating_add(((u32::from(*dst) * alpha + 127) / 255) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_is_clipped_to_the_selected_output() {
        let mut frame = vec![40; 16];
        let c = GetCursorImageReply {
            x: 101,
            y: 0,
            xhot: 2,
            width: 2,
            height: 1,
            cursor_image: vec![0xffffffff, 0x80640000],
            ..Default::default()
        };
        blend(&mut frame, 2, (100, 0), &c);
        assert_eq!(&frame[..3], &[20, 20, 120]);
        assert_eq!(&frame[3..], &[40; 13]);
    }
}
