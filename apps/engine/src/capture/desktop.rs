use super::Selector;
use anyhow::{Result, bail};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Graphics::Dxgi::{Common::*, CreateDXGIFactory1, IDXGIFactory1},
        System::SystemInformation::OSVERSIONINFOW,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Desktop {
    pub adapter: u32,
    pub output: u32,
    pub rotation: &'static str,
}

pub(super) fn select(target: Selector) -> Result<Option<Desktop>> {
    let Selector::Display(handle) = target else {
        return Ok(None);
    };
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe { RtlGetVersion(&mut version).ok()? };
    for_build(handle, version.dwBuildNumber, lookup)
}

fn for_build(
    handle: usize,
    build: u32,
    resolve: impl FnOnce(usize) -> Result<Desktop>,
) -> Result<Option<Desktop>> {
    if (19045..22000).contains(&build) {
        return resolve(handle).map(Some);
    }
    Ok(None)
}

// Our display list is sorted by position. DXGI indexes outputs separately on each GPU.
fn lookup(handle: usize) -> Result<Desktop> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    for adapter in 0.. {
        let Ok(gpu) = (unsafe { factory.EnumAdapters(adapter) }) else {
            break;
        };
        for output in 0.. {
            let Ok(display) = (unsafe { gpu.EnumOutputs(output) }) else {
                break;
            };
            let desc = unsafe { display.GetDesc()? };
            if desc.AttachedToDesktop.as_bool() && desc.Monitor.0 as usize == handle {
                let rotation = match desc.Rotation {
                    DXGI_MODE_ROTATION_ROTATE90 => ",transpose=clock",
                    DXGI_MODE_ROTATION_ROTATE180 => ",hflip,vflip",
                    DXGI_MODE_ROTATION_ROTATE270 => ",transpose=cclock",
                    _ => "",
                };
                return Ok(Desktop {
                    adapter,
                    output,
                    rotation,
                });
            }
        }
    }
    bail!("Selected display is no longer attached")
}

impl Desktop {
    pub fn source(self, cursor: bool, fps: i32) -> String {
        format!(
            "ddagrab=output_idx={}:draw_mouse={}:framerate={fps}",
            self.output,
            u8::from(cursor)
        )
    }
}
