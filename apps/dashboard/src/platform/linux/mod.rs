pub(crate) mod dialogs;
pub(crate) mod frame;
mod instance;
pub(crate) mod microphone;
pub(crate) mod player;
pub(crate) mod preview;
mod shortcuts;

use clipp_protocol::VideoFormat;
use slint::ComponentHandle;

pub(crate) const ENCODERS: [&str; 4] = ["auto", "software", "nvenc", "vaapi"];
pub(crate) const FORMATS: [VideoFormat; 3] =
    [VideoFormat::H264, VideoFormat::Hevc, VideoFormat::Av1];

pub(crate) fn configure(ui: &crate::Dashboard) {
    let store = ui.global::<crate::Store>();
    let system = std::env::var_os("CLIPP_SYSTEM_TITLEBAR").is_some_and(|v| v == "1");
    ui.set_integrated_frame(!system);
    store.set_system_titlebar(system);
    store.set_has_quit_action(true);
    store.set_decoder_name("GStreamer".into());
    store.set_manual_update_help("For source builds, update from the repository. Packaged releases are available in Release notes.".into());
}
