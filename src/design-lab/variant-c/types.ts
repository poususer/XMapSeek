import type { Id } from '../../lib/types';

export type ResultViewMode = 'grouped' | 'flat';

export type StageTab = 'branch' | 'outline';

export type DrawerTab = 'library' | 'semantic' | 'preferences';

export interface ActiveSelection {
  fileId: Id;
  fileName: string;
  relPath: string;
  topicId: string;
  fileStale?: boolean;
}

export interface ToastItem {
  id: string;
  tone: 'success' | 'info' | 'warn' | 'error';
  message: string;
}

export interface DownloadProgressView {
  tier: 'fast' | 'precise';
  downloaded: number;
  total: number;
  state: 'downloading' | 'verifying' | 'done' | 'failed';
}
