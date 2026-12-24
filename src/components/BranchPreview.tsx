import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import type { TreeState } from '../hooks/useBranchTree';
import type { OutlineState } from '../hooks/useOutline';
import type { Hit, OutlineNode, TreeNode } from '../lib/types';
import { collapseTrail, displayFileName } from '../utils/text';
import { Highlight } from './ui/Highlight';
import { Icon } from './ui/Icon';
import { Segmented, type SegmentedOption } from './ui/Segmented';

export type PreviewMode = 'local' | 'outline';

const MAX_CHILDREN = 8;
const MAX_SIBLINGS = 4;
const OUTLINE_WINDOW_THRESHOLD = 200;
const OUTLINE_EST_ROW_H = 30;
const OUTLINE_OVERSCAN = 20;

const VIEW_OPTIONS: readonly SegmentedOption<PreviewMode>[] = [
  { value: 'local', label: '局部枝杈' },
  { value: 'outline', label: '整图大纲' },
];

function lv(n: number): CSSProperties {
  return { '--lv': Math.min(n, 7) } as CSSProperties;
}

interface BranchPreviewProps {
  hit: Hit | null;
  state: TreeState;
  outlineState: OutlineState;
  viewMode: PreviewMode;
  onViewModeChange: (m: PreviewMode) => void;
}

/** 枝杈预览：默认展示局部树（祖先→焦点→子级→同级），可按需切换整图只读大纲 */
export const BranchPreview = memo(function BranchPreview({
  hit,
  state,
  outlineState,
  viewMode,
  onViewModeChange,
}: BranchPreviewProps) {
  const focusOutlineRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (viewMode === 'outline' && outlineState.outline && focusOutlineRef.current) {
      focusOutlineRef.current.scrollIntoView({ block: 'center', behavior: 'smooth' });
    }
  }, [viewMode, outlineState.outline, hit?.topicId]);

  if (!hit) {
    return (
      <aside className="preview preview--empty">
        <Icon name="branch" size={28} />
        <p>选中一条结果，这里会展开它所在的枝杈</p>
      </aside>
    );
  }

  const sheet = hit.breadcrumb[0] ?? hit.sheetTitle;

  return (
    <aside className="preview" aria-label="枝杈预览">
      <div className="preview__head">
        <Icon name={viewMode === 'outline' ? 'outline' : 'file'} size={14} />
        <span className="preview__file" title={hit.relPath}>
          {displayFileName(hit.fileName)}
        </span>
        <span className="preview__sheet">{sheet}</span>
        <Segmented
          label="预览视图"
          size="xs"
          options={VIEW_OPTIONS}
          value={viewMode}
          onChange={onViewModeChange}
        />
      </div>

      {viewMode === 'outline' ? (
        <OutlineBody hit={hit} outlineState={outlineState} focusRef={focusOutlineRef} />
      ) : (
        <LocalTreeBody hit={hit} state={state} />
      )}
    </aside>
  );
});

function LocalTreeBody({ hit, state }: { hit: Hit; state: TreeState }) {
  const { tree, loading, error } = state;
  const ancestors = collapseTrail(hit.breadcrumb.slice(1, -1));
  const focus: TreeNode | null = tree?.focus ?? null;
  const children = tree?.children ?? [];
  const siblings = tree?.siblings ?? [];
  const focusLv = ancestors.length;

  return (
    <div className="preview__body" key={`local:${hit.fileId}:${hit.topicId}`}>
      <div className="tree">
        {ancestors.map((t, i) => (
          <div key={`${t}-${i}`} className="tr tr--anc" style={lv(i)}>
            {t}
          </div>
        ))}

        <div className="tr tr--focus" style={lv(focusLv)}>
          <div className="tr__title">
            <Highlight text={hit.title} ranges={hit.titleRanges} />
          </div>
          {(focus?.labels ?? hit.labels).length > 0 && (
            <div className="tr__labels">
              {(focus?.labels ?? hit.labels).map((l) => (
                <span key={l} className="tag tag--label">
                  {l}
                </span>
              ))}
            </div>
          )}
          {(focus?.notes || hit.snippet) && (
            <p className="tr__notes">{focus?.notes || hit.snippet}</p>
          )}
        </div>

        {loading && !tree && (
          <div className="tr tr--skel" style={lv(focusLv + 1)} aria-hidden="true">
            <span />
            <span />
          </div>
        )}
        {children.slice(0, MAX_CHILDREN).map((c, i) => (
          <div
            key={c.topicId}
            className="tr tr--child"
            style={{ ...lv(focusLv + 1), '--d': i } as CSSProperties}
          >
            {c.title}
            {c.hasChildren && <i className="tr__more" title="还有下级节点" />}
          </div>
        ))}
        {children.length > MAX_CHILDREN && (
          <div className="tr tr--rest" style={lv(focusLv + 1)}>
            另有 {children.length - MAX_CHILDREN} 个子节点
          </div>
        )}
        {tree && children.length === 0 && (
          <div className="tr tr--rest" style={lv(focusLv + 1)}>
            末端节点，没有下级
          </div>
        )}
      </div>

      {siblings.length > 0 && (
        <div className="siblings">
          <span className="siblings__label">同级</span>
          {siblings.slice(0, MAX_SIBLINGS).map((s) => (
            <span key={s.topicId} className="siblings__item">
              {s.title}
            </span>
          ))}
          {siblings.length > MAX_SIBLINGS && (
            <span className="siblings__more">+{siblings.length - MAX_SIBLINGS}</span>
          )}
        </div>
      )}
      {error && <p className="preview__error">{error}</p>}
    </div>
  );
}

type FlatOutlineRow =
  | { kind: 'sheet'; key: string; title: string }
  | { kind: 'node'; key: string; node: OutlineNode };

function OutlineBody({
  hit,
  outlineState,
  focusRef,
}: {
  hit: Hit;
  outlineState: OutlineState;
  focusRef: React.RefObject<HTMLDivElement | null>;
}) {
  const { outline, loading, error } = outlineState;
  const bodyRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportH, setViewportH] = useState(480);

  // O(N) 按画布分组，避免每次渲染 O(sheets × N) filter
  const groupedSheets = useMemo(() => {
    if (!outline) return [];
    const bySheet = new Map<string, OutlineNode[]>();
    for (const n of outline.nodes) {
      let arr = bySheet.get(n.sheetId);
      if (!arr) {
        arr = [];
        bySheet.set(n.sheetId, arr);
      }
      arr.push(n);
    }
    return outline.sheets.map((s) => ({
      sheet: s,
      nodes: bySheet.get(s.sheetId) ?? [],
    }));
  }, [outline]);

  const flatRows = useMemo<FlatOutlineRow[]>(() => {
    if (!outline || outline.nodes.length <= OUTLINE_WINDOW_THRESHOLD) return [];
    const rows: FlatOutlineRow[] = [];
    for (const g of groupedSheets) {
      rows.push({ kind: 'sheet', key: `s:${g.sheet.sheetId}`, title: g.sheet.title });
      for (const n of g.nodes) {
        rows.push({ kind: 'node', key: `n:${n.topicId}`, node: n });
      }
    }
    return rows;
  }, [outline, groupedSheets]);

  const isWindowed = flatRows.length > 0;

  useEffect(() => {
    if (!isWindowed || !bodyRef.current) return;
    setViewportH(bodyRef.current.clientHeight || 480);
    const focusIdx = flatRows.findIndex(
      (r) => r.kind === 'node' && r.node.topicId === hit.topicId,
    );
    if (focusIdx >= 0) {
      const targetTop = Math.max(0, focusIdx * OUTLINE_EST_ROW_H - 180);
      bodyRef.current.scrollTop = targetTop;
      setScrollTop(targetTop);
    }
  }, [isWindowed, flatRows, hit.topicId]);

  const startIdx = isWindowed
    ? Math.max(0, Math.floor(scrollTop / OUTLINE_EST_ROW_H) - OUTLINE_OVERSCAN)
    : 0;
  const visibleCount = Math.ceil(viewportH / OUTLINE_EST_ROW_H) + OUTLINE_OVERSCAN * 2;
  const endIdx = isWindowed ? Math.min(flatRows.length, startIdx + visibleCount) : 0;

  return (
    <div
      ref={bodyRef}
      className="preview__body"
      key={`outline:${hit.fileId}`}
      onScroll={
        isWindowed
          ? (e) => {
              setScrollTop(e.currentTarget.scrollTop);
              setViewportH(e.currentTarget.clientHeight || 480);
            }
          : undefined
      }
    >
      {loading && !outline && (
        <div className="tree">
          <div className="tr tr--skel" style={lv(0)} aria-hidden="true">
            <span />
            <span />
          </div>
          <div className="tr tr--skel" style={lv(1)} aria-hidden="true">
            <span />
            <span />
          </div>
        </div>
      )}
      {error && <p className="preview__error">{error}</p>}
      {outline && !isWindowed && (
        <div className="outline">
          {groupedSheets.map(({ sheet, nodes }) => (
            <section key={sheet.sheetId} className="outline__sheet">
              <div className="outline__sheet-title">{sheet.title}</div>
              <div className="tree">
                {nodes.map((n) => (
                  <OutlineRow
                    key={n.topicId}
                    node={n}
                    hit={hit}
                    isFocus={n.topicId === hit.topicId}
                    focusRef={focusRef}
                  />
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
      {outline && isWindowed && (
        <div className="outline">
          <div
            className="tree"
            style={{
              paddingTop: startIdx * OUTLINE_EST_ROW_H,
              paddingBottom: Math.max(0, (flatRows.length - endIdx) * OUTLINE_EST_ROW_H),
            }}
          >
            {flatRows.slice(startIdx, endIdx).map((row) =>
              row.kind === 'sheet' ? (
                <div key={row.key} className="outline__sheet-title">
                  {row.title}
                </div>
              ) : (
                <OutlineRow
                  key={row.key}
                  node={row.node}
                  hit={hit}
                  isFocus={row.node.topicId === hit.topicId}
                  focusRef={focusRef}
                />
              ),
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function OutlineRow({
  node: n,
  hit,
  isFocus,
  focusRef,
}: {
  node: OutlineNode;
  hit: Hit;
  isFocus: boolean;
  focusRef: React.RefObject<HTMLDivElement | null>;
}) {
  return (
    <div
      ref={isFocus ? focusRef : undefined}
      className={`tr ${isFocus ? 'tr--focus' : 'tr--child'}`}
      style={lv(n.depth)}
    >
      <div className="tr__title">
        {isFocus ? <Highlight text={n.title} ranges={hit.titleRanges} /> : n.title}
      </div>
      {n.labels.length > 0 && (
        <div className="tr__labels">
          {n.labels.map((l) => (
            <span key={l} className="tag tag--label">
              {l}
            </span>
          ))}
        </div>
      )}
      {n.notes && <p className="tr__notes">{n.notes}</p>}
    </div>
  );
}
