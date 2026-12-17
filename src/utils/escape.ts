export type EscapeLayer = 'contextMenu' | 'settings' | 'queryOrScope' | 'hideWindow';

export interface EscapeLayerState {
  contextMenuOpen: boolean;
  settingsOpen: boolean;
  hasQueryOrScope: boolean;
}

/** 分层 Esc 优先级：右键上下文菜单 > 设置浮层 > 清空搜索词/筛选 > 隐藏窗口 */
export function resolveEscapeLayer(state: EscapeLayerState): EscapeLayer {
  if (state.contextMenuOpen) return 'contextMenu';
  if (state.settingsOpen) return 'settings';
  if (state.hasQueryOrScope) return 'queryOrScope';
  return 'hideWindow';
}

export interface KeydownTarget {
  addEventListener(type: 'keydown', listener: (e: KeyboardEvent) => void, options?: boolean): void;
  removeEventListener(
    type: 'keydown',
    listener: (e: KeyboardEvent) => void,
    options?: boolean,
  ): void;
}

/** 在捕获阶段消费 Esc 并阻止同层/下层继续触发，防止菜单未关先清空搜索或隐藏窗口 */
export function registerCaptureEscape(
  active: boolean,
  onEscape: () => void,
  target: KeydownTarget = window,
): () => void {
  if (!active) return () => {};
  const onKey = (e: KeyboardEvent) => {
    if (e.isComposing || e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
    onEscape();
  };
  target.addEventListener('keydown', onKey, true);
  return () => target.removeEventListener('keydown', onKey, true);
}
