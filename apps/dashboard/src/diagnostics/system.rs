use std::{fmt::Write, mem::size_of_val};
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::{Dxgi::*, Gdi::*},
        System::{Registry::*, SystemInformation::*},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::IsUserAnAdmin,
        },
    },
    core::{Interface, PCWSTR, w},
};

// Read only fixed machine values. Never include device paths or monitor names.
fn machine_string(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = size_of_val(&buffer) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
    }
    Some(label(&buffer))
}

fn label(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
        .trim()
        .replace(char::is_control, " ")
}

pub(super) fn append_to(report: &mut String) {
    let version = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let build =
        machine_string(version, w!("CurrentBuildNumber")).unwrap_or_else(|| "unknown".into());
    let release = machine_string(version, w!("DisplayVersion")).unwrap_or_default();
    let mut revision = 0u32;
    let mut bytes = size_of_val(&revision) as u32;
    let suffix = if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            version,
            w!("UBR"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut revision).cast()),
            Some(&mut bytes),
        )
    }
    .is_ok()
    {
        format!(".{revision}")
    } else {
        String::new()
    };
    let _ = writeln!(report, "\nWindows {release} (build {build}{suffix})");
    let _ = writeln!(report, "App elevated: {}", unsafe {
        IsUserAnAdmin().as_bool()
    });
    if let Some(cpu) = machine_string(
        w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
        w!("ProcessorNameString"),
    ) {
        let _ = writeln!(report, "CPU: {cpu}");
    }
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
        let _ = writeln!(
            report,
            "RAM: {:.1} GiB",
            memory.ullTotalPhys as f64 / 1073741824.0
        );
    }
    if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
        for index in 0..32 {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
                break;
            };
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let _ = writeln!(
                report,
                "GPU: {} ({} MiB dedicated)",
                label(&desc.Description),
                desc.DedicatedVideoMemory >> 20
            );
            if let Ok(v) = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) } {
                let _ = writeln!(
                    report,
                    "Driver: {}.{}.{}.{}",
                    v >> 48,
                    v >> 32 & 65535,
                    v >> 16 & 65535,
                    v & 65535
                );
            }
        }
    }
    // EnumDisplayMonitors invokes the callback synchronously on this thread.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor),
            LPARAM(std::ptr::from_mut(report) as isize),
        );
    }
}

unsafe extern "system" fn monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    let report = unsafe { &mut *(data.0 as *mut String) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) }.as_bool() {
        let r = info.monitorInfo.rcMonitor;
        let primary = if info.monitorInfo.dwFlags & 1 != 0 {
            " (primary)"
        } else {
            ""
        };
        let _ = write!(
            report,
            "Display{primary}: {}x{} at {}, {}",
            r.right - r.left,
            r.bottom - r.top,
            r.left,
            r.top
        );
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if unsafe {
            EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
        }
        .as_bool()
            && mode.dmDisplayFrequency > 1
        {
            let _ = write!(report, ", {} Hz", mode.dmDisplayFrequency);
        }
        let (mut x, mut y) = (0, 0);
        if unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() {
            let _ = write!(report, ", {:.0}%", x as f64 * 100.0 / 96.0);
        }
        report.push('\n');
    }
    true.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hardware_labels_stop_at_nul_and_cannot_add_lines() {
        assert_eq!(
            label(&" Device\nA \0private".encode_utf16().collect::<Vec<_>>()),
            "Device A"
        );
    }
    #[test]
    fn reads_local_system_without_device_paths() {
        let mut report = String::new();
        append_to(&mut report);
        assert!(report.contains("Windows ") && report.contains("App elevated:"));
        assert!(!report.contains(r"\\.\DISPLAY"));
    }
}
