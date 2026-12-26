use std::fmt::Write;

pub(super) fn append_to(report: &mut String) {
    // Whitelist facts only. Never print environment values or device paths.
    let session = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "Wayland"
    } else if std::env::var_os("DISPLAY").is_some() {
        "X11"
    } else {
        "unknown"
    };
    let _ = writeln!(report, "Linux {} · {session}", std::env::consts::ARCH);
    if gst::init().is_ok() {
        let _ = writeln!(report, "{}", gst::version_string());
        for plugin in ["playbin", "pipewiresrc", "pulsesrc"] {
            let present = gst::ElementFactory::find(plugin).is_some();
            let _ = writeln!(report, "{plugin} available = {present}");
        }
    }
}
