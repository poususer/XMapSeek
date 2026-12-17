import { useCallback, useEffect, useRef, useState } from 'react';
import { subscribeIpcEvent, type UnlistenFn } from '../lib/events';
import { ipc } from '../lib/ipc';
import type {
  Capsule,
  Directory,
  Id,
  IndexingStatus,
  SemanticStatus,
  Settings,
} from '../lib/types';
import { errorText } from '../utils/labels';

/** 目录 / 设置 / 索引状态等“背景信息”：只读为主，事件驱动刷新 */
export function useWorkspace(notifyError: (text: string) => void) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [directories, setDirectories] = useState<Directory[]>([]);
  const [capsules, setCapsules] = useState<Capsule[]>([]);
  const [indexing, setIndexing] = useState<IndexingStatus | null>(null);
  const [semantic, setSemantic] = useState<SemanticStatus | null>(null);
  const [loaded, setLoaded] = useState(false);
  /** 数据发生变化（文件增删改 / 索引完成）时自增，用来触发重新检索 */
  const [revision, setRevision] = useState(0);
  const notifyRef = useRef(notifyError);
  notifyRef.current = notifyError;

  const refreshDirs = useCallback(async () => {
    const [dirs, caps] = await Promise.all([ipc.listDirectories(), ipc.listDirectoryCapsules()]);
    setDirectories(dirs);
    setCapsules(caps);
  }, []);

  const refreshStatus = useCallback(async () => {
    const [idx, sem] = await Promise.all([ipc.getIndexingStatus(), ipc.getSemanticStatus()]);
    setIndexing(idx);
    setSemantic(sem);
  }, []);

  useEffect(() => {
    let alive = true;
    Promise.all([ipc.getSettings(), refreshDirs(), refreshStatus()])
      .then(([s]) => {
        if (!alive) return;
        setSettings(s);
        setLoaded(true);
      })
      .catch((err: unknown) => {
        if (!alive) return;
        setLoaded(true);
        notifyRef.current(errorText(err));
      });
    return () => {
      alive = false;
    };
  }, [refreshDirs, refreshStatus]);

  useEffect(() => {
    let alive = true;
    const offs: UnlistenFn[] = [];
    const bind = (p: Promise<UnlistenFn>) => {
      void p.then((off) => {
        if (alive) offs.push(off);
        else off();
      });
    };
    bind(
      subscribeIpcEvent('files-changed', () => {
        setRevision((r) => r + 1);
        void refreshDirs().catch(() => undefined);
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
          void refreshStatus().catch(() => undefined);
          void refreshDirs().catch(() => undefined);
        }
      }),
    );
    bind(subscribeIpcEvent('semantic-progress', () => void refreshStatus().catch(() => undefined)));
    return () => {
      alive = false;
      offs.forEach((off) => off());
    };
  }, [refreshDirs, refreshStatus]);

  const run = useCallback(async (fn: () => Promise<unknown>) => {
    try {
      await fn();
      return true;
    } catch (err) {
      notifyRef.current(errorText(err));
      return false;
    }
  }, []);

  const setLocateEnabled = useCallback(
    async (locateEnabled: boolean) => {
      if (!settings) return;
      const prev = settings;
      setSettings({ ...settings, locateEnabled });
      const ok = await run(async () => setSettings(await ipc.updateSettings({ ...prev, locateEnabled })));
      if (!ok) setSettings(prev);
    },
    [run, settings],
  );

  const toggleDirectory = useCallback(
    async (dirId: Id, enabled: boolean) => {
      setDirectories((ds) => ds.map((d) => (d.id === dirId ? { ...d, enabled } : d)));
      await run(() => ipc.toggleDirectory(dirId, enabled));
      await refreshDirs().catch(() => undefined);
      setRevision((r) => r + 1);
    },
    [refreshDirs, run],
  );

  const rescanDirectory = useCallback((dirId: Id) => run(() => ipc.rescanDirectory(dirId)), [run]);

  const removeDirectory = useCallback(
    async (dirId: Id) => {
      await run(() => ipc.removeDirectory(dirId));
      await refreshDirs().catch(() => undefined);
      setRevision((r) => r + 1);
    },
    [refreshDirs, run],
  );

  const addDirectory = useCallback(
    async (path: string) => {
      const ok = await run(() => ipc.addDirectory(path.trim()));
      await refreshDirs().catch(() => undefined);
      if (ok) setRevision((r) => r + 1);
      return ok;
    },
    [refreshDirs, run],
  );

  return {
    loaded,
    settings,
    directories,
    capsules,
    indexing,
    semantic,
    revision,
    setLocateEnabled,
    toggleDirectory,
    rescanDirectory,
    removeDirectory,
    addDirectory,
  };
}

export type Workspace = ReturnType<typeof useWorkspace>;
