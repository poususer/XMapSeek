import { describe, expect, it } from 'vitest';
import { loadPrefsFromStorage } from '../../hooks/usePrefs';
import { copyPlainText, formatBreadcrumbPath, joinLocalPath } from '../clipboard';
import { computeMenuPosition } from '../menuPosition';

function createMemoryStorage(seed: Record<string, string> = {}): Pick<Storage, 'getItem' | 'setItem'> {
  const map = new Map(Object.entries(seed));
  return {
    getItem: (k) => map.get(k) ?? null,
    setItem: (k, v) => {
      map.set(k, v);
    },
  };
}

describe('preferences migration & autoHide default', () => {
  it('defaults autoHide to false on clean install', () => {
    const prefs = loadPrefsFromStorage(createMemoryStorage());
    expect(prefs).toEqual({ autoHide: false, recent: [] });
  });

  it('migrates legacy v1 prefs with autoHide=true to v2 with autoHide=false while preserving recent queries', () => {
    const storage = createMemoryStorage({
      'xmapseek.prefs.v1': JSON.stringify({
        autoHide: true,
        recent: ['swdt', 'FastAPI'],
      }),
    });
    const prefs = loadPrefsFromStorage(storage);
    expect(prefs).toEqual({ autoHide: false, recent: ['swdt', 'FastAPI'] });
    expect(JSON.parse(storage.getItem('xmapseek.prefs.v2') ?? '{}')).toEqual({
      autoHide: false,
      recent: ['swdt', 'FastAPI'],
    });
  });

  it('respects explicit user opt-in stored in v2 prefs', () => {
    const storage = createMemoryStorage({
      'xmapseek.prefs.v2': JSON.stringify({
        autoHide: true,
        recent: ['检索'],
      }),
    });
    expect(loadPrefsFromStorage(storage)).toEqual({ autoHide: true, recent: ['检索'] });
  });
});

describe('context menu viewport clamping', () => {
  it('places menu at cursor when space is sufficient', () => {
    expect(
      computeMenuPosition({
        x: 120,
        y: 160,
        width: 240,
        height: 320,
        viewportWidth: 960,
        viewportHeight: 640,
      }),
    ).toEqual({ left: 120, top: 160, maxHeight: 624 });
  });

  it('flips upward and leftward when triggered near bottom-right corner', () => {
    const pos = computeMenuPosition({
      x: 910,
      y: 590,
      width: 240,
      height: 320,
      viewportWidth: 960,
      viewportHeight: 640,
    });
    expect(pos.left).toBe(670);
    expect(pos.top).toBe(270);
    expect(pos.left + 240).toBeLessThanOrEqual(952);
    expect(pos.top + 320).toBeLessThanOrEqual(632);
  });

  it('clamps inside narrow/short viewports without negative coordinates or overflow', () => {
    const pos = computeMenuPosition({
      x: 580,
      y: 250,
      width: 260,
      height: 340,
      viewportWidth: 640,
      viewportHeight: 380,
    });
    expect(pos.left).toBeGreaterThanOrEqual(8);
    expect(pos.top).toBeGreaterThanOrEqual(8);
    expect(pos.left + 260).toBeLessThanOrEqual(632);
    expect(pos.top + 340).toBeLessThanOrEqual(372);
  });
});

describe('clipboard & path formatting helpers', () => {
  it('joins Windows and POSIX root paths with relPath cleanly', () => {
    expect(joinLocalPath('C:\\Users\\Demo\\MindMaps\\', '架构设计/XMapSeek.xmind')).toBe(
      'C:\\Users\\Demo\\MindMaps\\架构设计\\XMapSeek.xmind',
    );
    expect(joinLocalPath('C:/Users/Demo/MindMaps', '读书笔记.xmind')).toBe(
      'C:\\Users\\Demo\\MindMaps\\读书笔记.xmind',
    );
    expect(joinLocalPath('/Users/demo/maps/', '/sub/note.xmind')).toBe(
      '/Users/demo/maps/sub/note.xmind',
    );
  });

  it('formats breadcrumb path starting with file stem', () => {
    expect(
      formatBreadcrumbPath({
        fileName: 'XMapSeek架构.xmind',
        title: '思维导图节点展平',
        breadcrumb: ['系统总览', '中文检索', '思维导图节点展平'],
      }),
    ).toBe('XMapSeek架构 › 系统总览 › 中文检索 › 思维导图节点展平');
  });

  it('returns true on clipboard write success and false on degraded error', async () => {
    const written: string[] = [];
    const ok = await copyPlainText('节点标题', {
      writeText: async (text) => {
        written.push(text);
      },
    });
    expect(ok).toBe(true);
    expect(written).toEqual(['节点标题']);

    const failed = await copyPlainText('节点标题', {
      writeText: async () => {
        throw new Error('Clipboard permission denied');
      },
    });
    expect(failed).toBe(false);
  });
});
