import { invoke } from '@tauri-apps/api/core';
import { shouldUseRealIpc } from './events';
import {
  IPC_VERSION,
  type AppError,
  type AppInfo,
  type Capsule,
  type CopyBranchResult,
  type Directory,
  type Exclusion,
  type Id,
  type IndexingStatus,
  type IpcClient,
  type LocalTree,
  type LocateResult,
  type ModelDownloadSource,
  type ModelTier,
  type Outline,
  type SearchRequest,
  type SearchResponse,
  type SemanticConfig,
  type SemanticConnectionTestResult,
  type SemanticStatus,
  type Settings,
} from './types';

export function isAppError(err: unknown): err is AppError {
  if (typeof err !== 'object' || err === null) return false;
  const c = err as Record<string, unknown>;
  return (
    typeof c.code === 'string' && typeof c.message === 'string' && typeof c.retryable === 'boolean'
  );
}

export function createAppError(
  code: AppError['code'],
  message: string,
  retryable = false,
  field?: string,
): AppError {
  return field !== undefined ? { code, message, retryable, field } : { code, message, retryable };
}

function normalizeIpcError(err: unknown): AppError {
  if (isAppError(err)) return err;
  if (typeof err === 'string') {
    try {
      const parsed: unknown = JSON.parse(err);
      if (isAppError(parsed)) return parsed;
    } catch {
      return createAppError('INTERNAL', err);
    }
    return createAppError('INTERNAL', err);
  }
  if (err instanceof Error) return createAppError('INTERNAL', err.message);
  return createAppError('INTERNAL', 'Unknown IPC error');
}

async function callInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    throw normalizeIpcError(err);
  }
}

export function assertIpcMajorCompatible(info: AppInfo): void {
  const expectedMajor = IPC_VERSION.split('.')[0];
  const actualMajor = info.ipcVersion.split('.')[0];
  if (expectedMajor !== actualMajor) {
    throw createAppError(
      'VERSION_MISMATCH',
      `IPC major version mismatch: expected ${IPC_VERSION}, got ${info.ipcVersion}`,
    );
  }
}

export const realIpc: IpcClient = {
  getAppInfo: () => callInvoke<AppInfo>('get_app_info'),
  getSettings: () => callInvoke<Settings>('get_settings'),
  updateSettings: (settings) => callInvoke<Settings>('update_settings', { settings }),
  listDirectories: () => callInvoke<Directory[]>('list_directories'),
  addDirectory: (path, alias) => callInvoke<Directory>('add_directory', { path, alias }),
  removeDirectory: (dirId) => callInvoke<void>('remove_directory', { dirId }),
  toggleDirectory: (dirId, enabled) => callInvoke<void>('toggle_directory', { dirId, enabled }),
  rescanDirectory: (dirId) => callInvoke<void>('rescan_directory', { dirId }),
  listDirectoryCapsules: (dirId) => callInvoke<Capsule[]>('list_directory_capsules', { dirId }),
  listExclusions: (dirId) => callInvoke<Exclusion[]>('list_exclusions', { dirId }),
  addExclusion: (dirId, kind, relPath) =>
    callInvoke<Exclusion>('add_exclusion', { dirId, kind, relPath }),
  removeExclusion: (exclusionId) => callInvoke<void>('remove_exclusion', { exclusionId }),
  search: (req: SearchRequest) => callInvoke<SearchResponse>('search', { req }),
  getLocalTree: (fileId: Id, topicId: string, siblingLimit?: number) =>
    callInvoke<LocalTree>('get_local_tree', { fileId, topicId, siblingLimit }),
  getOutline: (fileId: Id) => callInvoke<Outline>('get_outline', { fileId }),
  copyBranchMarkdown: (fileId: Id, topicId: string) =>
    callInvoke<CopyBranchResult>('copy_branch_markdown', { fileId, topicId }),
  openFileAndLocate: (fileId: Id, topicId: string, locate: boolean) =>
    callInvoke<LocateResult>('open_file_and_locate', { fileId, topicId, locate }),
  revealInFileManager: (fileId: Id) => callInvoke<void>('reveal_in_file_manager', { fileId }),
  getIndexingStatus: () => callInvoke<IndexingStatus>('get_indexing_status'),
  getSemanticStatus: () => callInvoke<SemanticStatus>('get_semantic_status'),
  configureSemantic: (config: SemanticConfig) =>
    callInvoke<SemanticStatus>('configure_semantic', { config }),
  setApiKey: (secret: string) => callInvoke<void>('set_api_key', { secret }),
  clearApiKey: () => callInvoke<void>('clear_api_key'),
  downloadModel: (tier: ModelTier, source: ModelDownloadSource) =>
    callInvoke<void>('download_model', { tier, source }),
  cancelModelDownload: () => callInvoke<void>('cancel_model_download'),
  testSemanticConnection: () =>
    callInvoke<SemanticConnectionTestResult>('test_semantic_connection'),
};

// 仅在浏览器预览/非 Tauri 环境按需加载 mock，避免将其打入桌面端首屏主包
let mockClientPromise: Promise<IpcClient> | null = null;
function loadMockIpc(): Promise<IpcClient> {
  if (!mockClientPromise) {
    mockClientPromise = import('./ipc.mock').then((m) => m.mockIpc);
  }
  return mockClientPromise;
}

export const ipc: IpcClient = new Proxy({} as IpcClient, {
  get(_target, prop: keyof IpcClient) {
    return (...args: unknown[]) => {
      if (shouldUseRealIpc()) {
        return (realIpc[prop] as (...a: unknown[]) => Promise<unknown>)(...args);
      }
      return loadMockIpc().then((client) =>
        (client[prop] as (...a: unknown[]) => Promise<unknown>)(...args),
      );
    };
  },
});
