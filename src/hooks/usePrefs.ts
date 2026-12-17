import { useCallback, useState } from 'react';

const KEY = 'xmapseek.prefs.v1';
const MAX_RECENT = 6;

interface Prefs {
  /** 打开/复制成功后自动收起窗口 */
  autoHide: boolean;
  recent: string[];
}

const DEFAULTS: Prefs = { autoHide: true, recent: [] };

function load(): Prefs {
  try {
    const raw = window.localStorage.getItem(KEY);
    if (!raw) return DEFAULTS;
    const parsed = JSON.parse(raw) as Partial<Prefs>;
    return {
      autoHide: typeof parsed.autoHide === 'boolean' ? parsed.autoHide : DEFAULTS.autoHide,
      recent: Array.isArray(parsed.recent)
        ? parsed.recent.filter((q): q is string => typeof q === 'string').slice(0, MAX_RECENT)
        : [],
    };
  } catch {
    return DEFAULTS;
  }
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
