import { useEffect, useRef, type CSSProperties } from 'react';
import type { TreeState } from '../hooks/useBranchTree';
import type { OutlineState } from '../hooks/useOutline';
import type { Hit, TreeNode } from '../lib/types';
import { collapseTrail, displayFileName } from '../utils/text';
import { Highlight } from './ui/Highlight';
import { Icon } from './ui/Icon';
import { Segmented, type SegmentedOption } from './ui/Segmented';

export type PreviewMode = 'local' | 'outline';

const MAX_CHILDREN = 8;
const MAX_SIBLINGS = 4;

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
export function BranchPreview({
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
}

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

  return (
    <div className="preview__body" key={`outline:${hit.fileId}`}>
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
      {outline && (
        <div className="outline">
          {outline.sheets.map((s) => {
            const sheetNodes = outline.nodes.filter((n) => n.sheetId === s.sheetId);
            return (
              <section key={s.sheetId} className="outline__sheet">
                <div className="outline__sheet-title">{s.title}</div>
                <div className="tree">
                  {sheetNodes.map((n) => {
                    const isFocus = n.topicId === hit.topicId;
                    return (
                      <div
                        key={n.topicId}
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
                  })}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}
