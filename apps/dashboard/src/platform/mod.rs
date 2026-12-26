pub(crate) mod client;
pub(crate) mod clipboard;
pub(crate) mod filmstrip;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{ENCODERS, FORMATS, configure, dialogs, frame, microphone, player, preview};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{
    ComApartment, ENCODERS, FORMATS, configure, dialogs, frame, microphone, player, preview,
};

#[derive(Clone, Copy)]
pub(crate) struct PreviewPosition {
    pub progress: f32,
    pub muted: bool,
}
