import { motion } from 'motion/react';
import { StickyNote, Tag } from 'lucide-react';
import { useMemo } from 'react';
import type { LocalTree, TreeNode } from '../../lib/types';
import { TOPIC_KIND_LABEL } from './copy';
import { VB_EASE, useMotionOK } from './ui';

interface BranchTreeProps {
  tree: LocalTree;
  loading: boolean;
  onFocus: (topicId: string) => void;
}

function nodeKey(node: TreeNode): string {
  return `${node.topicId}:${node.title}`;
}

function NodeButton({
  node,
  variant,
  index,
  onFocus,
}: {
  node: TreeNode;
  variant: 'parent' | 'focus' | 'sibling' | 'child';
  index: number;
  onFocus: (topicId: string) => void;
}) {
  const ok = useMotionOK();
  return (
    <motion.button
      type="button"
      layout={ok ? 'position' : false}
      className={`vb-node vb-node--${variant}`}
      onClick={() => onFocus(node.topicId)}
      initial={ok ? { opacity: 0, y: 10 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.42, ease: VB_EASE, delay: ok ? 0.04 * index : 0 }}
      title={`在导图中聚焦「${node.title}」`}
    >
      <span className="vb-node__title">{node.title}</span>
      {variant === 'focus' ? (
        <span className="vb-node__meta">
          <span>{TOPIC_KIND_LABEL[node.kind]}</span>
          <span>·</span>
          <span>第 {node.depth + 1} 层</span>
          {node.labels.length > 0 ? (
            <>
              <span>·</span>
              <span>{node.labels.length} 个标签</span>
            </>
          ) : null}
        </span>
      ) : null}
    </motion.button>
  );
}

export function BranchTree({ tree, loading, onFocus }: BranchTreeProps) {
  const ok = useMotionOK();
  const focusKey = nodeKey(tree.focus);
  const siblings = useMemo(
    () => tree.siblings.slice(0, 6),
    [tree.siblings],
  );

  return (
    <div className="vb-tree" data-loading={loading}>
      {tree.parent ? (
        <>
          <div className="vb-tree__label">上一层</div>
          <NodeButton key={`parent-${nodeKey(tree.parent)}`} node={tree.parent} variant="parent" index={0} onFocus={onFocus} />
          <motion.span
            key={`stem-p-${focusKey}`}
            className="vb-tree__stem"
            initial={ok ? { scaleY: 0 } : false}
            animate={{ scaleY: 1 }}
            transition={{ duration: 0.4, ease: VB_EASE }}
          />
        </>
      ) : (
        <div className="vb-tree__label">这是这张画布的中心主题</div>
      )}

      <NodeButton key={`focus-${focusKey}`} node={tree.focus} variant="focus" index={1} onFocus={onFocus} />

      {siblings.length > 0 ? (
        <>
          <motion.span
            key={`stem-s-${focusKey}`}
            className="vb-tree__stem"
            initial={ok ? { scaleY: 0 } : false}
            animate={{ scaleY: 1 }}
            transition={{ duration: 0.4, ease: VB_EASE, delay: 0.08 }}
          />
          <motion.span
            key={`bus-s-${focusKey}`}
            className="vb-tree__bus"
            initial={ok ? { scaleX: 0 } : false}
            animate={{ scaleX: 1 }}
            transition={{ duration: 0.5, ease: VB_EASE, delay: 0.12 }}
          />
          <div className="vb-tree__label">同级主题</div>
          <div className="vb-nodes vb-nodes--row">
            {siblings.map((node, index) => (
              <NodeButton
                key={`sib-${nodeKey(node)}`}
                node={node}
                variant="sibling"
                index={index + 2}
                onFocus={onFocus}
              />
            ))}
          </div>
        </>
      ) : null}

      {tree.children.length > 0 ? (
        <>
          <motion.span
            key={`stem-c-${focusKey}`}
            className="vb-tree__stem"
            initial={ok ? { scaleY: 0 } : false}
            animate={{ scaleY: 1 }}
            transition={{ duration: 0.4, ease: VB_EASE, delay: 0.1 }}
          />
          <div className="vb-tree__label">下级分支 · {tree.children.length}</div>
          <div className="vb-nodes">
            {tree.children.map((node, index) => (
              <NodeButton
                key={`child-${nodeKey(node)}`}
                node={node}
                variant="child"
                index={index + 2}
                onFocus={onFocus}
              />
            ))}
          </div>
        </>
      ) : (
        <div className="vb-empty-hint">这个主题下面没有分支了</div>
      )}

      {tree.focus.notes ? (
        <div className="vb-slip">
          <div className="vb-slip__title">
            <StickyNote size={12} strokeWidth={1.8} />
            备注
          </div>
          <div className="vb-slip__text">{tree.focus.notes}</div>
        </div>
      ) : null}

      {tree.focus.labels.length > 0 ? (
        <div className="vb-labels">
          {tree.focus.labels.map((label) => (
            <span key={label} className="vb-tag vb-tag--label">
              <Tag size={10} strokeWidth={2} />
              {label}
            </span>
          ))}
        </div>
      ) : null}
    </div>
  );
}
