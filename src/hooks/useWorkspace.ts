import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  subscribeIpcEvent,
  type ModelDownloadProgressEvent,
  type UnlistenFn,
} from '../lib/events';
import { assertIpcMajorCompatible, ipc, isAppError } from '../lib/ipc';
import type {
  AppInfo,
  Capsule,
  Directory,
  Exclusion,
  ExclusionKind,
  Id,
  IndexingStatus,
  ModelDownloadSource,
  ModelTier,
  SemanticConfig,
  SemanticConnectionTestResult,
  SemanticStatus,
  Settings,
} from '../lib/types';
import { errorText, notificationText } from '../utils/labels';
import { pickDirectoryDialog } from '../utils/tauriWindow';
import type { ToastTone } from './useToast';

/** 目录 / 设置 / 索引与语义状态：启动握手 + 5 类实时事件驱动刷新 */
export function useWorkspace(notify: (tone: ToastTone, text: string) => void) {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [versionError, setVersionError] = useState<string | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [directories, setDirectories] = useState<Directory[]>([]);
  const [capsules, setCapsules] = useState<Capsule[]>([]);
  const [exclusions, setExclusions] = useState<Exclusion[]>([]);
  const [indexing, setIndexing] = useState<IndexingStatus | null>(null);
  const [semantic, setSemantic] = useState<SemanticStatus | null>(null);
  const [downloadProgress, setDownloadProgress] = useState<ModelDownloadProgressEvent | null>(null);
  const [downloadingTier, setDownloadingTier] = useState<ModelTier | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [initError, setInitError] = useState<string | null>(null);
  /** 数据发生变化（文件增删改 / 屏蔽变更 / 索引完成）时自增，用来触发重新检索 */
  const [revision, setRevision] = useState(0);

  const notifyRef = useRef(notify);
  notifyRef.current = notify;
  const cancelRequestedRef = useRef(false);
  const shownStartupNoticesRef = useRef(new Set<string>());

  const refreshDirs = useCallback(async () => {
    const [dirs, caps, exs] = await Promise.all([
      ipc.listDirectories(),
      ipc.listDirectoryCapsules(),
      ipc.listExclusions(),
    ]);
    setDirectories(dirs);
    setCapsules(caps);
    setExclusions(exs);
  }, []);

  const surfaceStartupNotices = useCallback((idx: IndexingStatus) => {
    if (!idx.startupNotices || idx.startupNotices.length === 0) return;
    for (const notice of idx.startupNotices) {
      const key = `${notice.code}:${notice.level}`;
      if (shownStartupNoticesRef.current.has(key)) continue;
      shownStartupNoticesRef.current.add(key);
      const tone: ToastTone =
        notice.level === 'info' ? 'ok' : notice.level === 'warn' ? 'warn' : 'error';
      notifyRef.current(tone, notificationText(notice.code));
    }
  }, []);

  const refreshStatus = useCallback(async () => {
    const [idx, sem] = await Promise.all([ipc.getIndexingStatus(), ipc.getSemanticStatus()]);
    setIndexing(idx);
    setSemantic(sem);
    surfaceStartupNotices(idx);
  }, [surfaceStartupNotices]);

  const loadInitial = useCallback(
    async (isAlive: () => boolean) => {
      try {
        setInitError(null);
        const info = await ipc.getAppInfo();
        assertIpcMajorCompatible(info);
        if (!isAlive()) return;
        setAppInfo(info);
        const [s] = await Promise.all([ipc.getSettings(), refreshDirs(), refreshStatus()]);
        if (!isAlive()) return;
        setSettings(s);
        setLoaded(true);
      } catch (err: unknown) {
        if (!isAlive()) return;
        if (isAppError(err) && err.code === 'VERSION_MISMATCH') {
          setVersionError(errorText(err));
          setLoaded(true);
          return;
        }
        const msg = errorText(err);
        setInitError(msg);
        setLoaded(true);
        notifyRef.current('error', msg);
      }
    },
    [refreshDirs, refreshStatus],
  );

  // 启动版本握手与初始数据拉取
  useEffect(() => {
    let alive = true;
    void loadInitial(() => alive);
    return () => {
      alive = false;
    };
  }, [loadInitial]);

  const retryInit = useCallback(async () => {
    await loadInitial(() => true);
  }, [loadInitial]);

  // 订阅全部 5 条实时后端事件
  useEffect(() => {
    let alive = true;
    const offs: UnlistenFn[] = [];
    const pendingBinds: Promise<void>[] = [];
    let refreshTimer: number | null = null;
    let needDirs = false;
    let needStatus = false;
    let lastSemStatusSync = 0;

    const flushRefresh = () => {
      refreshTimer = null;
      if (!alive) return;
      if (needDirs) {
        needDirs = false;
        void refreshDirs().catch(() => undefined);
      }
      if (needStatus) {
        needStatus = false;
        void refreshStatus().catch(() => undefined);
      }
    };

    const scheduleRefresh = (dirs: boolean, status: boolean) => {
      if (dirs) needDirs = true;
      if (status) needStatus = true;
      if (refreshTimer === null) {
        refreshTimer = window.setTimeout(flushRefresh, 50);
      }
    };

    const bind = (p: Promise<UnlistenFn>) => {
      const done = p
        .then((off) => {
          if (alive) offs.push(off);
          else off();
        })
        .catch(() => undefined);
      pendingBinds.push(done);
    };

    bind(
      subscribeIpcEvent('files-changed', () => {
        setRevision((r) => r + 1);
        scheduleRefresh(true, true);
      }),
    );

    bind(
      subscribeIpcEvent('indexing-progress', (e) => {
        setIndexing((prev) =>
          prev
            ? { ...prev, state: e.state, current: e.current, total: e.total, currentFile: e.currentFile }
            : { ...e, failedFiles: 0, embedPending: 0 },
        );
        if (e.state === 'idle') {
          setRevision((r) => r + 1);
          scheduleRefresh(true, true);
        }
      }),
    );

    bind(
      subscribeIpcEvent('semantic-progress', (e) => {
        setSemantic((prev) =>
          prev ? { ...prev, vectorReady: e.vectorReady, eligible: e.eligible } : prev,
        );
        const now = Date.now();
        const finished = e.eligible > 0 && e.vectorReady >= e.eligible;
        if (finished || now - lastSemStatusSync >= 1500) {
          lastSemStatusSync = now;
          void ipc
            .getSemanticStatus()
            .then((sem) => {
              if (alive) setSemantic(sem);
            })
            .catch(() => undefined);
        }
      }),
    );

    bind(
      subscribeIpcEvent('model-download-progress', (e) => {
        setDownloadProgress(e);
        if (e.state === 'done' || e.state === 'failed') {
          setDownloadingTier(null);
          void ipc
            .getSemanticStatus()
            .then((sem) => {
              if (alive) setSemantic(sem);
            })
            .catch(() => undefined);
          if (e.state === 'done') {
            setRevision((r) => r + 1);
            notifyRef.current('ok', '语义模型已安装并校验通过');
          } else if (!cancelRequestedRef.current) {
            notifyRef.current('warn', '模型下载未完成，可稍后从断点续传');
          }
          cancelRequestedRef.current = false;
        }
      }),
    );

    bind(
      subscribeIpcEvent('app-notification', (e) => {
        const tone: ToastTone = e.level === 'info' ? 'ok' : e.level === 'warn' ? 'warn' : 'error';
        notifyRef.current(tone, notificationText(e.code));
        if (
          e.code === 'OFFLINE' ||
          e.code === 'IO_ERROR' ||
          e.code === 'DISK_FULL' ||
          e.code === 'SCANNING_PAUSED' ||
          e.code === 'DB_RECOVERED' ||
          e.code === 'PARSE_FAILED' ||
          e.code === 'UNSUPPORTED_FORMAT' ||
          e.code === 'ARCHIVE_LIMIT' ||
          e.code === 'FILE_IN_USE'
        ) {
          scheduleRefresh(true, true);
        }
      }),
    );

    // 监听就绪后再拉一次状态，确保订阅前发生的启动期通知与错误无遗漏
    void Promise.all(pendingBinds).then(() => {
      if (alive) {
        void refreshStatus().catch(() => undefined);
      }
    });

    return () => {
      alive = false;
      if (refreshTimer !== null) window.clearTimeout(refreshTimer);
      offs.forEach((off) => off());
    };
  }, [refreshDirs, refreshStatus]);

  const run = useCallback(async (fn: () => Promise<unknown>) => {
    try {
      await fn();
      return true;
    } catch (err) {
      notifyRef.current('error', errorText(err));
      return false;
    }
  }, []);

  const updateSettings = useCallback(
    async (next: Settings): Promise<boolean> => {
      if (!settings) return false;
      const prev = settings;
      setSettings(next);
      const ok = await run(async () => {
        const saved = await ipc.updateSettings(next);
        setSettings(saved);
      });
      if (!ok) setSettings(prev);
      return ok;
    },
    [run, settings],
  );

  const setLocateEnabled = useCallback(
    async (locateEnabled: boolean) => {
      if (!settings) return;
      await updateSettings({ ...settings, locateEnabled });
    },
    [settings, updateSettings],
  );

  const toggleDirectory = useCallback(
    async (dirId: Id, enabled: boolean) => {
      setDirectories((ds) => ds.map((d) => (d.id === dirId ? { ...d, enabled } : d)));
      const ok = await run(() => ipc.toggleDirectory(dirId, enabled));
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      if (ok) setRevision((r) => r + 1);
    },
    [refreshDirs, refreshStatus, run],
  );

  const rescanDirectory = useCallback(
    async (dirId: Id) => {
      const ok = await run(() => ipc.rescanDirectory(dirId));
      if (ok) {
        notifyRef.current('ok', '已开始重新扫描目录');
        await refreshDirs().catch(() => undefined);
        await refreshStatus().catch(() => undefined);
      }
    },
    [refreshDirs, refreshStatus, run],
  );

  const retryScan = useCallback(async () => {
    const ok = await run(() => ipc.rescanDirectory(0));
    if (ok) {
      notifyRef.current('ok', '已开始重新扫描目录');
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
    }
  }, [refreshDirs, refreshStatus, run]);

  const confirmResumeScanning = useCallback(async () => {
    const ok = await run(() => ipc.rescanDirectory(0));
    if (ok) {
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      setRevision((r) => r + 1);
      notifyRef.current('ok', '已确认恢复扫描');
    }
  }, [refreshDirs, refreshStatus, run]);

  const removeDirectory = useCallback(
    async (dirId: Id) => {
      const ok = await run(() => ipc.removeDirectory(dirId));
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      if (ok) setRevision((r) => r + 1);
    },
    [refreshDirs, refreshStatus, run],
  );

  const addDirectory = useCallback(
    async (path: string, alias?: string | null) => {
      const trimmed = path.trim();
      if (!trimmed) return false;
      const cleanAlias = alias?.trim() ? alias.trim() : null;
      const ok = await run(() => ipc.addDirectory(trimmed, cleanAlias));
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      if (ok) setRevision((r) => r + 1);
      return ok;
    },
    [refreshDirs, refreshStatus, run],
  );

  const pickAndAddDirectory = useCallback(async (): Promise<boolean> => {
    try {
      const picked = await pickDirectoryDialog();
      if (!picked) return false;
      return await addDirectory(picked);
    } catch (err) {
      notifyRef.current('error', errorText(err));
      return false;
    }
  }, [addDirectory]);

  const addExclusion = useCallback(
    async (dirId: Id, kind: ExclusionKind, relPath: string, displayLabel?: string) => {
      const ok = await run(() => ipc.addExclusion(dirId, kind, relPath));
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      if (ok) {
        setRevision((r) => r + 1);
        notifyRef.current('ok', `已屏蔽${displayLabel ? `「${displayLabel}」` : ''}，可在设置中恢复`);
      }
      return ok;
    },
    [refreshDirs, refreshStatus, run],
  );

  const removeExclusion = useCallback(
    async (exclusionId: Id) => {
      const ok = await run(() => ipc.removeExclusion(exclusionId));
      await refreshDirs().catch(() => undefined);
      await refreshStatus().catch(() => undefined);
      if (ok) {
        setRevision((r) => r + 1);
        notifyRef.current('ok', '已恢复该范围的检索可见性');
      }
      return ok;
    },
    [refreshDirs, refreshStatus, run],
  );

  const configureSemantic = useCallback(async (config: SemanticConfig): Promise<SemanticStatus | null> => {
    try {
      const next = await ipc.configureSemantic(config);
      setSemantic(next);
      setRevision((r) => r + 1);
      if (config.provider === 'openai' && config.cloudConsent === false) {
        notifyRef.current('ok', '已撤销云端发送授权，已停止向云端发送数据');
      }
      return next;
    } catch (err) {
      notifyRef.current('error', errorText(err));
      return null;
    }
  }, []);

  const notifyWarn = useCallback((text: string) => {
    notifyRef.current('warn', text);
  }, []);

  const setApiKey = useCallback(
    async (secret: string): Promise<boolean> => {
      const ok = await run(() => ipc.setApiKey(secret));
      await refreshStatus().catch(() => undefined);
      if (ok) notifyRef.current('ok', 'API 密钥已安全存入系统钥匙串');
      return ok;
    },
    [refreshStatus, run],
  );

  const clearApiKey = useCallback(async (): Promise<boolean> => {
    const ok = await run(() => ipc.clearApiKey());
    await refreshStatus().catch(() => undefined);
    if (ok) notifyRef.current('ok', '已清除系统钥匙串中的 API 密钥');
    return ok;
  }, [refreshStatus, run]);

  const downloadModel = useCallback(
    async (tier: ModelTier, source: ModelDownloadSource): Promise<boolean> => {
      cancelRequestedRef.current = false;
      setDownloadingTier(tier);
      setDownloadProgress({
        tier,
        downloaded: 0,
        total: 0,
        source,
        state: 'downloading',
      });
      try {
        await ipc.downloadModel(tier, source);
        await refreshStatus().catch(() => undefined);
        setRevision((r) => r + 1);
        return true;
      } catch (err) {
        await refreshStatus().catch(() => undefined);
        if (isAppError(err) && err.code === 'CANCELLED') {
          notifyRef.current('warn', '已暂停下载，可随时从断点续传');
          return false;
        }
        notifyRef.current('error', errorText(err));
        return false;
      } finally {
        setDownloadingTier(null);
      }
    },
    [refreshStatus],
  );

  const cancelModelDownload = useCallback(async (): Promise<boolean> => {
    cancelRequestedRef.current = true;
    const ok = await run(() => ipc.cancelModelDownload());
    if (!ok) cancelRequestedRef.current = false;
    return ok;
  }, [run]);

  const testSemanticConnection = useCallback(async (): Promise<SemanticConnectionTestResult | null> => {
    try {
      const res = await ipc.testSemanticConnection();
      await refreshStatus().catch(() => undefined);
      return res;
    } catch (err) {
      notifyRef.current('error', errorText(err));
      return null;
    }
  }, [refreshStatus]);

  return useMemo(
    () => ({
      loaded,
      initError,
      retryInit,
      appInfo,
      versionError,
      settings,
      directories,
      capsules,
      exclusions,
      indexing,
      semantic,
      downloadProgress,
      downloadingTier,
      revision,
      updateSettings,
      setLocateEnabled,
      toggleDirectory,
      rescanDirectory,
      retryScan,
      confirmResumeScanning,
      removeDirectory,
      addDirectory,
      pickAndAddDirectory,
      addExclusion,
      removeExclusion,
      configureSemantic,
      notifyWarn,
      setApiKey,
      clearApiKey,
      downloadModel,
      cancelModelDownload,
      testSemanticConnection,
    }),
    [
      loaded,
      initError,
      retryInit,
      appInfo,
      versionError,
      settings,
      directories,
      capsules,
      exclusions,
      indexing,
      semantic,
      downloadProgress,
      downloadingTier,
      revision,
      updateSettings,
      setLocateEnabled,
      toggleDirectory,
      rescanDirectory,
      retryScan,
      confirmResumeScanning,
      removeDirectory,
      addDirectory,
      pickAndAddDirectory,
      addExclusion,
      removeExclusion,
      configureSemantic,
      notifyWarn,
      setApiKey,
      clearApiKey,
      downloadModel,
      cancelModelDownload,
      testSemanticConnection,
    ],
  );
}

export type Workspace = ReturnType<typeof useWorkspace>;
