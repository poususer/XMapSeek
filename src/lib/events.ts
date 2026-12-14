import type { IndexingState, ModelDownloadSource, ModelTier } from './types';

export type IpcEventName =
  | 'indexing-progress'
  | 'files-changed'
  | 'semantic-progress'
  | 'model-download-progress'
  | 'app-notification';

export const IPC_EVENT_NAMES: readonly IpcEventName[] = [
  'indexing-progress',
  'files-changed',
  'semantic-progress',
  'model-download-progress',
  'app-notification',
] as const;

export interface IndexingProgressEvent {
  state: IndexingState;
  current: number;
  total: number;
  currentFile: string | null;
}

export interface FilesChangedEvent {
  dirId: number;
  added: number;
  removed: number;
  modified: number;
}

export interface SemanticProgressEvent {
  vectorReady: number;
  eligible: number;
}

export type ModelDownloadState = 'downloading' | 'verifying' | 'done' | 'failed';

export interface ModelDownloadProgressEvent {
  tier: ModelTier;
  downloaded: number;
  total: number;
  source: ModelDownloadSource;
  state: ModelDownloadState;
}

export type NotificationLevel = 'info' | 'warn' | 'error';

export interface AppNotificationEvent {
  level: NotificationLevel;
  code: string;
  message: string;
}

export interface IpcEventMap {
  'indexing-progress': IndexingProgressEvent;
  'files-changed': FilesChangedEvent;
  'semantic-progress': SemanticProgressEvent;
  'model-download-progress': ModelDownloadProgressEvent;
  'app-notification': AppNotificationEvent;
}

export type UnlistenFn = () => void;

export type EventHandler<K extends IpcEventName> = (payload: IpcEventMap[K]) => void;

type GenericHandler = (payload: never) => void;

const mockListeners: Partial<Record<IpcEventName, Set<GenericHandler>>> = {};

export function emitMockEvent<K extends IpcEventName>(event: K, payload: IpcEventMap[K]): void {
  const listeners = mockListeners[event];
  if (!listeners) {
    return;
  }
  for (const handler of listeners) {
    (handler as unknown as EventHandler<K>)(payload);
  }
}

export function clearMockEventListeners(): void {
  for (const key of IPC_EVENT_NAMES) {
    mockListeners[key]?.clear();
  }
}

function isTauriRuntime(): boolean {
  if (typeof window === 'undefined') {
    return false;
  }
  return '__TAURI_INTERNALS__' in window;
}

export function shouldUseRealIpc(): boolean {
  const mode = (import.meta as unknown as { env?: Record<string, string | undefined> }).env
    ?.VITE_XMS_IPC;
  if (mode === 'real') {
    return true;
  }
  if (mode === 'mock') {
    return false;
  }
  return isTauriRuntime();
}

export async function subscribeIpcEvent<K extends IpcEventName>(
  event: K,
  handler: EventHandler<K>,
): Promise<UnlistenFn> {
  if (shouldUseRealIpc() && isTauriRuntime()) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<IpcEventMap[K]>(event, (ev) => handler(ev.payload));
  }

  let set = mockListeners[event];
  if (!set) {
    set = new Set<GenericHandler>();
    mockListeners[event] = set;
  }
  const erased = handler as unknown as GenericHandler;
  set.add(erased);
  return () => {
    set?.delete(erased);
  };
}
