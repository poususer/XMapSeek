export interface Segment {
  text: string;
  hit: boolean;
}

/** 把 UTF-16 区间（可能乱序/重叠/越界）规整后切成高亮片段 */
export function splitByRanges(text: string, ranges: readonly [number, number][]): Segment[] {
  const clean = ranges
    .map(([s, e]) => [Math.max(0, s), Math.min(text.length, e)] as [number, number])
    .filter(([s, e]) => e > s)
    .sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const r of clean) {
    const last = merged[merged.length - 1];
    if (last && r[0] <= last[1]) {
      last[1] = Math.max(last[1], r[1]);
    } else {
      merged.push([r[0], r[1]]);
    }
  }
  const out: Segment[] = [];
  let cursor = 0;
  for (const [s, e] of merged) {
    if (s > cursor) out.push({ text: text.slice(cursor, s), hit: false });
    out.push({ text: text.slice(s, e), hit: true });
    cursor = e;
  }
  if (cursor < text.length) out.push({ text: text.slice(cursor), hit: false });
  return out.length > 0 ? out : [{ text, hit: false }];
}

/** 在文本中找出所有查询词出现的位置（忽略大小写） */
export function findRanges(text: string, query: string): [number, number][] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  const lower = text.toLowerCase();
  const ranges: [number, number][] = [];
  let idx = lower.indexOf(q);
  while (idx !== -1) {
    ranges.push([idx, idx + q.length]);
    idx = lower.indexOf(q, idx + q.length);
  }
  return ranges;
}

export function displayFileName(name: string): string {
  return name.replace(/\.xmind$/i, '');
}

export function lastPathSegment(path: string): string {
  const parts = path.replace(/\\/g, '/').split('/').filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** 折叠过长的祖先链：保留首项与末两项 */
export function collapseTrail(trail: string[], keep = 3): string[] {
  if (trail.length <= keep + 1) return trail;
  const head = trail[0] ?? '';
  return [head, '…', ...trail.slice(-(keep - 1))];
}

export function isMac(): boolean {
  return typeof navigator !== 'undefined' && /mac/i.test(navigator.platform);
}
