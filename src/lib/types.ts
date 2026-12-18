export const IPC_VERSION = '1.0.0' as const;

export type Id = number;

export type ErrorCode =
  | 'VERSION_MISMATCH'
  | 'INVALID_ARGUMENT'
  | 'NOT_FOUND'
  | 'OUT_OF_SCOPE'
  | 'DIRECTORY_OVERLAP'
  | 'UNSUPPORTED_FORMAT'
  | 'ARCHIVE_LIMIT'
  | 'PARSE_FAILED'
  | 'STALE_FILE'
  | 'CANCELLED'
  | 'BUSY'
  | 'OFFLINE'
  | 'IO_ERROR'
  | 'DISK_FULL'
  | 'TIMEOUT'
  | 'HOTKEY_CONFLICT'
  | 'KEYCHAIN_UNAVAILABLE'
  | 'CONSENT_REQUIRED'
  | 'MODEL_INVALID'
  | 'MODEL_DOWNLOAD_FAILED'
  | 'PROVIDER_ERROR'
  | 'CLIPBOARD_ERROR'
  | 'OPEN_FAILED'
  | 'INTERNAL';

export const ERROR_CODES: readonly ErrorCode[] = [
  'VERSION_MISMATCH',
  'INVALID_ARGUMENT',
  'NOT_FOUND',
  'OUT_OF_SCOPE',
  'DIRECTORY_OVERLAP',
  'UNSUPPORTED_FORMAT',
  'ARCHIVE_LIMIT',
  'PARSE_FAILED',
  'STALE_FILE',
  'CANCELLED',
  'BUSY',
  'OFFLINE',
  'IO_ERROR',
  'DISK_FULL',
  'TIMEOUT',
  'HOTKEY_CONFLICT',
  'KEYCHAIN_UNAVAILABLE',
  'CONSENT_REQUIRED',
  'MODEL_INVALID',
  'MODEL_DOWNLOAD_FAILED',
  'PROVIDER_ERROR',
  'CLIPBOARD_ERROR',
  'OPEN_FAILED',
  'INTERNAL',
] as const;

export interface AppError {
  code: ErrorCode;
  message: string;
  retryable: boolean;
  field?: string;
}

export interface AppInfo {
  appVersion: string;
  ipcVersion: string;
}

export type DirectoryState = 'scanning' | 'watching' | 'offline';

export interface Directory {
  id: Id;
  path: string;
  alias: string | null;
  enabled: boolean;
  state: DirectoryState;
  fileCount: number;
}

export interface Capsule {
  dirId: Id;
  subdir: string;
  displayName: string;
  fileCount: number;
  excluded: boolean;
}

export type ExclusionKind = 'dir' | 'file';

export interface Exclusion {
  id: Id;
  dirId: Id;
  kind: ExclusionKind;
  relPath: string;
}

export interface PathFilter {
  dirId: Id;
  subdir?: string | null;
}

export type SearchMode = 'lexical' | 'semantic' | 'hybrid';

export interface SearchRequest {
  query: string;
  mode: SearchMode;
  limit?: number;
  offset?: number;
  pathFilters?: PathFilter[];
  fileId?: Id;
  requestId?: string;
}

export type MatchBy =
  | 'exact'
  | 'substring'
  | 'label'
  | 'notes'
  | 'fullPinyin'
  | 'initials'
  | 'semantic';

export interface Hit {
  fileId: Id;
  dirId: Id;
  fileName: string;
  relPath: string;
  fileStale: boolean;
  topicId: string;
  title: string;
  titleRanges: [number, number][];
  snippet: string;
  labels: string[];
  sheetTitle: string;
  breadcrumb: string[];
  depth: number;
  matchedBy: MatchBy[];
  score: number;
  rank: number;
}

export interface FileGroup {
  fileId: Id;
  fileName: string;
  relPath: string;
  count: number;
  bestRank: number;
  hits: Hit[];
}

export interface SearchCoverage {
  mode: 'lexical' | 'hybrid';
  vectorReady: number;
  eligible: number;
}

export type DegradedReason =
  | 'semanticOff'
  | 'modelMissing'
  | 'building'
  | 'timeout'
  | 'providerError'
  | 'partialCoverage';

export interface SearchDegraded {
  reason: DegradedReason;
}

export interface SearchResponse {
  total: number;
  truncated: boolean;
  hits: Hit[];
  groups: FileGroup[];
  coverage: SearchCoverage;
  degraded?: SearchDegraded;
  tookMs: number;
}

export interface Crumb {
  topicId: string | null;
  title: string;
}

export type TopicKind = 'root' | 'attached' | 'detached';

export interface TreeNode {
  topicId: string;
  parentTopicId: string | null;
  title: string;
  notes: string;
  labels: string[];
  depth: number;
  hasChildren: boolean;
  ordinal: number;
  kind: TopicKind;
}

export interface LocalTree {
  path: Crumb[];
  parent: TreeNode | null;
  focus: TreeNode;
  siblings: TreeNode[];
  children: TreeNode[];
  fileRev: number;
}

export interface OutlineNode {
  topicId: string;
  parentTopicId: string | null;
  sheetId: string;
  depth: number;
  title: string;
  notes: string;
  labels: string[];
}

export interface OutlineSheet {
  sheetId: string;
  title: string;
}

export interface Outline {
  fileId: Id;
  fileRev: number;
  sheets: OutlineSheet[];
  nodes: OutlineNode[];
}

export type IndexingState = 'idle' | 'scanning' | 'indexing';

export interface IndexingStatus {
  state: IndexingState;
  current: number;
  total: number;
  currentFile: string | null;
  failedFiles: number;
  embedPending: number;
  pausedReason?: string | null;
  lastError?: string | null;
  startupNotices?: {
    level: 'info' | 'warn' | 'error';
    code: string;
    message: string;
  }[] | null;
}

export interface CopyBranchResult {
  nodeCount: number;
  bytes: number;
}

export type LocateOutcome = 'skipped' | 'unsupported' | 'sent' | 'aborted';

export type ClipboardOutcome = 'untouched' | 'restored' | 'changed' | 'restoreFailed';

export interface LocateResult {
  opened: boolean;
  locate: LocateOutcome;
  clipboard: ClipboardOutcome;
  reason?: string;
}

export type ModelTier = 'fast' | 'precise';

export type SemanticProvider = 'off' | 'onnx' | 'ollama' | 'openai';

export interface SemanticConfig {
  provider: SemanticProvider;
  onnxTier?: ModelTier;
  baseUrl?: string;
  model?: string;
  cloudConsent?: boolean;
}

export type ModelPackageState = 'missing' | 'partial' | 'installed' | 'invalid';

export interface ModelPackageStatus {
  tier: ModelTier;
  state: ModelPackageState;
  bytes: number;
  total: number;
}

export interface SemanticStatus {
  config: SemanticConfig;
  modelId: string | null;
  ready: boolean;
  packages: ModelPackageStatus[];
  hasApiKey: boolean;
  lastError: string | null;
  vectorReady: number;
  eligible: number;
}

export type ModelDownloadSource = 'auto' | 'huggingface' | 'hf-mirror' | 'modelscope';

export interface SemanticConnectionTestResult {
  ok: boolean;
  dim?: number;
  latencyMs?: number;
  error?: string;
}

export interface Settings {
  shortcut: string;
  locateEnabled: boolean;
}

export type IpcCommandName =
  | 'get_app_info'
  | 'get_settings'
  | 'update_settings'
  | 'list_directories'
  | 'add_directory'
  | 'remove_directory'
  | 'toggle_directory'
  | 'rescan_directory'
  | 'list_directory_capsules'
  | 'list_exclusions'
  | 'add_exclusion'
  | 'remove_exclusion'
  | 'search'
  | 'get_local_tree'
  | 'get_outline'
  | 'copy_branch_markdown'
  | 'open_file_and_locate'
  | 'reveal_in_file_manager'
  | 'get_indexing_status'
  | 'get_semantic_status'
  | 'configure_semantic'
  | 'set_api_key'
  | 'clear_api_key'
  | 'download_model'
  | 'cancel_model_download'
  | 'test_semantic_connection';

export const IPC_COMMAND_NAMES: readonly IpcCommandName[] = [
  'get_app_info',
  'get_settings',
  'update_settings',
  'list_directories',
  'add_directory',
  'remove_directory',
  'toggle_directory',
  'rescan_directory',
  'list_directory_capsules',
  'list_exclusions',
  'add_exclusion',
  'remove_exclusion',
  'search',
  'get_local_tree',
  'get_outline',
  'copy_branch_markdown',
  'open_file_and_locate',
  'reveal_in_file_manager',
  'get_indexing_status',
  'get_semantic_status',
  'configure_semantic',
  'set_api_key',
  'clear_api_key',
  'download_model',
  'cancel_model_download',
  'test_semantic_connection',
] as const;

export interface IpcClient {
  getAppInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  updateSettings(settings: Settings): Promise<Settings>;
  listDirectories(): Promise<Directory[]>;
  addDirectory(path: string, alias?: string | null): Promise<Directory>;
  removeDirectory(dirId: Id): Promise<void>;
  toggleDirectory(dirId: Id, enabled: boolean): Promise<void>;
  rescanDirectory(dirId: Id): Promise<void>;
  listDirectoryCapsules(dirId?: Id): Promise<Capsule[]>;
  listExclusions(dirId?: Id): Promise<Exclusion[]>;
  addExclusion(dirId: Id, kind: ExclusionKind, relPath: string): Promise<Exclusion>;
  removeExclusion(exclusionId: Id): Promise<void>;
  search(req: SearchRequest): Promise<SearchResponse>;
  getLocalTree(fileId: Id, topicId: string, siblingLimit?: number): Promise<LocalTree>;
  getOutline(fileId: Id): Promise<Outline>;
  copyBranchMarkdown(fileId: Id, topicId: string): Promise<CopyBranchResult>;
  openFileAndLocate(fileId: Id, topicId: string, locate: boolean): Promise<LocateResult>;
  revealInFileManager(fileId: Id): Promise<void>;
  getIndexingStatus(): Promise<IndexingStatus>;
  getSemanticStatus(): Promise<SemanticStatus>;
  configureSemantic(config: SemanticConfig): Promise<SemanticStatus>;
  setApiKey(secret: string): Promise<void>;
  clearApiKey(): Promise<void>;
  downloadModel(tier: ModelTier, source: ModelDownloadSource): Promise<void>;
  cancelModelDownload(): Promise<void>;
  testSemanticConnection(): Promise<SemanticConnectionTestResult>;
}
