import { useCallback, useEffect, useRef, useState } from 'react';
import { getIpcClient } from '../../../lib/ipc';
import { shouldUseRealIpc, subscribeIpcEvent } from '../../../lib/events';
import type {
  Capsule,
  Directory,
  Exclusion,
  Hit,
  Id,
  IndexingStatus,
  LocalTree,
  ModelDownloadSource,
  ModelTier,
  Outline,
  PathFilter,
  SearchMode,
  SearchResponse,
  SemanticConfig,
  SemanticConnectionTestResult,
  SemanticStatus,
  Settings,
} from '../../../lib/types';
import {
  formatAppNotification,
  formatCopySuccess,
  formatFriendlyError,
  formatLocateFeedback,
} from '../i18n';
import type {
  ActiveSelection,
  DownloadProgressView,
  ResultViewMode,
  StageTab,
  ToastItem,
} from '../types';

export interface SelectedCapsuleFilter {
  dirId: Id;
  subdir: string;
  displayName: string;
}

export function useXMapSeek() {
  const [query, setQuery] = useState<string>(() => (shouldUseRealIpc() ? '' : '索引'));
  const [searchMode, setSearchMode] = useState<SearchMode>('hybrid');
  const [viewMode, setViewMode] = useState<ResultViewMode>('grouped');
  const [stageTab, setStageTab] = useState<StageTab>('branch');

  const [directories, setDirectories] = useState<Directory[]>([]);
  const [capsules, setCapsules] = useState<Capsule[]>([]);
  const [exclusions, setExclusions] = useState<Exclusion[]>([]);
  const [selectedCapsule, setSelectedCapsule] = useState<SelectedCapsuleFilter | null>(null);

  const [indexingStatus, setIndexingStatus] = useState<IndexingStatus>({
    state: 'idle',
    current: 0,
    total: 0,
    currentFile: null,
    failedFiles: 0,
    embedPending: 0,
  });
  const [semanticStatus, setSemanticStatus] = useState<SemanticStatus | null>(null);
  const [settings, setSettings] = useState<Settings>({
    shortcut: 'Alt+Space',
    locateEnabled: false,
  });
  const [downloadProgress, setDownloadProgress] = useState<DownloadProgressView | null>(null);

  const [searchResponse, setSearchResponse] = useState<SearchResponse | null>(null);
  const [searching, setSearching] = useState(false);

  const [selection, setSelection] = useState<ActiveSelection | null>(null);
  const [localTree, setLocalTree] = useState<LocalTree | null>(null);
  const [loadingTree, setLoadingTree] = useState(false);
  const [outline, setOutline] = useState<Outline | null>(null);
  const [loadingOutline, setLoadingOutline] = useState(false);

  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [refreshTick, setRefreshTick] = useState(0);

  const searchSeqRef = useRef(0);
  const treeSeqRef = useRef(0);
  const outlineSeqRef = useRef(0);

  const pushToast = useCallback((tone: ToastItem['tone'], message: string) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-2), { id, tone, message }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 3400);
  }, []);

  const refreshWorkspaceMeta = useCallback(async () => {
    const client = getIpcClient();
    try {
      const [dirs, caps, exs, idx, sem, cfg] = await Promise.all([
        client.listDirectories(),
        client.listDirectoryCapsules(),
        client.listExclusions(),
        client.getIndexingStatus(),
        client.getSemanticStatus(),
        client.getSettings(),
      ]);
      setDirectories(dirs);
      setCapsules(caps);
      setExclusions(exs);
      setIndexingStatus(idx);
      setSemanticStatus(sem);
      setSettings(cfg);
    } catch (err) {
      pushToast('error', formatFriendlyError(err));
    }
  }, [pushToast]);

  useEffect(() => {
    void refreshWorkspaceMeta();
  }, [refreshWorkspaceMeta]);

  useEffect(() => {
    let disposed = false;
    const unsubs: (() => void)[] = [];

    const bind = async () => {
      const u1 = await subscribeIpcEvent('indexing-progress', (ev) => {
        if (disposed) return;
        setIndexingStatus((prev) => ({
          ...prev,
          state: ev.state,
          current: ev.current,
          total: ev.total,
          currentFile: ev.currentFile,
        }));
      });
      const u2 = await subscribeIpcEvent('files-changed', () => {
        if (disposed) return;
        void refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
      });
      const u3 = await subscribeIpcEvent('semantic-progress', (ev) => {
        if (disposed) return;
        setSemanticStatus((prev) =>
          prev
            ? {
                ...prev,
                vectorReady: ev.vectorReady,
                eligible: ev.eligible,
              }
            : prev,
        );
      });
      const u4 = await subscribeIpcEvent('model-download-progress', (ev) => {
        if (disposed) return;
        setDownloadProgress({
          tier: ev.tier,
          downloaded: ev.downloaded,
          total: ev.total,
          state: ev.state,
        });
        if (ev.state === 'done' || ev.state === 'failed') {
          void refreshWorkspaceMeta();
          window.setTimeout(() => {
            if (!disposed) setDownloadProgress(null);
          }, 1600);
        }
      });
      const u5 = await subscribeIpcEvent('app-notification', (ev) => {
        if (disposed) return;
        const tone = ev.level === 'error' ? 'error' : ev.level === 'warn' ? 'warn' : 'info';
        pushToast(tone, formatAppNotification(ev.code));
      });
      if (disposed) {
        u1();
        u2();
        u3();
        u4();
        u5();
      } else {
        unsubs.push(u1, u2, u3, u4, u5);
      }
    };

    void bind();
    return () => {
      disposed = true;
      for (const unsub of unsubs) unsub();
    };
  }, [pushToast, refreshWorkspaceMeta]);

  // Execute search on query / mode / capsule / file refresh changes
  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed) {
      searchSeqRef.current += 1;
      setSearchResponse(null);
      setSearching(false);
      return;
    }

    const seq = ++searchSeqRef.current;
    setSearching(true);

    const timer = window.setTimeout(async () => {
      const client = getIpcClient();
      const pathFilters: PathFilter[] | undefined = selectedCapsule
        ? [{ dirId: selectedCapsule.dirId, subdir: selectedCapsule.subdir }]
        : undefined;
      try {
        const res = await client.search({
          query: trimmed,
          mode: searchMode,
          limit: 80,
          pathFilters,
          requestId: `vc-${seq}`,
        });
        if (searchSeqRef.current !== seq) return;
        setSearchResponse(res);
        setSearching(false);

        setSelection((prev) => {
          const firstHit = res.hits[0];
          if (!firstHit) return null;
          if (
            prev &&
            res.hits.some((h) => h.fileId === prev.fileId && h.topicId === prev.topicId)
          ) {
            return prev;
          }
          return {
            fileId: firstHit.fileId,
            fileName: firstHit.fileName,
            relPath: firstHit.relPath,
            topicId: firstHit.topicId,
            fileStale: firstHit.fileStale,
          };
        });
      } catch (err) {
        if (searchSeqRef.current !== seq) return;
        setSearching(false);
        pushToast('error', formatFriendlyError(err));
      }
    }, 110);

    return () => window.clearTimeout(timer);
  }, [query, searchMode, selectedCapsule, refreshTick, pushToast]);

  // Load LocalTree whenever selection changes
  useEffect(() => {
    if (!selection) {
      setLocalTree(null);
      setLoadingTree(false);
      return;
    }
    const seq = ++treeSeqRef.current;
    setLoadingTree(true);
    const client = getIpcClient();
    void client
      .getLocalTree(selection.fileId, selection.topicId, 8)
      .then((tree) => {
        if (treeSeqRef.current !== seq) return;
        setLocalTree(tree);
        setLoadingTree(false);
      })
      .catch((err) => {
        if (treeSeqRef.current !== seq) return;
        setLoadingTree(false);
        setLocalTree(null);
        pushToast('error', formatFriendlyError(err));
      });
  }, [selection, refreshTick, pushToast]);

  // Load Outline when Outline tab is active or fileId changes while on Outline
  useEffect(() => {
    if (!selection || stageTab !== 'outline') {
      return;
    }
    const seq = ++outlineSeqRef.current;
    setLoadingOutline(true);
    const client = getIpcClient();
    void client
      .getOutline(selection.fileId)
      .then((data) => {
        if (outlineSeqRef.current !== seq) return;
        setOutline(data);
        setLoadingOutline(false);
      })
      .catch((err) => {
        if (outlineSeqRef.current !== seq) return;
        setLoadingOutline(false);
        pushToast('error', formatFriendlyError(err));
      });
  }, [selection?.fileId, stageTab, refreshTick, pushToast]);

  const selectHit = useCallback((hit: Hit) => {
    setSelection({
      fileId: hit.fileId,
      fileName: hit.fileName,
      relPath: hit.relPath,
      topicId: hit.topicId,
      fileStale: hit.fileStale,
    });
  }, []);

  const focusTopicInCurrentFile = useCallback((topicId: string) => {
    setSelection((prev) => (prev ? { ...prev, topicId } : prev));
  }, []);

  const copyCurrentBranch = useCallback(async () => {
    if (!selection) return;
    try {
      const res = await getIpcClient().copyBranchMarkdown(selection.fileId, selection.topicId);
      pushToast('success', formatCopySuccess(res));
    } catch (err) {
      pushToast('error', formatFriendlyError(err));
    }
  }, [selection, pushToast]);

  const openCurrentInXMind = useCallback(
    async (locate: boolean) => {
      if (!selection) return;
      try {
        const res = await getIpcClient().openFileAndLocate(
          selection.fileId,
          selection.topicId,
          locate,
        );
        const feedback = formatLocateFeedback(res);
        pushToast(feedback.tone, feedback.text);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [selection, pushToast],
  );

  const toggleLocatePreference = useCallback(
    async (nextLocate: boolean) => {
      try {
        const updated = await getIpcClient().updateSettings({
          ...settings,
          locateEnabled: nextLocate,
        });
        setSettings(updated);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [settings, pushToast],
  );

  const updateShortcut = useCallback(
    async (shortcut: string) => {
      try {
        const updated = await getIpcClient().updateSettings({
          ...settings,
          shortcut,
        });
        setSettings(updated);
        pushToast('success', `全局唤起快捷键已更新为 ${updated.shortcut}`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [settings, pushToast],
  );

  const excludeCapsule = useCallback(
    async (capsule: Capsule) => {
      if (!capsule.subdir) {
        pushToast('info', '根目录散落文件不支持作为整体屏蔽，请屏蔽具体子目录。');
        return;
      }
      try {
        await getIpcClient().addExclusion(capsule.dirId, 'dir', capsule.subdir);
        if (
          selectedCapsule &&
          selectedCapsule.dirId === capsule.dirId &&
          selectedCapsule.subdir === capsule.subdir
        ) {
          setSelectedCapsule(null);
        }
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('info', `已屏蔽「${capsule.displayName}」，可随时右键恢复`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [selectedCapsule, refreshWorkspaceMeta, pushToast],
  );

  const restoreCapsule = useCallback(
    async (capsule: Capsule) => {
      const target = exclusions.find(
        (ex) =>
          ex.dirId === capsule.dirId &&
          ex.kind === 'dir' &&
          ex.relPath.toLowerCase() === capsule.subdir.toLowerCase(),
      );
      if (!target) {
        await refreshWorkspaceMeta();
        return;
      }
      try {
        await getIpcClient().removeExclusion(target.id);
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('success', `已恢复目录「${capsule.displayName}」参与检索`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [exclusions, refreshWorkspaceMeta, pushToast],
  );

  const removeExclusionById = useCallback(
    async (exclusionId: Id, label: string) => {
      try {
        await getIpcClient().removeExclusion(exclusionId);
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('success', `已恢复「${label}」参与检索`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const addDirectory = useCallback(
    async (path: string, alias?: string) => {
      try {
        const dir = await getIpcClient().addDirectory(path, alias?.trim() || null);
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('success', `已接入目录「${dir.alias || dir.path}」`);
        return true;
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
        return false;
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const toggleDirectory = useCallback(
    async (dirId: Id, enabled: boolean) => {
      try {
        await getIpcClient().toggleDirectory(dirId, enabled);
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const rescanDirectory = useCallback(
    async (dirId: Id, label: string) => {
      try {
        await getIpcClient().rescanDirectory(dirId);
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('success', `已完成「${label}」的增量扫描`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const removeDirectory = useCallback(
    async (dirId: Id, label: string) => {
      try {
        await getIpcClient().removeDirectory(dirId);
        if (selectedCapsule?.dirId === dirId) {
          setSelectedCapsule(null);
        }
        await refreshWorkspaceMeta();
        setRefreshTick((t) => t + 1);
        pushToast('info', `已移除导图目录「${label}」`);
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [selectedCapsule, refreshWorkspaceMeta, pushToast],
  );

  const configureSemantic = useCallback(
    async (config: SemanticConfig) => {
      try {
        const next = await getIpcClient().configureSemantic(config);
        setSemanticStatus(next);
        setRefreshTick((t) => t + 1);
        pushToast('success', '语义检索配置已生效');
        return true;
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
        return false;
      }
    },
    [pushToast],
  );

  const saveApiKey = useCallback(
    async (secret: string) => {
      try {
        await getIpcClient().setApiKey(secret);
        await refreshWorkspaceMeta();
        pushToast('success', '接口密钥已安全存入系统凭据库');
        return true;
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
        return false;
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const clearApiKey = useCallback(async () => {
    try {
      await getIpcClient().clearApiKey();
      await refreshWorkspaceMeta();
      pushToast('info', '已清除保存的云端接口密钥');
    } catch (err) {
      pushToast('error', formatFriendlyError(err));
    }
  }, [refreshWorkspaceMeta, pushToast]);

  const downloadModel = useCallback(
    async (tier: ModelTier, source: ModelDownloadSource) => {
      try {
        await getIpcClient().downloadModel(tier, source);
        await refreshWorkspaceMeta();
        pushToast('success', '本地语义模型已安装就绪');
      } catch (err) {
        pushToast('error', formatFriendlyError(err));
      }
    },
    [refreshWorkspaceMeta, pushToast],
  );

  const cancelModelDownload = useCallback(async () => {
    try {
      await getIpcClient().cancelModelDownload();
      setDownloadProgress(null);
      pushToast('info', '已取消模型下载');
    } catch (err) {
      pushToast('error', formatFriendlyError(err));
    }
  }, [pushToast]);

  const testSemanticConnection = useCallback(async (): Promise<SemanticConnectionTestResult | null> => {
    try {
      const res = await getIpcClient().testSemanticConnection();
      if (res.ok) {
        pushToast(
          'success',
          `语义服务连通正常（向量维度 ${res.dim ?? '-'} · 延迟 ${res.latencyMs ?? 0} 毫秒）`,
        );
      } else {
        pushToast('warn', '语义服务尚未就绪，请先启用对应方案并完成模型或密钥配置。');
      }
      return res;
    } catch (err) {
      pushToast('error', formatFriendlyError(err));
      return null;
    }
  }, [pushToast]);

  return {
    query,
    setQuery,
    searchMode,
    setSearchMode,
    viewMode,
    setViewMode,
    stageTab,
    setStageTab,
    directories,
    capsules,
    exclusions,
    selectedCapsule,
    setSelectedCapsule,
    indexingStatus,
    semanticStatus,
    settings,
    downloadProgress,
    searchResponse,
    searching,
    selection,
    localTree,
    loadingTree,
    outline,
    loadingOutline,
    toasts,
    selectHit,
    focusTopicInCurrentFile,
    copyCurrentBranch,
    openCurrentInXMind,
    toggleLocatePreference,
    updateShortcut,
    excludeCapsule,
    restoreCapsule,
    removeExclusionById,
    addDirectory,
    toggleDirectory,
    rescanDirectory,
    removeDirectory,
    configureSemantic,
    saveApiKey,
    clearApiKey,
    downloadModel,
    cancelModelDownload,
    testSemanticConnection,
  };
}
