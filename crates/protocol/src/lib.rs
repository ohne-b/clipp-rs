mod artwork;
pub use artwork::{artwork_path, icon_path};
pub mod media;
mod model;
mod presets;
pub use presets::{GameMode, GamePreset, executable_key, normalized_path};
mod pipe;
mod quality;
pub use quality::{AudioBitrate, Encoding, VideoFormat};
mod settings;

pub use installation::{installation_in_progress, installed_directory};
pub use model::{
    Choice, Clip, ClipEdit, Command, EditOutput, GAME_PAGE_SIZE, GameSummary, Page, Quality,
    RenderState, RenderStatus, Sources, Status, TrashAction, UpdatePhase, UpdateStatus,
};
pub use pipe::{current_user_sid, request, scope, serve, verify_pipe_server};
pub use settings::{
    AUTO_GAME, AppTheme, ApplicationAudio, DEFAULT_SCREENSHOT_HOTKEY, Preferences,
    RecordingOptions, Settings,
};

pub const MAX_FRAME: usize = 256 * 1024;
pub const MAX_FILTER_GAMES: usize = 128;
pub const MAX_EDIT_TITLE_CHARS: usize = 120;
pub const APPLICATION_AUDIO: &str = "clipp:apps";
pub const VERSION: u16 = 1;
pub mod installation;
