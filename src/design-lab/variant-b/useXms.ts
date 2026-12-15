import { useCallback, useEffect, useRef, useState } from 'react';
import { subscribeIpcEvent } from '../../lib/events';
import { getIpcClient } from '../../lib/ipc';
import type {
  Capsule,
  Directory,
  Exclusion,
  IndexingStatus,
  LocalTree,
  ModelDownloadSource,
  ModelTier,
  Outline,
  SearchMode,
  SearchResponse,
  SemanticConfig,
  SemanticConnectionTestResult,
  SemanticStatus,
  Settings,
} from '../../lib/types';
import { describeError, type FriendlyError } from './copy';
import { capsuleKey } from './logic';

export type ResultViewMode = 'grouped' | 'flat';
export type InspectorTab = 'branch' | 'outline';
export type NoticeTone = 'ink' | 'warn' | 'good';

export interface Notice {
  id: number;
  text: string;
  tone: NoticeTone;
}

export interface Selection {
  fileId: number;
  topicId: string;
}

export interface XmsController {
  ready: boolean;
  bootError: FriendlyError | null;
  directories: Directory[];
  capsules: Capsule[];
  exclusions: Exclusion[];
  activeCapsules: string[];
  query: string;
  mode: SearchMode;
  viewMode: ResultViewMode;
  response: SearchResponse | null;
  searching: boolean;
  searchError: FriendlyError | null;
  selection: Selection | null;
  tree: LocalTree | null;
  treeLoading: boolean;
  treeError: FriendlyError | null;
  outline: Outline | null;
  outlineLoading: boolean;
  inspectorTab: InspectorTab;
  indexing: IndexingStatus | null;
  semantic: SemanticStatus | null;
  download: { tier: ModelTier; downloaded: number; total: number; state: string } | null;
  settings: Settings;
  notice: Notice | null;
  setQuery: (value: string) => void;
  setMode: (mode: SearchMode) => void;
  setViewMode: (mode: ResultViewMode) => void;
  setInspectorTab: (tab: InspectorTab) => void;
  toggleCapsule: (capsule: Capsule) => void;
  clearCapsules: () => void;
  excludeCapsule: (capsule: Capsule) => Promise<void>;
  restoreCapsule: (capsule: Capsule) => Promise<void>;
  select: (selection: Selection) => void;
  focusTopic: (fileId: number, topicId: string) => void;
  retrySearch: () => void;
  copyBranch: () => Promise<void>;
  openInXMind: (locate: boolean) => Promise<void>;
  setLocateEnabled: (enabled: boolean) => Promise<void>;
  addDirectory: (path: string, alias: string) => Promise<void>;
  removeDirectory: (dirId: number) => Promise<void>;
  toggleDirectory: (dirId: number, enabled: boolean) => Promise<void>;
  rescanDirectory: (dirId: number) => Promise<void>;
  configureSemantic: (config: SemanticConfig) => Promise<boolean>;
  setApiKey: (secret: string) => Promise<boolean>;
  clearApiKey: () => Promise<boolean>;
  downloadModel: (tier: ModelTier, source: ModelDownloadSource) => Promise<void>;
  cancelDownload: () => Promise<void>;
  testConnection: () => Promise<SemanticConnectionTestResult>;
  pushNotice: (text: string, tone?: NoticeTone) => void;
}

const DEFAULT_SETTINGS: Settings = { shortcut: 'Alt+Space', locateEnabled: false };

function pathFiltersFrom(active: readonly string[]): { dirId: number; subdir: string }[] {
  return active.map((key) => {
    const sep = key.indexOf('::');
    return { dirId: Number(key.slice(0, sep)), subdir: key.slice(sep + 2) };
  });
}

export function useXms(): XmsController {
  const [ready, setReady] = useState(false);
  const [bootError, setBootError] = useState<FriendlyError | null>(null);
  const [directories, setDirectories] = useState<Directory[]>([]);
  const [capsules, setCapsules] = useState<Capsule[]>([]);
  const [exclusions, setExclusions] = useState<Exclusion[]>([]);
  const [activeCapsules, setActiveCapsules] = useState<string[]>([]);
  const [query, setQuery] = useState('');
  const [mode, setModeState] = useState<SearchMode>('hybrid');
  const [viewMode, setViewMode] = useState<ResultViewMode>('grouped');
  const [response, setResponse] = useState<SearchResponse | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<FriendlyError | null>(null);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [tree, setTree] = useState<LocalTree | null>(null);
  const [treeLoading, setTreeLoading] = useState(false);
  const [treeError, setTreeError] = useState<FriendlyError | null>(null);
  const [outline, setOutline] = useState<Outline | null>(null);
  const [outlineLoading, setOutlineLoading] = useState(false);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>('branch');
  const [indexing, setIndexing] = useState<IndexingStatus | null>(null);
  const [semantic, setSemantic] = useState<SemanticStatus | null>(null);
  const [download, setDownload] = useState<XmsController['download']>(null);
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [notice, setNotice] = useState<Notice | null>(null);

  const searchSeq = useRef(0);
  const treeSeq = useRef(0);
  const noticeSeq = useRef(0);
  const noticeTimer = useRef<number | null>(null);
  const queryRef = useRef(query);
  queryRef.current = query;
  const modeRef = useRef(mode);
  modeRef.current = mode;
  const capsulesRef = useRef(activeCapsules);
  capsulesRef.current = activeCapsules;
  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const outlineFileRef = useRef<number | null>(null);

  const pushNotice = useCallback((text: string, tone: NoticeTone = 'ink') => {
    noticeSeq.current += 1;
    const id = noticeSeq.current;
    setNotice({ id, text, tone });
    if (noticeTimer.current !== null) {
      window.clearTimeout(noticeTimer.current);
    }
    noticeTimer.current = window.setTimeout(() => {
      setNotice((current) => (current?.id === id ? null : current));
    }, 4200);
  }, []);

  const runSearch = useCallback(
    async (rawQuery: string, searchMode: SearchMode, active: readonly string[]) => {
      const trimmed = rawQuery.trim();
      searchSeq.current += 1;
      const seq = searchSeq.current;
      if (!trimmed) {
        setResponse(null);
        setSearching(false);
        setSearchError(null);
        return;
      }
      setSearching(true);
      setSearchError(null);
      try {
        const filters = pathFiltersFrom(active);
        const result = await getIpcClient().search({
          query: trimmed,
          mode: searchMode,
          limit: 60,
          ...(filters.length > 0 ? { pathFilters: filters } : {}),
        });
        if (seq !== searchSeq.current) {
          return;
        }
        setResponse(result);
        setSearching(false);
        const first = result.hits[0];
        const current = selectionRef.current;
        const stillPresent =
          current !== null && result.hits.some((hit) => hit.topicId === current.topicId);
        if (first && !stillPresent) {
          setSelection({ fileId: first.fileId, topicId: first.topicId });
        }
        if (!first) {
          setSelection(null);
          setTree(null);
        }
      } catch (err) {
        if (seq !== searchSeq.current) {
          return;
        }
        setSearching(false);
        setSearchError(describeError(err));
      }
    },
    [],
  );

  const reloadScope = useCallback(async () => {
    const client = getIpcClient();
    const [dirs, caps, excl] = await Promise.all([
      client.listDirectories(),
      client.listDirectoryCapsules(),
      client.listExclusions(),
    ]);
    setDirectories(dirs);
    setCapsules(caps);
    setExclusions(excl);
    setActiveCapsules((current) =>
      current.filter((key) => caps.some((capsule) => capsuleKey(capsule) === key && !capsule.excluded)),
    );
  }, []);

  useEffect(() => {
    let alive = true;
    const client = getIpcClient();
    void (async () => {
      try {
        const info = await client.getAppInfo();
        if (!alive) {
          return;
        }
        if (info.ipcVersion.split('.')[0] !== '1') {
          setBootError({ title: '应用与后台版本不一致', hint: '请重启 XMapSeek 后重试。', retryable: false });
          setReady(true);
          return;
        }
        const [dirs, caps, excl, idx, sem, cfg] = await Promise.all([
          client.listDirectories(),
          client.listDirectoryCapsules(),
          client.listExclusions(),
          client.getIndexingStatus(),
          client.getSemanticStatus(),
          client.getSettings(),
        ]);
        if (!alive) {
          return;
        }
        setDirectories(dirs);
        setCapsules(caps);
        setExclusions(excl);
        setIndexing(idx);
        setSemantic(sem);
        setSettings(cfg);
        setReady(true);
      } catch (err) {
        if (!alive) {
          return;
        }
        setBootError(describeError(err));
        setReady(true);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (!ready || bootError) {
      return;
    }
    const timer = window.setTimeout(() => {
      void runSearch(query, mode, activeCapsules);
    }, query.trim() ? 260 : 0);
    return () => window.clearTimeout(timer);
  }, [ready, bootError, query, mode, activeCapsules, runSearch]);

  useEffect(() => {
    if (!selection) {
      return;
    }
    let alive = true;
    treeSeq.current += 1;
    const seq = treeSeq.current;
    setTreeLoading(true);
    setTreeError(null);
    void getIpcClient()
      .getLocalTree(selection.fileId, selection.topicId, 6)
      .then((result) => {
        if (!alive || seq !== treeSeq.current) {
          return;
        }
        setTree(result);
        setTreeLoading(false);
      })
      .catch((err: unknown) => {
        if (!alive || seq !== treeSeq.current) {
          return;
        }
        setTree(null);
        setTreeLoading(false);
        setTreeError(describeError(err));
      });
    return () => {
      alive = false;
    };
  }, [selection]);

  useEffect(() => {
    if (inspectorTab !== 'outline' || !selection) {
      return;
    }
    if (outlineFileRef.current === selection.fileId && outline) {
      return;
    }
    let alive = true;
    setOutlineLoading(true);
    void getIpcClient()
      .getOutline(selection.fileId)
      .then((result) => {
        if (!alive) {
          return;
        }
        outlineFileRef.current = selection.fileId;
        setOutline(result);
        setOutlineLoading(false);
      })
      .catch((err: unknown) => {
        if (!alive) {
          return;
        }
        setOutlineLoading(false);
        pushNotice(describeError(err).title, 'warn');
      });
    return () => {
      alive = false;
    };
  }, [inspectorTab, selection, outline, pushNotice]);

  useEffect(() => {
    let alive = true;
    const unsubs: (() => void)[] = [];
    const bind = async <K extends Parameters<typeof subscribeIpcEvent>[0]>(
      event: K,
      handler: Parameters<typeof subscribeIpcEvent<K>>[1],
    ) => {
      const off = await subscribeIpcEvent(event, handler);
      if (alive) {
        unsubs.push(off);
      } else {
        off();
      }
    };
    void bind('indexing-progress', (payload) => {
      setIndexing((current) => ({
        state: payload.state,
        current: payload.current,
        total: payload.total,
        currentFile: payload.currentFile,
        failedFiles: current?.failedFiles ?? 0,
        embedPending: current?.embedPending ?? 0,
      }));
    });
    void bind('files-changed', () => {
      void reloadScope();
      if (queryRef.current.trim()) {
        void runSearch(queryRef.current, modeRef.current, capsulesRef.current);
      }
    });
    void bind('semantic-progress', (payload) => {
      setSemantic((current) =>
        current ? { ...current, vectorReady: payload.vectorReady, eligible: payload.eligible } : current,
      );
    });
    void bind('model-download-progress', (payload) => {
      setDownload({
        tier: payload.tier,
        downloaded: payload.downloaded,
        total: payload.total,
        state: payload.state,
      });
    });
    void bind('app-notification', (payload) => {
      pushNotice(payload.message, payload.level === 'error' ? 'warn' : 'ink');
    });
    return () => {
      alive = false;
      for (const off of unsubs) {
        off();
      }
    };
  }, [pushNotice, reloadScope, runSearch]);

  const setMode = useCallback((next: SearchMode) => {
    setModeState(next);
  }, []);

  const toggleCapsule = useCallback((capsule: Capsule) => {
    if (capsule.excluded) {
      return;
    }
    const key = capsuleKey(capsule);
    setActiveCapsules((current) =>
      current.includes(key) ? current.filter((item) => item !== key) : [...current, key],
    );
  }, []);

  const clearCapsules = useCallback(() => {
    setActiveCapsules([]);
  }, []);

  const excludeCapsule = useCallback(
    async (capsule: Capsule) => {
      if (!capsule.subdir) {
        return;
      }
      try {
        await getIpcClient().addExclusion(capsule.dirId, 'dir', capsule.subdir);
        await reloadScope();
        setActiveCapsules((current) => current.filter((key) => key !== capsuleKey(capsule)));
        pushNotice(`已屏蔽「${capsule.displayName}」，它不再参与检索`, 'ink');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice, reloadScope],
  );

  const restoreCapsule = useCallback(
    async (capsule: Capsule) => {
      const target = exclusions.find(
        (ex) => ex.dirId === capsule.dirId && ex.kind === 'dir' && ex.relPath === capsule.subdir,
      );
      if (!target) {
        return;
      }
      try {
        await getIpcClient().removeExclusion(target.id);
        await reloadScope();
        pushNotice(`已恢复「${capsule.displayName}」`, 'good');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [exclusions, pushNotice, reloadScope],
  );

  const select = useCallback((next: Selection) => {
    setSelection((current) =>
      current && current.fileId === next.fileId && current.topicId === next.topicId ? current : next,
    );
  }, []);

  const focusTopic = useCallback((fileId: number, topicId: string) => {
    setSelection({ fileId, topicId });
  }, []);

  const retrySearch = useCallback(() => {
    void runSearch(queryRef.current, modeRef.current, capsulesRef.current);
  }, [runSearch]);

  const copyBranch = useCallback(async () => {
    if (!selection) {
      return;
    }
    try {
      const result = await getIpcClient().copyBranchMarkdown(selection.fileId, selection.topicId);
      pushNotice(`已复制这个分支，共 ${result.nodeCount} 个节点`, 'good');
    } catch (err) {
      pushNotice(describeError(err).title, 'warn');
    }
  }, [pushNotice, selection]);

  const openInXMind = useCallback(
    async (locate: boolean) => {
      if (!selection) {
        return;
      }
      try {
        await getIpcClient().openFileAndLocate(selection.fileId, selection.topicId, locate);
        pushNotice(locate ? '已在 XMind 中打开并定位到该节点' : '已在 XMind 中打开这份导图', 'good');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice, selection],
  );

  const setLocateEnabled = useCallback(
    async (enabled: boolean) => {
      const next = { ...settings, locateEnabled: enabled };
      setSettings(next);
      try {
        const saved = await getIpcClient().updateSettings(next);
        setSettings(saved);
      } catch (err) {
        setSettings(settings);
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice, settings],
  );

  const addDirectory = useCallback(
    async (path: string, alias: string) => {
      try {
        await getIpcClient().addDirectory(path, alias.trim() ? alias.trim() : null);
        await reloadScope();
        pushNotice('目录已加入检索范围', 'good');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
        throw err;
      }
    },
    [pushNotice, reloadScope],
  );

  const removeDirectory = useCallback(
    async (dirId: number) => {
      try {
        await getIpcClient().removeDirectory(dirId);
        await reloadScope();
        pushNotice('目录已移除', 'ink');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice, reloadScope],
  );

  const toggleDirectory = useCallback(
    async (dirId: number, enabled: boolean) => {
      try {
        await getIpcClient().toggleDirectory(dirId, enabled);
        await reloadScope();
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice, reloadScope],
  );

  const rescanDirectory = useCallback(
    async (dirId: number) => {
      try {
        await getIpcClient().rescanDirectory(dirId);
        pushNotice('已开始重新扫描', 'ink');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice],
  );

  const configureSemantic = useCallback(
    async (config: SemanticConfig) => {
      try {
        const status = await getIpcClient().configureSemantic(config);
        setSemantic(status);
        return true;
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
        return false;
      }
    },
    [pushNotice],
  );

  const setApiKey = useCallback(
    async (secret: string) => {
      try {
        await getIpcClient().setApiKey(secret);
        setSemantic(await getIpcClient().getSemanticStatus());
        pushNotice('密钥已安全保存', 'good');
        return true;
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
        return false;
      }
    },
    [pushNotice],
  );

  const clearApiKey = useCallback(async () => {
    try {
      await getIpcClient().clearApiKey();
      setSemantic(await getIpcClient().getSemanticStatus());
      pushNotice('密钥已清除', 'ink');
      return true;
    } catch (err) {
      pushNotice(describeError(err).title, 'warn');
      return false;
    }
  }, [pushNotice]);

  const downloadModel = useCallback(
    async (tier: ModelTier, source: ModelDownloadSource) => {
      try {
        await getIpcClient().downloadModel(tier, source);
        setSemantic(await getIpcClient().getSemanticStatus());
        pushNotice('模型已就绪', 'good');
      } catch (err) {
        pushNotice(describeError(err).title, 'warn');
      }
    },
    [pushNotice],
  );

  const cancelDownload = useCallback(async () => {
    try {
      await getIpcClient().cancelModelDownload();
      pushNotice('已暂停下载', 'ink');
    } catch (err) {
      pushNotice(describeError(err).title, 'warn');
    }
  }, [pushNotice]);

  const testConnection = useCallback(async () => {
    try {
      return await getIpcClient().testSemanticConnection();
    } catch (err) {
      pushNotice(describeError(err).title, 'warn');
      return { ok: false, error: describeError(err).title };
    }
  }, [pushNotice]);

  return {
    ready,
    bootError,
    directories,
    capsules,
    exclusions,
    activeCapsules,
    query,
    mode,
    viewMode,
    response,
    searching,
    searchError,
    selection,
    tree,
    treeLoading,
    treeError,
    outline,
    outlineLoading,
    inspectorTab,
    indexing,
    semantic,
    download,
    settings,
    notice,
    setQuery,
    setMode,
    setViewMode,
    setInspectorTab,
    toggleCapsule,
    clearCapsules,
    excludeCapsule,
    restoreCapsule,
    select,
    focusTopic,
    retrySearch,
    copyBranch,
    openInXMind,
    setLocateEnabled,
    addDirectory,
    removeDirectory,
    toggleDirectory,
    rescanDirectory,
    configureSemantic,
    setApiKey,
    clearApiKey,
    downloadModel,
    cancelDownload,
    testConnection,
    pushNotice,
  };
}

export type { LocalTree, Outline, SearchResponse };
