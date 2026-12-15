import { AnimatePresence, motion } from 'motion/react';
import { Copy, ExternalLink, LocateFixed, Network } from 'lucide-react';
import { useMemo } from 'react';
import type { Hit, LocalTree, Outline } from '../../lib/types';
import { BranchTree } from './BranchTree';
import { buildOutlineSheets, totalOutlineNodes } from './logic';
import { Switch, VB_EASE, useMotionOK } from './ui';
import type { InspectorTab } from './useXms';

function OutlineRow({
  topicId,
  title,
  depth,
  selected,
  onFocus,
}: {
  topicId: string;
  title: string;
  depth: number;
  selected: boolean;
  onFocus: (topicId: string) => void;
}) {
  return (
    <button
      type="button"
      className="vb-outline__row"
      data-on={selected}
      style={{ paddingLeft: 8 + depth * 16 }}
      onClick={() => onFocus(topicId)}
    >
      <span className="vb-outline__rail" aria-hidden="true" />
      <span className="vb-outline__title">{title}</span>
    </button>
  );
}

function OutlineView({
  outline,
  loading,
  selectedTopicId,
  onFocus,
}: {
  outline: Outline | null;
  loading: boolean;
  selectedTopicId: string | null;
  onFocus: (topicId: string) => void;
}) {
  const sheets = useMemo(() => (outline ? buildOutlineSheets(outline) : []), [outline]);
  if (loading && !outline) {
    return (
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div className="vb-skel" style={{ width: '46%' }} />
        <div className="vb-skel" style={{ width: '82%' }} />
        <div className="vb-skel" style={{ width: '68%' }} />
        <div className="vb-skel" style={{ width: '74%' }} />
      </div>
    );
  }
  if (!outline) {
    return <div className="vb-empty-hint">暂时读不到这份导图的完整大纲</div>;
  }
  const total = totalOutlineNodes(sheets);
  return (
    <div>
      <div className="vb-outline__sheethead">
        <Network size={13} strokeWidth={1.8} />
        <span>整图只读大纲 · 共 {total} 个节点</span>
      </div>
      {sheets.map((sheet) => (
        <div className="vb-outline__sheet" key={sheet.sheetId}>
          <div className="vb-outline__sheethead">
            <span>{sheet.title}</span>
            <span className="vb-outline__count">{sheet.nodeCount} 个节点</span>
          </div>
          {sheet.roots.map((root) => (
            <OutlineBranch
              key={root.node.topicId}
              topic={root}
              selectedTopicId={selectedTopicId}
              onFocus={onFocus}
            />
          ))}
        </div>
      ))}
    </div>
  );
}

function OutlineBranch({
  topic,
  selectedTopicId,
  onFocus,
}: {
  topic: ReturnType<typeof buildOutlineSheets>[number]['roots'][number];
  selectedTopicId: string | null;
  onFocus: (topicId: string) => void;
}) {
  return (
    <>
      <OutlineRow
        topicId={topic.node.topicId}
        title={topic.node.title}
        depth={topic.node.depth}
        selected={topic.node.topicId === selectedTopicId}
        onFocus={onFocus}
      />
      {topic.children.map((child) => (
        <OutlineBranch
          key={child.node.topicId}
          topic={child}
          selectedTopicId={selectedTopicId}
          onFocus={onFocus}
        />
      ))}
    </>
  );
}

export function Inspector({
  hit,
  tree,
  treeLoading,
  treeError,
  outline,
  outlineLoading,
  tab,
  onTab,
  locateEnabled,
  onLocateChange,
  onFocusTopic,
  onCopyBranch,
  onOpen,
}: {
  hit: Hit | null;
  tree: LocalTree | null;
  treeLoading: boolean;
  treeError: { title: string; hint: string } | null;
  outline: Outline | null;
  outlineLoading: boolean;
  tab: InspectorTab;
  onTab: (tab: InspectorTab) => void;
  locateEnabled: boolean;
  onLocateChange: (enabled: boolean) => void;
  onFocusTopic: (topicId: string) => void;
  onCopyBranch: () => void;
  onOpen: (locate: boolean) => void;
}) {
  const ok = useMotionOK();
  const fileId = hit?.fileId ?? null;

  return (
    <aside className="vb-inspector" aria-label="选中节点">
      <div className="vb-inspector__head">
        <div className="vb-inspector__file" title={hit?.relPath}>
          {hit ? hit.relPath : '未选中节点'}
        </div>
        <div className="vb-tabs" role="tablist" aria-label="节点视图">
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'branch'}
            data-on={tab === 'branch'}
            className="vb-tab"
            onClick={() => onTab('branch')}
          >
            局部导图
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'outline'}
            data-on={tab === 'outline'}
            className="vb-tab"
            onClick={() => onTab('outline')}
          >
            整图大纲
          </button>
        </div>
      </div>

      <div className="vb-inspector__body">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={`${tab}-${hit?.topicId ?? 'none'}`}
            initial={ok ? { opacity: 0, y: 10 } : false}
            animate={{ opacity: 1, y: 0 }}
            exit={ok ? { opacity: 0, y: -8 } : undefined}
            transition={{ duration: 0.3, ease: VB_EASE }}
          >
            {tab === 'branch' ? (
              treeError ? (
                <div className="vb-note">
                  <span>
                    {treeError.title}。{treeError.hint}
                  </span>
                </div>
              ) : tree ? (
                <BranchTree
                  tree={tree}
                  loading={treeLoading}
                  onFocus={(topicId) => fileId !== null && onFocusTopic(topicId)}
                />
              ) : (
                <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                  <div className="vb-skel" style={{ width: '52%' }} />
                  <div className="vb-skel" style={{ width: '88%', height: 22 }} />
                  <div className="vb-skel" style={{ width: '66%' }} />
                </div>
              )
            ) : (
              <OutlineView
                outline={outline}
                loading={outlineLoading}
                selectedTopicId={hit?.topicId ?? null}
                onFocus={(topicId) => fileId !== null && onFocusTopic(topicId)}
              />
            )}
          </motion.div>
        </AnimatePresence>
      </div>

      <div className="vb-inspector__foot">
        <button type="button" className="vb-btn vb-btn--paper vb-btn--sm" onClick={onCopyBranch} disabled={!hit}>
          <Copy size={13} strokeWidth={1.8} />
          复制分支
        </button>
        <button type="button" className="vb-btn vb-btn--ink vb-btn--sm" onClick={() => onOpen(false)} disabled={!hit}>
          <ExternalLink size={13} strokeWidth={1.8} />
          用 XMind 打开
        </button>
        <span className="vb-meta__spacer" />
        <Switch checked={locateEnabled} onChange={onLocateChange} label="打开时定位" />
      </div>

      {locateEnabled ? (
        <div className="vb-note vb-note--plain" style={{ margin: '0 14px 12px' }}>
          <LocateFixed size={13} strokeWidth={1.8} style={{ flex: '0 0 auto', marginTop: 2 }} />
          <span>打开导图后会顺便把光标停在当前节点，剪贴板内容保持不变。</span>
        </div>
      ) : null}
    </aside>
  );
}
