function inTauri(): boolean {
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

/** 窗口被唤起（获得焦点）时回调；返回取消订阅函数 */
export function onWindowShown(cb: () => void): () => void {
  if (typeof window === 'undefined') return () => undefined;
  let off: (() => void) | null = null;
  let disposed = false;
  window.addEventListener('focus', cb);
  if (inTauri()) {
    void import('@tauri-apps/api/window')
      .then(({ getCurrentWindow }) =>
        getCurrentWindow().onFocusChanged(({ payload }) => {
          if (payload) cb();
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
    window.removeEventListener('focus', cb);
    off?.();
  };
}
