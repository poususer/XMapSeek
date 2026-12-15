import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  ArrowUpRight,
  ChevronRight,
  Compass,
  Copy,
  ExternalLink,
  GitBranch,
  ListTree,
  Sparkles,
  Tag,
} from 'lucide-react';
import type { LocalTree, Outline, TreeNode } from '../../../lib/types';
import type { ActiveSelection, StageTab } from '../types';
import { FolioSwitch, SegmentedControl } from './UiPrimitives';
import styles from '../variant-c.module.css';

interface ConnectorPath {
  id: string;
  d: string;
  kind: 'parent' | 'child' | 'sibling';
  targetTopicId: string;
  endX: number;
  endY: number;
}

interface LivingBranchStageProps {
  selection: ActiveSelection | null;
  localTree: LocalTree | null;
  loadingTree: boolean;
  outline: Outline | null;
  loadingOutline: boolean;
  stageTab: StageTab;
  onStageTabChange: (tab: StageTab) => void;
  onFocusTopic: (topicId: string) => void;
  onCopyBranch: () => void;
  onOpenInXMind: (locate: boolean) => void;
  locateEnabled: boolean;
  onToggleLocate: (next: boolean) => void;
  onQuickSpark: (term: string) => void;
  isQueryEmpty: boolean;
}

const QUICK_SPARKS = ['索引', '检索', 'swdt', 'ONNX', '导图'];

function describeNodeRole(node: TreeNode): string {
  if (node.kind === 'root' || node.depth === 0) return '中心主题';
  if (node.kind === 'detached') return '游离主题';
  return `第 ${node.depth + 1} 层分支`;
}

export function LivingBranchStage({
  selection,
  localTree,
  loadingTree,
  outline,
  loadingOutline,
  stageTab,
  onStageTabChange,
  onFocusTopic,
  onCopyBranch,
  onOpenInXMind,
  locateEnabled,
  onToggleLocate,
  onQuickSpark,
  isQueryEmpty,
}: LivingBranchStageProps) {
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const focusRef = useRef<HTMLDivElement | null>(null);
  const parentRef = useRef<HTMLButtonElement | null>(null);
  const childRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const siblingRefs = useRef<Map<string, HTMLButtonElement>>(new Map());

  const [connectors, setConnectors] = useState<ConnectorPath[]>([]);
  const [hoveredTopicId, setHoveredTopicId] = useState<string | null>(null);
  const [activeSheetId, setActiveSheetId] = useState<string | null>(null);

  useEffect(() => {
    if (outline && outline.sheets.length > 0) {
      setActiveSheetId((prev) =>
        prev && outline.sheets.some((s) => s.sheetId === prev)
          ? prev
          : (outline.sheets[0]?.sheetId ?? null),
      );
    }
  }, [outline]);

  const computeConnectors = useCallback(() => {
    const container = canvasRef.current;
    const focusEl = focusRef.current;
    if (!container || !focusEl || !localTree) {
      setConnectors([]);
      return;
    }

    const base = container.getBoundingClientRect();
    const fRect = focusEl.getBoundingClientRect();
    const fLeft = fRect.left - base.left;
    const fRight = fRect.right - base.left;
    const fMidY = fRect.top - base.top + fRect.height / 2;
    const fBottom = fRect.bottom - base.top;
    const fCenterX = fRect.left - base.left + fRect.width / 2;

    const next: ConnectorPath[] = [];

    if (localTree.parent && parentRef.current) {
      const pRect = parentRef.current.getBoundingClientRect();
      const sx = pRect.right - base.left;
      const sy = pRect.top - base.top + pRect.height / 2;
      const ex = fLeft;
      const ey = fMidY;
      const dx = Math.max(36, (ex - sx) * 0.55);
      next.push({
        id: `parent-${localTree.parent.topicId}-${localTree.focus.topicId}`,
        d: `M ${sx} ${sy} C ${sx + dx} ${sy}, ${ex - dx} ${ey}, ${ex} ${ey}`,
        kind: 'parent',
        targetTopicId: localTree.parent.topicId,
        endX: ex,
        endY: ey,
      });
    }

    for (const child of localTree.children) {
      const cEl = childRefs.current.get(child.topicId);
      if (!cEl) continue;
      const cRect = cEl.getBoundingClientRect();
      const sx = fRight;
      const sy = fMidY;
      const ex = cRect.left - base.left;
      const ey = cRect.top - base.top + cRect.height / 2;
      const dx = Math.max(36, (ex - sx) * 0.52);
      next.push({
        id: `child-${localTree.focus.topicId}-${child.topicId}`,
        d: `M ${sx} ${sy} C ${sx + dx} ${sy}, ${ex - dx} ${ey}, ${ex} ${ey}`,
        kind: 'child',
        targetTopicId: child.topicId,
        endX: ex,
        endY: ey,
      });
    }

    for (const sib of localTree.siblings) {
      const sEl = siblingRefs.current.get(sib.topicId);
      if (!sEl) continue;
      const sRect = sEl.getBoundingClientRect();
      const sx = fCenterX;
      const sy = fBottom;
      const ex = sRect.left - base.left + sRect.width / 2;
      const ey = sRect.top - base.top;
      const midY = (sy + ey) / 2;
      next.push({
        id: `sib-${localTree.focus.topicId}-${sib.topicId}`,
        d: `M ${sx} ${sy} C ${sx} ${midY}, ${ex} ${midY}, ${ex} ${ey}`,
        kind: 'sibling',
        targetTopicId: sib.topicId,
        endX: ex,
        endY: ey,
      });
    }

    setConnectors(next);
  }, [localTree]);

  useLayoutEffect(() => {
    if (stageTab !== 'branch') return;
    const raf = window.requestAnimationFrame(computeConnectors);
    const container = canvasRef.current;
    if (!container || typeof ResizeObserver === 'undefined') {
      return () => window.cancelAnimationFrame(raf);
    }
    const observer = new ResizeObserver(() => computeConnectors());
    observer.observe(container);
    return () => {
      window.cancelAnimationFrame(raf);
      observer.disconnect();
    };
  }, [computeConnectors, stageTab, localTree]);

  const outlineNodesForSheet = useMemo(() => {
    if (!outline) return [];
    if (!activeSheetId) return outline.nodes;
    return outline.nodes.filter((n) => n.sheetId === activeSheetId);
  }, [outline, activeSheetId]);

  if (!selection) {
    return (
      <section className={styles.stagePane} aria-label="思维枝脉画布">
        <div className={styles.atlasHome}>
          <motion.div
            initial={{ opacity: 0, scale: 0.92 }}
            animate={{ opacity: 1, scale: 1 }}
            transition={{ duration: 0.45, ease: [0.22, 1, 0.36, 1] }}
            style={{
              width: 68,
              height: 68,
              borderRadius: '20px',
              background: 'var(--vc-vermilion-soft)',
              color: 'var(--vc-vermilion)',
              display: 'grid',
              placeItems: 'center',
              boxShadow: 'inset 0 0 0 1px var(--vc-vermilion-border)',
            }}
          >
            <Compass size={30} strokeWidth={1.6} />
          </motion.div>
          <h2 className={styles.atlasHomeTitle}>
            {isQueryEmpty ? '落笔寻脉，一念直达导图枝节' : '暂无匹配节点'}
          </h2>
          <p className={styles.atlasHomeSub}>
            {isQueryEmpty
              ? '输入关键词、拼音全拼或首字母，即可在活体枝脉画布中展开上下文分支，一键复制大纲或直跳 XMind 原文件。'
              : '可尝试换一个关键词、取消上方目录筛选，或切换至「精确 / 混合」检索模式。'}
          </p>
          <div className={styles.sparkRow}>
            {QUICK_SPARKS.map((term) => (
              <motion.button
                key={term}
                type="button"
                whileHover={{ y: -2 }}
                whileTap={{ scale: 0.97 }}
                className={styles.sparkChip}
                onClick={() => onQuickSpark(term)}
              >
                <Sparkles size={12} style={{ color: 'var(--vc-vermilion)' }} />
                <span>试试「{term}」</span>
              </motion.button>
            ))}
          </div>
        </div>
      </section>
    );
  }

  const focusNode = localTree?.focus ?? null;

  return (
    <section className={styles.stagePane} aria-label="导图枝脉与大纲舞台">
      {/* Stage Top Bar: Interactive Breadcrumb + Branch/Outline Switch */}
      <div className={styles.stageHeader}>
        <nav className={styles.stageBreadcrumbTrail} aria-label="节点路径">
          <span
            style={{
              fontSize: 12,
              fontWeight: 600,
              color: 'var(--vc-ink-primary)',
              marginRight: 4,
              whiteSpace: 'nowrap',
            }}
          >
            {selection.fileName.replace(/\.xmind$/i, '')}
          </span>
          {(localTree?.path ?? []).map((crumb, idx, arr) => {
            const isLast = idx === arr.length - 1;
            const clickable = Boolean(crumb.topicId) && !isLast;
            return (
              <span
                key={`${crumb.topicId ?? 'sheet'}-${idx}`}
                style={{ display: 'inline-flex', alignItems: 'center', gap: 3, minWidth: 0 }}
              >
                <ChevronRight size={13} className={styles.crumbSep} />
                <button
                  type="button"
                  disabled={!clickable}
                  className={`${styles.crumbBtn} ${isLast ? styles.crumbBtnCurrent : ''}`}
                  title={crumb.title}
                  onClick={() => {
                    if (crumb.topicId) onFocusTopic(crumb.topicId);
                  }}
                >
                  {crumb.title}
                </button>
              </span>
            );
          })}
        </nav>

        <SegmentedControl<StageTab>
          ariaLabel="视图切换"
          layoutGroupId="vc-stage-tab"
          compact
          value={stageTab}
          onChange={onStageTabChange}
          options={[
            { value: 'branch', label: '局部枝脉', icon: <GitBranch size={13} /> },
            { value: 'outline', label: '整图大纲', icon: <ListTree size={13} /> },
          ]}
        />
      </div>

      {/* Main Stage Body: Living Organic Mind-Branch Canvas OR Read-Only Full Outline */}
      <AnimatePresence mode="wait" initial={false}>
        {stageTab === 'branch' ? (
          <motion.div
            key="stage-branch"
            ref={canvasRef}
            className={styles.canvasStage}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.22 }}
          >
            <div className={styles.canvasAtmosphere} />
            <div className={styles.canvasWatermark}>
              <Compass size={13} style={{ color: 'var(--vc-vermilion)' }} />
              <span>活体枝脉 · 点击任意相邻节点即可漫游焦点</span>
            </div>

            {/* Dynamic Organic Ink-Thread SVG Layer */}
            <svg
              className={styles.canvasSvg}
              style={{ position: 'absolute', inset: 0, pointerEvents: 'none' }}
              aria-hidden="true"
            >
              <defs>
                <linearGradient id="vc-parent-grad" x1="0%" y1="0%" x2="100%" y2="0%">
                  <stop offset="0%" stopColor="#8c8276" stopOpacity="0.6" />
                  <stop offset="100%" stopColor="#cc4125" stopOpacity="0.92" />
                </linearGradient>
                <linearGradient id="vc-child-grad" x1="0%" y1="0%" x2="100%" y2="0%">
                  <stop offset="0%" stopColor="#cc4125" stopOpacity="0.82" />
                  <stop offset="100%" stopColor="#1d6d68" stopOpacity="0.88" />
                </linearGradient>
              </defs>

              {/* Soft ambient compass circle behind focal area */}
              <circle
                cx="50%"
                cy="48%"
                r="138"
                fill="none"
                stroke="rgba(204, 65, 37, 0.08)"
                strokeWidth="1"
                strokeDasharray="3 6"
              />

              {connectors.map((c, idx) => {
                const isHot = hoveredTopicId === c.targetTopicId;
                const stroke =
                  c.kind === 'parent'
                    ? 'url(#vc-parent-grad)'
                    : c.kind === 'child'
                      ? 'url(#vc-child-grad)'
                      : 'rgba(90, 82, 72, 0.36)';
                return (
                  <g key={c.id}>
                    <motion.path
                      d={c.d}
                      fill="none"
                      stroke={stroke}
                      strokeWidth={isHot ? 2.6 : c.kind === 'sibling' ? 1.4 : 1.9}
                      strokeDasharray={c.kind === 'sibling' ? '4 5' : undefined}
                      strokeLinecap="round"
                      initial={{ pathLength: 0, opacity: 0 }}
                      animate={{ pathLength: 1, opacity: isHot ? 1 : 0.85 }}
                      transition={{
                        pathLength: {
                          duration: 0.5,
                          delay: idx * 0.045,
                          ease: [0.22, 1, 0.36, 1],
                        },
                        opacity: { duration: 0.25 },
                      }}
                    />
                    <motion.circle
                      cx={c.endX}
                      cy={c.endY}
                      r={isHot ? 4 : 3}
                      fill={
                        c.kind === 'parent'
                          ? '#cc4125'
                          : c.kind === 'child'
                            ? '#1d6d68'
                            : '#8c8276'
                      }
                      initial={{ scale: 0, opacity: 0 }}
                      animate={{ scale: 1, opacity: 0.9 }}
                      transition={{ delay: 0.28 + idx * 0.045, duration: 0.2 }}
                    />
                  </g>
                );
              })}
            </svg>

            {/* Interactive 3-Column Living Branch Nodes */}
            {localTree && !loadingTree ? (
              <AnimatePresence mode="wait">
                <motion.div
                  key={`${selection.fileId}-${localTree.focus.topicId}`}
                  className={styles.branchOverlay}
                  initial={{ opacity: 0, scale: 0.985 }}
                  animate={{ opacity: 1, scale: 1 }}
                  exit={{ opacity: 0, scale: 0.985 }}
                  transition={{ duration: 0.26, ease: [0.22, 1, 0.36, 1] }}
                >
                  {/* Column 1: Parent Lineage */}
                  <div className={styles.branchCol}>
                    <div className={styles.branchZoneLabel}>上级脉络</div>
                    {localTree.parent ? (
                      <motion.button
                        ref={parentRef}
                        type="button"
                        className={styles.canvasNodeBtn}
                        whileHover={{ x: -2, scale: 1.015 }}
                        whileTap={{ scale: 0.985 }}
                        onMouseEnter={() => setHoveredTopicId(localTree.parent?.topicId ?? null)}
                        onMouseLeave={() => setHoveredTopicId(null)}
                        onClick={() => {
                          if (localTree.parent) onFocusTopic(localTree.parent.topicId);
                        }}
                      >
                        <span className={styles.canvasNodeMeta}>
                          <span>{describeNodeRole(localTree.parent)}</span>
                          <ArrowUpRight size={12} />
                        </span>
                        <span className={styles.canvasNodeTitle}>{localTree.parent.title}</span>
                      </motion.button>
                    ) : (
                      <div className={styles.branchEmptyHint}>当前已是本画布中心主题</div>
                    )}
                  </div>

                  {/* Column 2: Focal Hero Node + Sibling Cluster */}
                  <div className={`${styles.branchCol} ${styles.branchColCenter}`}>
                    <motion.div
                      ref={focusRef}
                      className={styles.focalNodeCard}
                      initial={{ y: 8, opacity: 0 }}
                      animate={{ y: 0, opacity: 1 }}
                      transition={{ type: 'spring', stiffness: 360, damping: 28 }}
                    >
                      <div className={styles.focalBadgeRow}>
                        <span className={styles.focalTag}>
                          <Compass size={13} />
                          <span>当前焦点</span>
                        </span>
                        <span className={styles.focalDepthTag}>
                          {describeNodeRole(localTree.focus)}
                        </span>
                      </div>
                      <div className={styles.focalTitle}>{localTree.focus.title}</div>
                      {localTree.focus.labels.length > 0 && (
                        <div className={styles.hitFooterRow}>
                          {localTree.focus.labels.map((lb) => (
                            <span key={lb} className={styles.topicLabelChip}>
                              #{lb}
                            </span>
                          ))}
                        </div>
                      )}
                    </motion.div>

                    {localTree.siblings.length > 0 && (
                      <div className={styles.siblingCluster}>
                        <div className={styles.siblingZoneLabel}>
                          同级并行分支（{localTree.siblings.length}）
                        </div>
                        {localTree.siblings.slice(0, 3).map((sib) => (
                          <motion.button
                            key={sib.topicId}
                            ref={(el) => {
                              if (el) siblingRefs.current.set(sib.topicId, el);
                              else siblingRefs.current.delete(sib.topicId);
                            }}
                            type="button"
                            className={`${styles.canvasNodeBtn} ${styles.siblingNodeBtn}`}
                            whileHover={{ y: -1, scale: 1.01 }}
                            whileTap={{ scale: 0.985 }}
                            onMouseEnter={() => setHoveredTopicId(sib.topicId)}
                            onMouseLeave={() => setHoveredTopicId(null)}
                            onClick={() => onFocusTopic(sib.topicId)}
                          >
                            <span className={styles.canvasNodeTitle}>{sib.title}</span>
                          </motion.button>
                        ))}
                      </div>
                    )}
                  </div>

                  {/* Column 3: Child Branches */}
                  <div className={styles.branchCol}>
                    <div className={styles.branchZoneLabel}>
                      下级延展{localTree.children.length > 0 ? `（${localTree.children.length}）` : ''}
                    </div>
                    {localTree.children.length > 0 ? (
                      localTree.children.slice(0, 5).map((child, idx) => (
                        <motion.button
                          key={child.topicId}
                          ref={(el) => {
                            if (el) childRefs.current.set(child.topicId, el);
                            else childRefs.current.delete(child.topicId);
                          }}
                          type="button"
                          className={styles.canvasNodeBtn}
                          initial={{ opacity: 0, x: 10 }}
                          animate={{ opacity: 1, x: 0 }}
                          transition={{
                            delay: 0.06 + idx * 0.04,
                            duration: 0.28,
                            ease: [0.22, 1, 0.36, 1],
                          }}
                          whileHover={{ x: 3, scale: 1.015 }}
                          whileTap={{ scale: 0.985 }}
                          onMouseEnter={() => setHoveredTopicId(child.topicId)}
                          onMouseLeave={() => setHoveredTopicId(null)}
                          onClick={() => onFocusTopic(child.topicId)}
                        >
                          <span className={styles.canvasNodeTitle}>{child.title}</span>
                          <span className={styles.canvasNodeMeta}>
                            {child.hasChildren ? '含下级分支 · 点击进入' : '末端节点 · 点击聚焦'}
                          </span>
                        </motion.button>
                      ))
                    ) : (
                      <div className={styles.branchEmptyHint}>此节点已为当前分支末端</div>
                    )}
                  </div>
                </motion.div>
              </AnimatePresence>
            ) : (
              <div className={styles.atlasHome}>
                <span style={{ fontSize: 13, color: 'var(--vc-ink-muted)' }}>
                  正在展开枝脉上下文…
                </span>
              </div>
            )}
          </motion.div>
        ) : (
          <motion.div
            key="stage-outline"
            className={styles.outlineView}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.22 }}
          >
            {outline && outline.sheets.length > 0 && (
              <div className={styles.outlineSheetBar}>
                <span style={{ fontSize: 11.5, color: 'var(--vc-ink-muted)' }}>画布页签</span>
                {outline.sheets.map((sheet) => {
                  const active = sheet.sheetId === activeSheetId;
                  return (
                    <button
                      key={sheet.sheetId}
                      type="button"
                      className={`${styles.capsuleBtn} ${active ? styles.capsuleBtnActive : ''}`}
                      onClick={() => setActiveSheetId(sheet.sheetId)}
                    >
                      {sheet.title}
                    </button>
                  );
                })}
              </div>
            )}

            <div className={styles.outlineScroll}>
              {loadingOutline ? (
                <div className={styles.atlasHome}>
                  <span style={{ fontSize: 13, color: 'var(--vc-ink-muted)' }}>
                    正在读取整图只读大纲…
                  </span>
                </div>
              ) : (
                outlineNodesForSheet.map((node) => {
                  const isCurrent = node.topicId === selection.topicId;
                  return (
                    <button
                      key={node.topicId}
                      type="button"
                      className={`${styles.outlineRow} ${isCurrent ? styles.outlineRowActive : ''}`}
                      style={{ paddingLeft: 12 + Math.min(node.depth, 6) * 22 }}
                      onClick={() => onFocusTopic(node.topicId)}
                      onDoubleClick={() => {
                        onFocusTopic(node.topicId);
                        onStageTabChange('branch');
                      }}
                    >
                      <span className={styles.outlineBullet} />
                      <div className={styles.outlineRowContent}>
                        <div className={styles.outlineRowTitle}>{node.title}</div>
                        {node.notes && (
                          <div className={styles.outlineRowNotes}>{node.notes}</div>
                        )}
                        {node.labels.length > 0 && (
                          <div className={styles.hitFooterRow}>
                            {node.labels.map((lb) => (
                              <span key={lb} className={styles.topicLabelChip}>
                                #{lb}
                              </span>
                            ))}
                          </div>
                        )}
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Node Folio Footer: Notes + Labels + Primary Actions */}
      <footer className={styles.stageFolioFooter}>
        <div className={styles.folioNotesBlock}>
          <div className={styles.folioMetaTop}>
            <span className={styles.folioSectionTag}>节点备注</span>
            {focusNode && focusNode.labels.length > 0 && (
              <span
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 4,
                  fontSize: 11.5,
                  color: 'var(--vc-teal)',
                }}
              >
                <Tag size={11} />
                {focusNode.labels.join(' · ')}
              </span>
            )}
          </div>
          <p
            className={`${styles.folioNoteText} ${!focusNode?.notes ? styles.folioNoteEmpty : ''}`}
          >
            {focusNode?.notes || '该节点暂无附加备注内容'}
          </p>
        </div>

        <div className={styles.folioActions}>
          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            className={styles.btn}
            onClick={onCopyBranch}
          >
            <Copy size={15} />
            <span>复制分支 Markdown</span>
          </motion.button>

          <div className={styles.locateTogglePill}>
            <span>打开并定位</span>
            <FolioSwitch
              checked={locateEnabled}
              onChange={onToggleLocate}
              ariaLabel="打开原文件时自动定位节点"
            />
          </div>

          <motion.button
            type="button"
            whileTap={{ scale: 0.97 }}
            className={`${styles.btn} ${styles.btnPrimary}`}
            onClick={() => onOpenInXMind(locateEnabled)}
          >
            <ExternalLink size={15} />
            <span>打开原 XMind</span>
          </motion.button>
        </div>
      </footer>
    </section>
  );
}
