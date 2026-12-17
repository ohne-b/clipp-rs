//! DWM can present a resized window before Slint has painted the new frame.
//! Fill only uncovered pixels and leave the normal paint invalidation intact.
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, HDC, ReleaseDC, SRCCOPY, StretchDIBits,
    },
};

// Windows preserves the overlapping screen area during a native resize.
// Express its complement as non-overlapping strips in new client coordinates.
fn strips(old: RECT, new: RECT) -> [[i32; 4]; 4] {
    let w = new.right - new.left;
    let h = new.bottom - new.top;
    let left = (old.left - new.left).clamp(0, w);
    let right = (old.right - new.left).clamp(left, w);
    let top = (old.top - new.top).clamp(0, h);
    let bottom = (old.bottom - new.top).clamp(top, h);
    [
        [0, 0, w, top],
        [0, bottom, w, h - bottom],
        [0, top, left, bottom - top],
        [right, top, w - right, bottom - top],
    ]
}

pub(super) fn resize(hwnd: HWND, old: RECT, new: RECT, color: slint::Color) {
    for strip in strips(old, new) {
        fill(hwnd, strip, color);
    }
}

pub(super) fn fill(hwnd: HWND, [x, y, w, h]: [i32; 4], color: slint::Color) {
    if w <= 0 || h <= 0 {
        return;
    }
    // The parent DC respects WS_CLIPCHILDREN, including the video surface.
    unsafe {
        let dc = GetDC(Some(hwnd));
        if !dc.is_invalid() {
            paint(dc, [x, y, w, h], color);
            ReleaseDC(Some(hwnd), dc);
        }
    }
}

// A GDI solid brush clears alpha. Stretch an opaque BGRA pixel instead.
pub(super) fn paint(dc: HDC, [x, y, w, h]: [i32; 4], color: slint::Color) {
    let pixel = [color.blue(), color.green(), color.red(), 255u8];
    let bitmap = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 1,
            biHeight: 1,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        StretchDIBits(
            dc,
            x,
            y,
            w,
            h,
            0,
            0,
            1,
            1,
            Some(pixel.as_ptr().cast()),
            &bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

#[test]
fn resize_strips_cover_only_new_client_pixels() {
    let new = RECT {
        left: -5,
        top: 2,
        right: 4,
        bottom: 10,
    };
    for (left, top, right, bottom) in [
        (-5, 2, 1, 7),
        (-1, 5, 4, 10),
        (-6, 4, 2, 12),
        (-3, 4, 0, 6),
        (-9, 0, 9, 20),
        (9, 2, 11, 6),
    ] {
        let old = RECT {
            left,
            top,
            right,
            bottom,
        };
        let regions = strips(old, new);
        for x in new.left - 1..=new.right {
            for y in new.top - 1..=new.bottom {
                let inside =
                    |r: RECT| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
                let hits = regions
                    .iter()
                    .filter(|&&[l, t, w, h]| {
                        (l..l + w).contains(&(x - new.left)) && (t..t + h).contains(&(y - new.top))
                    })
                    .count();
                assert_eq!(hits, usize::from(inside(new) && !inside(old)));
            }
        }
    }
}
