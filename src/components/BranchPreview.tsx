import type { CSSProperties } from 'react';
import type { Hit, TreeNode } from '../lib/types';
import type { TreeState } from '../hooks/useBranchTree';
import { collapseTrail, displayFileName } from '../utils/text';
import { Highlight } from './ui/Highlight';
import { Icon } from './ui/Icon';

const MAX_CHILDREN = 8;
const MAX_SIBLINGS = 4;

function lv(n: number): CSSProperties {
  return { '--lv': Math.min(n, 7) } as CSSProperties;
}

interface BranchPreviewProps {
  hit: Hit | null;
  state: TreeState;
}

/** 局部枝杈预览：祖先链 → 命中节点 → 子节点 → 同级，一眼确认“没找错” */
export function BranchPreview({ hit, state }: BranchPreviewProps) {
  if (!hit) {
    return (
      <aside className="preview preview--empty">
        <Icon name="branch" size={28} />
        <p>选中一条结果，这里会展开它所在的枝杈</p>
      </aside>
    );
  }
  const { tree, loading, error } = state;
  const sheet = hit.breadcrumb[0] ?? hit.sheetTitle;
  // 祖先链用命中自带的面包屑即可立即渲染，无需等待局部树
  const ancestors = collapseTrail(hit.breadcrumb.slice(1, -1));
  const focus: TreeNode | null = tree?.focus ?? null;
  const children = tree?.children ?? [];
  const siblings = tree?.siblings ?? [];
  const focusLv = ancestors.length;

  return (
    <aside className="preview" aria-label="枝杈预览">
      <div className="preview__head">
        <Icon name="file" size={14} />
        <span className="preview__file" title={hit.relPath}>
          {displayFileName(hit.fileName)}
        </span>
        <span className="preview__sheet">{sheet}</span>
      </div>

      <div className="preview__body" key={`${hit.fileId}:${hit.topicId}`}>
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
    </aside>
  );
}
