mod artwork;
mod crop;
pub use artwork::{artwork_path, icon_path};
pub use crop::{Crop, CropAspect, VideoSize};
pub mod media;
pub mod mixer;
mod model;
#[cfg_attr(unix, path = "paths/unix.rs")]
#[cfg_attr(windows, path = "paths/windows.rs")]
mod paths;
pub use paths::{executable_key, executable_path, local_path, normalized_path};
mod presets;
pub use presets::{GameMode, GamePreset};
mod pipe;
mod quality;
pub use quality::{AudioBitrate, Encoding, VideoFormat};
mod settings;

pub use installation::{installation_in_progress, installed_directory};
pub use model::{
    Choice, Clip, ClipEdit, Command, EditAudio, EditOutput, GAME_PAGE_SIZE, GameSummary, Page,
    Quality, RenderState, RenderStatus, Sources, Status, TrashAction, UpdatePhase, UpdateStatus,
};
#[cfg(unix)]
pub use pipe::runtime_dir;
pub use pipe::{cancel_render, request, scope, serve};
#[cfg(windows)]
pub use pipe::{current_user_sid, verify_pipe_server};
pub use settings::{
    AUTO_GAME, AppTheme, ApplicationAudio, AudioTracks, DEFAULT_SCREENSHOT_HOTKEY,
    MAX_AUDIO_APPLICATIONS, MAX_AUDIO_TRACKS, MAX_REPLAY_SECONDS, Preferences, RecordingOptions,
    ReplayOptions, ReplayShortcut, Settings,
};

pub const MAX_FRAME: usize = 256 * 1024;
pub const MAX_FILTER_GAMES: usize = 128;
pub const MAX_EDIT_TITLE_CHARS: usize = 120;
pub const APPLICATION_AUDIO: &str = "clipp:apps";
pub const MACOS_LOGIN_APPROVAL_NOTICE: &str =
    "Allow clipp-rs in System Settings → General → Login Items & Extensions";
pub const VERSION: u16 = 1;

/// One activation on the private pipe from the recorder to its preview window.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipPreview {
    pub path: std::path::PathBuf,
    pub theme: AppTheme,
    pub muted: bool,
    pub volume: u8,
    /// Optional focus grant from the desktop's GlobalShortcuts portal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activation_token: Option<String>,
}

#[cfg_attr(windows, path = "installation/windows.rs")]
#[cfg_attr(target_os = "linux", path = "installation/linux.rs")]
#[cfg_attr(target_os = "macos", path = "installation/macos.rs")]
pub mod installation;
