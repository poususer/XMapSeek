import { describe, expect, it } from 'vitest';
import { registerCaptureEscape, resolveEscapeLayer, type KeydownTarget } from '../escape';

type ListenerEntry = { fn: (e: KeyboardEvent) => void; capture: boolean };

function createMockWindowTarget(): KeydownTarget & { dispatchEscape(): boolean } {
  const listeners: ListenerEntry[] = [];
  return {
    addEventListener(_type, listener, capture = false) {
      listeners.push({ fn: listener, capture: Boolean(capture) });
    },
    removeEventListener(_type, listener, capture = false) {
      const idx = listeners.findIndex(
        (l) => l.fn === listener && l.capture === Boolean(capture),
      );
      if (idx !== -1) listeners.splice(idx, 1);
    },
    dispatchEscape() {
      let defaultPrevented = false;
      let immediateStopped = false;
      const ev = {
        key: 'Escape',
        isComposing: false,
        get defaultPrevented() {
          return defaultPrevented;
        },
        preventDefault() {
          defaultPrevented = true;
        },
        stopPropagation() {},
        stopImmediatePropagation() {
          immediateStopped = true;
        },
      } as unknown as KeyboardEvent;

      // Capture listeners run before bubble listeners regardless of registration order.
      for (const entry of [...listeners].filter((l) => l.capture)) {
        if (immediateStopped) break;
        entry.fn(ev);
      }
      for (const entry of [...listeners].filter((l) => !l.capture)) {
        if (immediateStopped) break;
        entry.fn(ev);
      }
      return defaultPrevented;
    },
  };
}

describe('layered Escape priority', () => {
  it('resolves priority order: contextMenu > settings > queryOrScope > none', () => {
    expect(
      resolveEscapeLayer({ contextMenuOpen: true, settingsOpen: true, hasQueryOrScope: true }),
    ).toBe('contextMenu');
    expect(
      resolveEscapeLayer({ contextMenuOpen: false, settingsOpen: true, hasQueryOrScope: true }),
    ).toBe('settings');
    expect(
      resolveEscapeLayer({ contextMenuOpen: false, settingsOpen: false, hasQueryOrScope: true }),
    ).toBe('queryOrScope');
    expect(
      resolveEscapeLayer({ contextMenuOpen: false, settingsOpen: false, hasQueryOrScope: false }),
    ).toBe('none');
  });

  it('closes only open context menu on first Esc without clearing search query, and keeps window visible in empty state', () => {
    const win = createMockWindowTarget();
    let menuOpen = true;
    let settingsOpen = true;
    let query = 'swdt';
    let scope = ['1:架构设计'];
    let hiddenCalls = 0;

    // App mounts first (bubble phase listener).
    const appListener = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      e.preventDefault();
      const layer = resolveEscapeLayer({
        contextMenuOpen: false,
        settingsOpen,
        hasQueryOrScope: Boolean(query || scope.length > 0),
      });
      if (layer === 'settings') settingsOpen = false;
      else if (layer === 'queryOrScope') {
        query = '';
        scope = [];
      } else if (layer !== 'none') {
        hiddenCalls += 1;
      }
    };
    win.addEventListener('keydown', appListener, false);

    // Context menu mounts later (capture phase listener).
    const offMenuEsc = registerCaptureEscape(menuOpen, () => {
      menuOpen = false;
    }, win);

    // 1st Esc: only closes context menu; settings, query, scope, window remain untouched.
    win.dispatchEscape();
    expect(menuOpen).toBe(false);
    expect(settingsOpen).toBe(true);
    expect(query).toBe('swdt');
    expect(scope).toEqual(['1:架构设计']);
    expect(hiddenCalls).toBe(0);
    offMenuEsc();

    // 2nd Esc: closes settings popover; query and scope stay intact.
    win.dispatchEscape();
    expect(settingsOpen).toBe(false);
    expect(query).toBe('swdt');
    expect(scope).toEqual(['1:架构设计']);
    expect(hiddenCalls).toBe(0);

    // 3rd Esc: clears search query & scope without hiding window.
    win.dispatchEscape();
    expect(query).toBe('');
    expect(scope).toEqual([]);
    expect(hiddenCalls).toBe(0);

    // 4th Esc (empty state): keeps window visible, never calls hideWindow.
    win.dispatchEscape();
    expect(hiddenCalls).toBe(0);

    win.removeEventListener('keydown', appListener, false);
  });
});
