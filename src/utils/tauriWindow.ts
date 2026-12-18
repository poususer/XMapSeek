import { invoke } from '@tauri-apps/api/core';

export function inTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** 用完即走：在桌面端收起窗口；浏览器预览里什么都不做 */
export async function hideWindow(): Promise<boolean> {
  if (!inTauri()) return false;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    await getCurrentWindow().hide();
    return true;
  } catch {
    return false;
  }
}

/** 在桌面端拉起并聚焦当前窗口 */
export async function focusWindow(): Promise<boolean> {
  if (!inTauri()) return false;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    const win = getCurrentWindow();
    await win.show();
    await win.setFocus();
    return true;
  } catch {
    return false;
  }
}

/** 调用系统原生目录选择框；浏览器预览返回 null */
export async function pickDirectoryDialog(): Promise<string | null> {
  if (!inTauri()) return null;
  const selected = await invoke<string | string[] | null>('plugin:dialog|open', {
    options: {
      directory: true,
      multiple: false,
      title: '选择思维导图目录',
    },
  });
  if (typeof selected === 'string') return selected;
  if (Array.isArray(selected) && typeof selected[0] === 'string') return selected[0];
  return null;
}

/** 窗口被唤起（获得焦点/重新显示）时回调；返回取消订阅函数 */
export function onWindowShown(cb: () => void): () => void {
  if (typeof window === 'undefined') return () => undefined;
  let off: (() => void) | null = null;
  let disposed = false;

  const fire = () => {
    cb();
    window.requestAnimationFrame(() => cb());
  };

  const onVisible = () => {
    if (typeof document !== 'undefined' && !document.hidden) fire();
  };

  window.addEventListener('focus', fire);
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', onVisible);
  }
  if (inTauri()) {
    void import('@tauri-apps/api/window')
      .then(({ getCurrentWindow }) =>
        getCurrentWindow().onFocusChanged(({ payload }) => {
          if (payload) fire();
        }),
      )
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
      })
      .catch(() => undefined);
  }
  return () => {
    disposed = true;
    window.removeEventListener('focus', fire);
    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', onVisible);
    }
    off?.();
  };
}
