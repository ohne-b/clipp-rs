use super::Selector;
use anyhow::{Result, bail, ensure};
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
    for_build(handle, version.dwBuildNumber)
}

// A monitor can move to another output between enumeration and opening the source.
pub(super) fn check(target: Selector, desktop: Option<Desktop>) -> Result<()> {
    target.check()?;
    if let (Selector::Display(handle), Some(expected)) = (target, desktop) {
        ensure!(
            lookup(handle)? == expected,
            "Display layout changed during capture startup"
        );
    }
    Ok(())
}

fn for_build(handle: usize, build: u32) -> Result<Option<Desktop>> {
    if (19045..22000).contains(&build) {
        return lookup(handle).map(Some);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_never_resolves_a_duplication_output() -> Result<()> {
        for build in [22000, 22631, 26100, 26300] {
            assert_eq!(for_build(0, build)?, None);
        }
        Ok(())
    }

    #[test]
    fn disconnected_monitor_never_defaults_to_output_zero() {
        assert!(for_build(0, 19045).is_err());
    }
}
