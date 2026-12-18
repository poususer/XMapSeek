use serde::{Deserialize, Serialize};

pub const IPC_VERSION: &str = "1.0.0";

pub type Id = i64;

pub const IPC_COMMAND_NAMES: [&str; 26] = [
    "get_app_info",
    "get_settings",
    "update_settings",
    "list_directories",
    "add_directory",
    "remove_directory",
    "toggle_directory",
    "rescan_directory",
    "list_directory_capsules",
    "list_exclusions",
    "add_exclusion",
    "remove_exclusion",
    "search",
    "get_local_tree",
    "get_outline",
    "copy_branch_markdown",
    "open_file_and_locate",
    "reveal_in_file_manager",
    "get_indexing_status",
    "get_semantic_status",
    "configure_semantic",
    "set_api_key",
    "clear_api_key",
    "download_model",
    "cancel_model_download",
    "test_semantic_connection",
];

pub const IPC_EVENT_NAMES: [&str; 5] = [
    "indexing-progress",
    "files-changed",
    "semantic-progress",
    "model-download-progress",
    "app-notification",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub app_version: String,
    pub ipc_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectoryState {
    Scanning,
    Watching,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    pub id: Id,
    pub path: String,
    pub alias: Option<String>,
    pub enabled: bool,
    pub state: DirectoryState,
    pub file_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capsule {
    pub dir_id: Id,
    pub subdir: String,
    pub display_name: String,
    pub file_count: i64,
    pub excluded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExclusionKind {
    Dir,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exclusion {
    pub id: Id,
    pub dir_id: Id,
    pub kind: ExclusionKind,
    pub rel_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathFilter {
    pub dir_id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchMode {
    Lexical,
    Semantic,
    Hybrid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub mode: SearchMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_filters: Option<Vec<PathFilter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchBy {
    Exact,
    Substring,
    Label,
    Notes,
    FullPinyin,
    Initials,
    Semantic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub file_id: Id,
    pub dir_id: Id,
    pub file_name: String,
    pub rel_path: String,
    pub file_stale: bool,
    pub topic_id: String,
    pub title: String,
    pub title_ranges: Vec<[u32; 2]>,
    pub snippet: String,
    pub labels: Vec<String>,
    pub sheet_title: String,
    pub breadcrumb: Vec<String>,
    pub depth: u32,
    pub matched_by: Vec<MatchBy>,
    pub score: f64,
    pub rank: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileGroup {
    pub file_id: Id,
    pub file_name: String,
    pub rel_path: String,
    pub count: u32,
    pub best_rank: u32,
    pub hits: Vec<Hit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CoverageMode {
    Lexical,
    Hybrid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCoverage {
    pub mode: CoverageMode,
    pub vector_ready: u64,
    pub eligible: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DegradedReason {
    SemanticOff,
    ModelMissing,
    Building,
    Timeout,
    ProviderError,
    PartialCoverage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDegraded {
    pub reason: DegradedReason,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub total: u64,
    pub truncated: bool,
    pub hits: Vec<Hit>,
    pub groups: Vec<FileGroup>,
    pub coverage: SearchCoverage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub degraded: Option<SearchDegraded>,
    pub took_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crumb {
    pub topic_id: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TopicKind {
    Root,
    Attached,
    Detached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub title: String,
    pub notes: String,
    pub labels: Vec<String>,
    pub depth: u32,
    pub has_children: bool,
    pub ordinal: u32,
    pub kind: TopicKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTree {
    pub path: Vec<Crumb>,
    pub parent: Option<TreeNode>,
    pub focus: TreeNode,
    pub siblings: Vec<TreeNode>,
    pub children: Vec<TreeNode>,
    pub file_rev: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineNode {
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub sheet_id: String,
    pub depth: u32,
    pub title: String,
    pub notes: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineSheet {
    pub sheet_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    pub file_id: Id,
    pub file_rev: i64,
    pub sheets: Vec<OutlineSheet>,
    pub nodes: Vec<OutlineNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IndexingState {
    Idle,
    Scanning,
    Indexing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexingStatus {
    pub state: IndexingState,
    pub current: u64,
    pub total: u64,
    pub current_file: Option<String>,
    pub failed_files: u64,
    pub embed_pending: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_notices: Option<Vec<AppNotificationEvent>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyBranchResult {
    pub node_count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocateOutcome {
    Skipped,
    Unsupported,
    Sent,
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipboardOutcome {
    Untouched,
    Restored,
    Changed,
    RestoreFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocateResult {
    pub opened: bool,
    pub locate: LocateOutcome,
    pub clipboard: ClipboardOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelTier {
    Fast,
    Precise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SemanticProvider {
    Off,
    Onnx,
    Ollama,
    Openai,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticConfig {
    pub provider: SemanticProvider,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onnx_tier: Option<ModelTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_consent: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelPackageState {
    Missing,
    Partial,
    Installed,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPackageStatus {
    pub tier: ModelTier,
    pub state: ModelPackageState,
    pub bytes: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticStatus {
    pub config: SemanticConfig,
    pub model_id: Option<String>,
    pub ready: bool,
    pub packages: Vec<ModelPackageStatus>,
    pub has_api_key: bool,
    pub last_error: Option<String>,
    pub vector_ready: u64,
    pub eligible: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelDownloadSource {
    Auto,
    Huggingface,
    HfMirror,
    Modelscope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticConnectionTestResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dim: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub shortcut: String,
    pub locate_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: "Alt+Space".to_string(),
            locate_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexingProgressEvent {
    pub state: IndexingState,
    pub current: u64,
    pub total: u64,
    pub current_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesChangedEvent {
    pub dir_id: Id,
    pub added: u64,
    pub removed: u64,
    pub modified: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticProgressEvent {
    pub vector_ready: u64,
    pub eligible: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelDownloadState {
    Downloading,
    Verifying,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadProgressEvent {
    pub tier: ModelTier,
    pub downloaded: u64,
    pub total: u64,
    pub source: ModelDownloadSource,
    pub state: ModelDownloadState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppNotificationEvent {
    pub level: NotificationLevel,
    pub code: String,
    pub message: String,
}
