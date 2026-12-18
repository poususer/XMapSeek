import { useCallback, useState } from 'react';

const KEY = 'xmapseek.prefs.v2';
const LEGACY_KEY = 'xmapseek.prefs.v1';
const MAX_RECENT = 6;

export interface Prefs {
  /** 打开/复制成功后自动收起窗口（默认关闭） */
  autoHide: boolean;
  recent: string[];
}

const DEFAULTS: Prefs = { autoHide: false, recent: [] };

type StorageLike = Pick<Storage, 'getItem' | 'setItem'>;

function sanitizeRecent(raw: unknown): string[] {
  return Array.isArray(raw)
    ? raw.filter((q): q is string => typeof q === 'string').slice(0, MAX_RECENT)
    : [];
}

/** 读取偏好；首次升级到 v2 时保留历史搜索词并将 autoHide 温和重置为 false */
export function loadPrefsFromStorage(storage: StorageLike | undefined): Prefs {
  if (!storage) return DEFAULTS;
  try {
    const raw = storage.getItem(KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<Prefs>;
      return {
        autoHide: typeof parsed.autoHide === 'boolean' ? parsed.autoHide : DEFAULTS.autoHide,
        recent: sanitizeRecent(parsed.recent),
      };
    }

    const legacyRaw = storage.getItem(LEGACY_KEY);
    if (legacyRaw) {
      const legacy = JSON.parse(legacyRaw) as Partial<Prefs>;
      const migrated: Prefs = {
        autoHide: false,
        recent: sanitizeRecent(legacy.recent),
      };
      try {
        storage.setItem(KEY, JSON.stringify(migrated));
      } catch {
        /* 迁移写入失败不影响返回默认值 */
      }
      return migrated;
    }

    return DEFAULTS;
  } catch {
    return DEFAULTS;
  }
}

function load(): Prefs {
  return loadPrefsFromStorage(typeof window !== 'undefined' ? window.localStorage : undefined);
}

function save(prefs: Prefs): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    /* 偏好保存失败不影响使用 */
  }
}

export function usePrefs() {
  const [prefs, setPrefs] = useState<Prefs>(load);

  const update = useCallback((fn: (p: Prefs) => Prefs) => {
    setPrefs((prev) => {
      const next = fn(prev);
      save(next);
      return next;
    });
  }, []);

  const setAutoHide = useCallback(
    (autoHide: boolean) => update((p) => ({ ...p, autoHide })),
    [update],
  );

  /** 只记录“真正用上了”的查询词，而不是每次敲键 */
  const pushRecent = useCallback(
    (query: string) => {
      const q = query.trim();
      if (!q) return;
      update((p) => ({
        ...p,
        recent: [q, ...p.recent.filter((r) => r !== q)].slice(0, MAX_RECENT),
      }));
    },
    [update],
  );

  const clearRecent = useCallback(() => update((p) => ({ ...p, recent: [] })), [update]);

  return { prefs, setAutoHide, pushRecent, clearRecent };
}
