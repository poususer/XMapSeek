import type { Capsule, Hit, Outline, OutlineNode } from '../../lib/types';

export interface HighlightSegment {
  text: string;
  hit: boolean;
}

/** 把命中区间切成可渲染的片段，区间越界或重叠时安全兜底 */
export function splitHighlight(title: string, ranges: readonly [number, number][]): HighlightSegment[] {
  if (ranges.length === 0) {
    return [{ text: title, hit: false }];
  }
  const sorted = ranges
    .map(([start, end]) => [Math.max(0, start), Math.min(title.length, end)] as const)
    .filter(([start, end]) => end > start)
    .sort((a, b) => a[0] - b[0]);
  if (sorted.length === 0) {
    return [{ text: title, hit: false }];
  }
  const segments: HighlightSegment[] = [];
  let cursor = 0;
  for (const [start, end] of sorted) {
    if (start < cursor) {
      continue;
    }
    if (start > cursor) {
      segments.push({ text: title.slice(cursor, start), hit: false });
    }
    segments.push({ text: title.slice(start, end), hit: true });
    cursor = end;
  }
  if (cursor < title.length) {
    segments.push({ text: title.slice(cursor), hit: false });
  }
  return segments;
}

export function capsuleKey(capsule: Pick<Capsule, 'dirId' | 'subdir'>): string {
  return `${capsule.dirId}::${capsule.subdir}`;
}

export interface OutlineTopic {
  node: OutlineNode;
  children: OutlineTopic[];
}

export interface OutlineSheetView {
  sheetId: string;
  title: string;
  roots: OutlineTopic[];
  nodeCount: number;
}

/** 整图大纲：按画布分组、按父子关系还原成森林 */
export function buildOutlineSheets(outline: Outline): OutlineSheetView[] {
  const bySheet = new Map<string, OutlineNode[]>();
  for (const node of outline.nodes) {
    const list = bySheet.get(node.sheetId);
    if (list) {
      list.push(node);
    } else {
      bySheet.set(node.sheetId, [node]);
    }
  }
  const order = outline.sheets.map((s) => s.sheetId);
  const sheetIds = [
    ...order.filter((id) => bySheet.has(id)),
    ...[...bySheet.keys()].filter((id) => !order.includes(id)),
  ];
  return sheetIds.map((sheetId) => {
    const nodes = bySheet.get(sheetId) ?? [];
    const topics = new Map<string, OutlineTopic>();
    for (const node of nodes) {
      topics.set(node.topicId, { node, children: [] });
    }
    const roots: OutlineTopic[] = [];
    for (const node of nodes) {
      const self = topics.get(node.topicId);
      if (!self) {
        continue;
      }
      const parent = node.parentTopicId ? topics.get(node.parentTopicId) : undefined;
      if (parent) {
        parent.children.push(self);
      } else {
        roots.push(self);
      }
    }
    const sheet = outline.sheets.find((s) => s.sheetId === sheetId);
    return {
      sheetId,
      title: sheet?.title ?? '未命名画布',
      roots,
      nodeCount: nodes.length,
    };
  });
}

/** 在整图大纲里回溯某个节点的祖先标题（不含自身） */
export function outlineAncestors(outline: Outline, topicId: string): string[] {
  const byId = new Map(outline.nodes.map((n) => [n.topicId, n]));
  const titles: string[] = [];
  let cursor = byId.get(topicId)?.parentTopicId ?? null;
  let guard = 0;
  while (cursor && guard < 64) {
    const node = byId.get(cursor);
    if (!node) {
      break;
    }
    titles.unshift(node.title);
    cursor = node.parentTopicId;
    guard += 1;
  }
  return titles;
}

export function collectTopicIds(roots: readonly OutlineTopic[]): Set<string> {
  const ids = new Set<string>();
  const walk = (items: readonly OutlineTopic[]) => {
    for (const item of items) {
      ids.add(item.node.topicId);
      walk(item.children);
    }
  };
  walk(roots);
  return ids;
}

export function totalOutlineNodes(sheets: readonly OutlineSheetView[]): number {
  return sheets.reduce((acc, sheet) => acc + sheet.nodeCount, 0);
}

/** 平铺视图：按排名顺序的命中列表 */
export function flattenHits(groups: readonly { hits: readonly Hit[] }[]): Hit[] {
  return groups.flatMap((group) => group.hits).sort((a, b) => a.rank - b.rank);
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}
