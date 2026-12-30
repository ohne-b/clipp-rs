use crate::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    #[serde(default)]
    pub favorite: bool,
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    pub thumbnail: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_icon: Option<PathBuf>,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub bookmarks_ms: Vec<u64>,
    pub kind: String,
    pub duration_ms: u64,
    pub created_ms: u64,
    pub bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub clips: Vec<Clip>,
    pub total: u64,
    #[serde(default)]
    pub games: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameSummary {
    pub name: String,
    pub count: u64,
    pub icon: Option<PathBuf>,
    pub thumbnail: Option<PathBuf>,
}

pub const GAME_PAGE_SIZE: usize = 128;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Sources {
    pub targets: Vec<Choice>,
    pub desktop_audio: Vec<Choice>,
    pub microphones: Vec<Choice>,
    #[serde(default)]
    pub audio_applications: Vec<Choice>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub game_presets: Option<Vec<crate::GamePreset>>,
    #[serde(default)]
    pub preferences: Option<crate::Preferences>,
    #[serde(default)]
    pub replay_options: Option<crate::ReplayOptions>,
    pub pid: u32,
    pub settings: Settings,
    #[serde(default)]
    pub recording_options: Option<crate::RecordingOptions>,
    #[serde(default)]
    pub encoding: Option<crate::Encoding>,
    pub capture: Value,
    pub last_event: String,
    pub library_revision: u64,
    pub jobs: u32,
    #[serde(default)]
    pub render: Option<RenderStatus>,
    #[serde(default)]
    pub update: UpdateStatus,
    #[serde(default)]
    pub screenshot_hotkey: Option<String>,
    #[serde(default)]
    pub preview_hotkey: Option<String>,
    #[serde(default)]
    pub discord_presence: Option<bool>,
    #[serde(default)]
    pub discord_game: Option<bool>,
    #[serde(default)]
    pub start_clips_muted: Option<bool>,
    #[serde(default)]
    pub playback_volume: Option<u8>,
    #[serde(default)]
    pub theme: Option<crate::AppTheme>,
    #[serde(default)]
    pub dashboard_hardware_acceleration: Option<bool>,
    #[serde(default)]
    pub trash_retention_days: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Installing,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub version: Option<String>,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub message: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub can_install: bool,
    pub auto_check: bool,
    pub allow_prereleases: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashAction {
    Move(Vec<String>),
    Restore(Vec<String>),
    Delete(Vec<String>),
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    #[cfg(unix)]
    Quit,
    #[cfg(target_os = "linux")]
    ForgetDisplay,
    /// Only sent from the source picker. Connecting and listing never prompt.
    #[cfg(target_os = "macos")]
    RequestCaptureAccess,
    #[cfg(unix)]
    SetStartAtLogin {
        enabled: bool,
    },
    TrashBatch {
        action: TrashAction,
    },
    Browse {
        trashed: bool,
        offset: u32,
        limit: u32,
        query: String,
        kind: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        game: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        games: Vec<String>,
        oldest_first: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        largest_first: bool,
    },
    Games {
        query: String,
        offset: u32,
        limit: u32,
    },
    Favorite {
        id: String,
        enabled: bool,
    },
    GameNames {
        trashed: bool,
        after: String,
    },
    SaveGamePreset {
        preset: Box<crate::GamePreset>,
    },
    RemoveGamePreset {
        executable: PathBuf,
    },
    RegisterGame {
        path: PathBuf,
        name: String,
    },
    Status,
    CheckForUpdates,
    SetUpdateChannel {
        allow_prereleases: bool,
    },
    SetAutoUpdateCheck {
        enabled: bool,
    },
    DownloadUpdate,
    CancelUpdate,
    InstallUpdate,
    Sources,
    Detail {
        id: String,
    },
    List {
        trashed: bool,
        offset: u32,
        limit: u32,
    },
    Configure {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_target: Option<String>,
        settings: Box<Settings>,
    },
    Save {
        seconds: u32,
    },
    StartSession {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_target: Option<String>,
    },
    StopSession,
    Bookmark,
    Screenshot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_target: Option<String>,
    },
    Purge {
        id: String,
    },
    Import {
        path: PathBuf,
    },
    Render {
        edit: Box<ClipEdit>,
    },
    CancelRender {
        token: u64,
    },
    Export {
        id: String,
        path: PathBuf,
    },
    Trash {
        id: String,
    },
    Restore {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEdit {
    pub id: String,
    pub start_us: u64,
    pub end_us: u64,
    /// None explicitly drops all audio.
    pub audio: Option<EditAudio>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<crate::Crop>,
    pub quality: Quality,
    pub limit_mb: Option<u32>,
    pub output: EditOutput,
    /// Master, optional system group, isolated tracks. Muted faders send zero.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditAudio {
    All,
    /// Keep the original zero-based audio stream index on the wire.
    #[serde(untagged)]
    Track(u8),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    High,
    Balanced,
    Compact,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditOutput {
    Library { title: String },
    Export { path: PathBuf },
    Audio { path: PathBuf },
    Clipboard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderStatus {
    pub token: u64,
    pub state: RenderState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderState {
    Idle,
    Running(u8),
    Saved(String),
    Exported,
    Clipboard(PathBuf),
    Cancelled,
    Failed(String),
}
