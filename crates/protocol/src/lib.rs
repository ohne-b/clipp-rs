mod artwork;
pub use artwork::{artwork_path, icon_path};
pub mod media;
mod model;
mod presets;
pub use presets::{
    GameMode, GamePreset, executable_key, executable_path, local_path, normalized_path,
};
mod pipe;
mod quality;
pub use quality::{AudioBitrate, Encoding, VideoFormat};
mod settings;

pub use installation::{installation_in_progress, installed_directory};
pub use model::{
    Choice, Clip, ClipEdit, Command, EditOutput, GAME_PAGE_SIZE, GameSummary, Page, Quality,
    RenderState, RenderStatus, Sources, Status, TrashAction, UpdatePhase, UpdateStatus,
};
#[cfg(target_os = "linux")]
pub use pipe::runtime_dir;
#[cfg(windows)]
pub use pipe::{current_user_sid, verify_pipe_server};
pub use pipe::{request, scope, serve};
pub use settings::{
    AUTO_GAME, AppTheme, ApplicationAudio, DEFAULT_SCREENSHOT_HOTKEY, Preferences,
    RecordingOptions, Settings,
};

pub const MAX_FRAME: usize = 256 * 1024;
pub const MAX_FILTER_GAMES: usize = 128;
pub const MAX_EDIT_TITLE_CHARS: usize = 120;
pub const APPLICATION_AUDIO: &str = "clipp:apps";
pub const VERSION: u16 = 1;
#[cfg_attr(windows, path = "installation/windows.rs")]
#[cfg_attr(target_os = "linux", path = "installation/linux.rs")]
pub mod installation;
