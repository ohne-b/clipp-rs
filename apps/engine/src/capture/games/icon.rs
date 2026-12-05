use sha2::{Digest, Sha256};
use std::{
    fs, io,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr, slice,
};
use windows_sys::Win32::{
    Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GdiFlush, SelectObject,
    },
    UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, PrivateExtractIconsW},
};

const SIZE: i32 = 128;

fn artwork_path(root: &Path, name: &str) -> PathBuf {
    root.join("game-icons")
        .join(format!("{:x}-128.png", Sha256::digest(name.as_bytes())))
}

pub(crate) fn icon_path(root: &Path, name: &str) -> PathBuf {
    let artwork = artwork_path(root, name);
    if artwork.is_file() {
        return artwork;
    }

    root.join("game-icons")
        .join(format!("{:x}.png", Sha256::digest(name.as_bytes())))
}

pub(super) fn cache(root: &Path, name: &str, exe: &Path) -> anyhow::Result<()> {
    let target = artwork_path(root, name);
    if target.is_file() {
        return Ok(());
    }
    let rgba = pixels(exe).ok_or_else(io::Error::last_os_error)?;
    let dir = target.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut staging = tempfile::NamedTempFile::new_in(dir)?;
    let mut png = png::Encoder::new(staging.as_file_mut(), SIZE as u32, SIZE as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    staging.persist_noclobber(target)?;
    Ok(())
}

fn pixels(exe: &Path) -> Option<Vec<u8>> {
    let wide: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut icon = ptr::null_mut();
        if PrivateExtractIconsW(
            wide.as_ptr(),
            0,
            SIZE,
            SIZE,
            &mut icon,
            ptr::null_mut(),
            1,
            0,
        ) != 1
            || icon.is_null()
        {
            return None;
        }
        let dc = CreateCompatibleDC(ptr::null_mut());
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        let result = if dc.is_null() || bitmap.is_null() {
            None
        } else {
            let old = SelectObject(dc, bitmap);
            let render = |bg: u8| {
                ptr::write_bytes(bits.cast::<u8>(), bg, (SIZE * SIZE * 4) as usize);
                let ok = DrawIconEx(dc, 0, 0, icon, SIZE, SIZE, 0, ptr::null_mut(), DI_NORMAL) != 0;
                GdiFlush();
                ok.then(|| {
                    slice::from_raw_parts(bits.cast::<u8>(), (SIZE * SIZE * 4) as usize).to_vec()
                })
            };
            // Compositing over black and white recovers alpha for both ARGB and older masked icons.
            let result = render(0).zip(render(255)).map(|(mut black, white)| {
                for (p, w) in black.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
                    let alpha = 255 - w[0].saturating_sub(p[0]);
                    p.swap(0, 2);
                    for c in &mut p[..3] {
                        *c = ((u32::from(*c) * 255) / u32::from(alpha.max(1))).min(255) as u8;
                    }
                    p[3] = alpha;
                }
                black
            });
            SelectObject(dc, old);
            result
        };
        DeleteObject(bitmap);
        DeleteDC(dc);
        DestroyIcon(icon);
        result
    }
}
