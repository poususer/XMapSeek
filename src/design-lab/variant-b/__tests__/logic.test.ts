import { describe, expect, it } from 'vitest';
import type { Outline, OutlineNode } from '../../../lib/types';
import { DEGRADED_COPY, ERROR_COPY, MATCH_BY_LABEL, describeError } from '../copy';
import { ERROR_CODES } from '../../../lib/types';
import {
  buildOutlineSheets,
  capsuleKey,
  collectTopicIds,
  flattenHits,
  outlineAncestors,
  splitHighlight,
  totalOutlineNodes,
} from '../logic';

function node(
  topicId: string,
  parentTopicId: string | null,
  depth: number,
  sheetId = 'sheet-1',
): OutlineNode {
  return {
    topicId,
    parentTopicId,
    sheetId,
    depth,
    title: topicId,
    notes: '',
    labels: [],
  };
}

describe('splitHighlight', () => {
  it('splits ranges into hit and plain segments', () => {
    expect(splitHighlight('中文检索', [[0, 2]])).toEqual([
      { text: '中文', hit: true },
      { text: '检索', hit: false },
    ]);
  });

  it('keeps multiple ranges in order', () => {
    expect(splitHighlight('aXbXc', [[1, 2], [3, 4]])).toEqual([
      { text: 'a', hit: false },
      { text: 'X', hit: true },
      { text: 'b', hit: false },
      { text: 'X', hit: true },
      { text: 'c', hit: false },
    ]);
  });

  it('falls back to the whole title for out-of-range or empty ranges', () => {
    expect(splitHighlight('abc', [])).toEqual([{ text: 'abc', hit: false }]);
    expect(splitHighlight('abc', [[5, 9]])).toEqual([{ text: 'abc', hit: false }]);
  });

  it('ignores overlapping ranges instead of duplicating text', () => {
    const segments = splitHighlight('abcd', [
      [0, 3],
      [1, 2],
    ]);
    expect(segments.map((s) => s.text).join('')).toBe('abcd');
    expect(segments.filter((s) => s.hit)).toHaveLength(1);
  });
});

describe('buildOutlineSheets', () => {
  const outline: Outline = {
    fileId: 1,
    fileRev: 1,
    sheets: [
      { sheetId: 'sheet-1', title: '系统总览' },
      { sheetId: 'sheet-2', title: '阅读清单' },
    ],
    nodes: [
      node('root', null, 0),
      node('a', 'root', 1),
      node('a1', 'a', 2),
      node('solo', null, 0, 'sheet-2'),
    ],
  };

  it('rebuilds the forest per sheet', () => {
    const sheets = buildOutlineSheets(outline);
    expect(sheets).toHaveLength(2);
    expect(sheets[0]?.title).toBe('系统总览');
    expect(sheets[0]?.roots.map((r) => r.node.topicId)).toEqual(['root']);
    expect(sheets[0]?.roots[0]?.children[0]?.children.map((c) => c.node.topicId)).toEqual(['a1']);
    expect(sheets[1]?.roots.map((r) => r.node.topicId)).toEqual(['solo']);
    expect(totalOutlineNodes(sheets)).toBe(4);
  });

  it('walks ancestors and collects ids', () => {
    expect(outlineAncestors(outline, 'a1')).toEqual(['root', 'a']);
    expect([...collectTopicIds(buildOutlineSheets(outline)[0]?.roots ?? [])]).toEqual([
      'root',
      'a',
      'a1',
    ]);
  });
});

describe('flattenHits', () => {
  it('returns hits sorted by rank across groups', () => {
    const hit = (rank: number, topicId: string) =>
      ({ rank, topicId }) as unknown as Parameters<typeof flattenHits>[0][number]['hits'][number];
    const groups = [
      { hits: [hit(3, 'c'), hit(1, 'a')] },
      { hits: [hit(2, 'b')] },
    ];
    expect(flattenHits(groups).map((h) => h.topicId)).toEqual(['a', 'b', 'c']);
  });
});

describe('capsuleKey', () => {
  it('is stable and unambiguous', () => {
    expect(capsuleKey({ dirId: 3, subdir: 'a/b' })).toBe('3::a/b');
    expect(capsuleKey({ dirId: 3, subdir: '' })).toBe('3::');
  });
});

describe('copy', () => {
  it('translates every error code into plain Chinese', () => {
    for (const code of ERROR_CODES) {
      const copy = ERROR_COPY[code];
      expect(copy.title.length).toBeGreaterThan(0);
      expect(copy.hint.length).toBeGreaterThan(0);
      expect(copy.title).not.toBe(code);
    }
  });

  it('never leaks a raw enum for match types or degraded reasons', () => {
    for (const [key, label] of Object.entries(MATCH_BY_LABEL)) {
      expect(label).not.toBe(key);
    }
    for (const [key, label] of Object.entries(DEGRADED_COPY)) {
      expect(label).not.toBe(key);
    }
  });

  it('maps app errors to friendly copy and keeps retryability', () => {
    const friendly = describeError({
      code: 'PARSE_FAILED',
      message: 'raw internal message',
      retryable: false,
    });
    expect(friendly.title).toBe(ERROR_COPY.PARSE_FAILED.title);
    expect(friendly.retryable).toBe(false);
    expect(friendly.title).not.toContain('raw internal message');
  });

  it('falls back to a generic message for unknown errors', () => {
    expect(describeError(new Error('boom')).title).toBe(ERROR_COPY.INTERNAL.title);
  });
});
