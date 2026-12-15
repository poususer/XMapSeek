import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { ChevronDown, FileText, Layers, List } from 'lucide-react';
import type { FileGroup, Hit, Id, SearchResponse } from '../../../lib/types';
import {
  DEGRADED_REASON_TEXT,
  MATCH_BY_LABELS,
  splitHighlightSegments,
} from '../i18n';
import type { ActiveSelection, ResultViewMode } from '../types';
import { SegmentedControl } from './UiPrimitives';
import styles from '../variant-c.module.css';

interface ResultStreamProps {
  query: string;
  searchResponse: SearchResponse | null;
  searching: boolean;
  viewMode: ResultViewMode;
  onViewModeChange: (mode: ResultViewMode) => void;
  selection: ActiveSelection | null;
  onSelectHit: (hit: Hit) => void;
  onOpenSemanticConfig: () => void;
}

function HighlightedTitle({
  title,
  ranges,
}: {
  title: string;
  ranges: [number, number][];
}) {
  const segments = splitHighlightSegments(title, ranges);
  return (
    <>
      {segments.map((seg, idx) =>
        seg.highlighted ? (
          <mark key={idx} className={styles.highlightMark}>
            {seg.text}
          </mark>
        ) : (
          <span key={idx}>{seg.text}</span>
        ),
      )}
    </>
  );
}

function HitCard({
  hit,
  active,
  flat,
  onClick,
}: {
  hit: Hit;
  active: boolean;
  flat: boolean;
  onClick: () => void;
}) {
  const crumbTrail =
    hit.breadcrumb.length > 1
      ? hit.breadcrumb.slice(0, -1).join(' › ')
      : hit.sheetTitle;

  return (
    <motion.button
      type="button"
      layout
      initial={{ opacity: 0, y: 5 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
      className={`${styles.hitCard} ${flat ? styles.hitCardFlat : ''} ${active ? styles.hitCardActive : ''}`}
      onClick={onClick}
    >
      {active && (
        <motion.span
          layoutId="vc-active-hit-bar"
          className={styles.hitCardActiveBar}
          transition={{ type: 'spring', stiffness: 460, damping: 34 }}
        />
      )}

      <div className={styles.hitBreadcrumb}>
        {flat && (
          <span style={{ color: 'var(--vc-ink-secondary)', fontWeight: 600 }}>
            {hit.fileName.replace(/\.xmind$/i, '')} ·
          </span>
        )}
        <span>{crumbTrail}</span>
      </div>

      <div className={styles.hitTitle}>
        <HighlightedTitle title={hit.title} ranges={hit.titleRanges} />
      </div>

      {hit.snippet && <div className={styles.hitSnippet}>{hit.snippet}</div>}

      <div className={styles.hitFooterRow}>
        {hit.matchedBy.slice(0, 2).map((reason) => (
          <span
            key={reason}
            className={`${styles.matchBadge} ${reason === 'semantic' ? styles.matchBadgeSemantic : ''}`}
          >
            {MATCH_BY_LABELS[reason]}
          </span>
        ))}
        {hit.labels.slice(0, 2).map((lb) => (
          <span key={lb} className={styles.topicLabelChip}>
            #{lb}
          </span>
        ))}
      </div>
    </motion.button>
  );
}

export function ResultStream({
  query,
  searchResponse,
  searching,
  viewMode,
  onViewModeChange,
  selection,
  onSelectHit,
  onOpenSemanticConfig,
}: ResultStreamProps) {
  const [collapsedFiles, setCollapsedFiles] = useState<Set<Id>>(() => new Set());

  // Keep only the top file groups expanded if there are many files; for small result sets keep all expanded
  useEffect(() => {
    if (!searchResponse) return;
    if (searchResponse.groups.length > 4) {
      const collapsed = new Set<Id>();
      searchResponse.groups.slice(2).forEach((g) => collapsed.add(g.fileId));
      setCollapsedFiles(collapsed);
    } else {
      setCollapsedFiles(new Set());
    }
  }, [searchResponse?.groups.length, query]);

  const toggleGroup = (fileId: Id) => {
    setCollapsedFiles((prev) => {
      const next = new Set(prev);
      if (next.has(fileId)) next.delete(fileId);
      else next.add(fileId);
      return next;
    });
  };

  const hasQuery = query.trim().length > 0;
  const total = searchResponse?.total ?? 0;

  return (
    <aside className={styles.resultPane} aria-label="检索结果列表">
      <div className={styles.resultPaneHeader}>
        <div className={styles.resultSummary}>
          <span className={styles.resultSummaryCount}>
            {hasQuery ? (searching ? '寻脉中…' : `${total} 处命中`) : '检索结果'}
          </span>
          {hasQuery && searchResponse && !searching && (
            <span className={styles.resultSummaryMeta}>
              {searchResponse.groups.length} 份导图 · {searchResponse.tookMs} 毫秒
            </span>
          )}
        </div>

        <SegmentedControl<ResultViewMode>
          ariaLabel="结果组织方式"
          layoutGroupId="vc-view-mode"
          compact
          value={viewMode}
          onChange={onViewModeChange}
          options={[
            { value: 'grouped', label: '按文件', icon: <Layers size={12} /> },
            { value: 'flat', label: '平铺', icon: <List size={12} /> },
          ]}
        />
      </div>

      <AnimatePresence initial={false}>
        {hasQuery && searchResponse?.degraded && (
          <motion.div
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: 'auto', opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.2 }}
            style={{ overflow: 'hidden', flexShrink: 0 }}
          >
            <div className={styles.degradedWhisper}>
              <span>{DEGRADED_REASON_TEXT[searchResponse.degraded.reason]}</span>
              {(searchResponse.degraded.reason === 'semanticOff' ||
                searchResponse.degraded.reason === 'modelMissing' ||
                searchResponse.degraded.reason === 'providerError') && (
                <button
                  type="button"
                  className={styles.degradedActionLink}
                  onClick={onOpenSemanticConfig}
                >
                  去开启
                </button>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <div className={styles.resultScroll}>
        {!hasQuery ? (
          <div
            style={{
              padding: '44px 18px',
              textAlign: 'center',
              color: 'var(--vc-ink-muted)',
              fontSize: 13,
              lineHeight: 1.7,
            }}
          >
            在上方搜索栏输入任意主题、拼音或标签，匹配的导图将在此按文件归拢呈现。
          </div>
        ) : searchResponse && searchResponse.hits.length === 0 && !searching ? (
          <div
            style={{
              padding: '44px 18px',
              textAlign: 'center',
              color: 'var(--vc-ink-muted)',
              fontSize: 13,
              lineHeight: 1.7,
            }}
          >
            没有找到包含「{query.trim()}」的导图节点。
          </div>
        ) : viewMode === 'grouped' ? (
          (searchResponse?.groups ?? []).map((group: FileGroup) => {
            const isCollapsed = collapsedFiles.has(group.fileId);
            const hasActive =
              selection !== null && selection.fileId === group.fileId;

            return (
              <div
                key={group.fileId}
                className={`${styles.fileGroup} ${hasActive ? styles.fileGroupHasActive : ''}`}
              >
                <button
                  type="button"
                  className={styles.fileGroupHeader}
                  aria-expanded={!isCollapsed}
                  onClick={() => toggleGroup(group.fileId)}
                >
                  <motion.span
                    className={styles.fileGroupChevron}
                    animate={{ rotate: isCollapsed ? -90 : 0 }}
                    transition={{ duration: 0.18 }}
                  >
                    <ChevronDown size={15} />
                  </motion.span>
                  <FileText
                    size={15}
                    style={{
                      color: hasActive ? 'var(--vc-vermilion)' : 'var(--vc-ink-muted)',
                      flexShrink: 0,
                    }}
                  />
                  <div className={styles.fileGroupTitleWrap}>
                    <span className={styles.fileGroupName}>
                      {group.fileName.replace(/\.xmind$/i, '')}
                    </span>
                    <span className={styles.fileGroupPath}>{group.relPath}</span>
                  </div>
                  <span className={styles.fileGroupCountBadge}>{group.count}</span>
                </button>

                <AnimatePresence initial={false}>
                  {!isCollapsed && (
                    <motion.div
                      initial={{ height: 0, opacity: 0 }}
                      animate={{ height: 'auto', opacity: 1 }}
                      exit={{ height: 0, opacity: 0 }}
                      transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
                      style={{ overflow: 'hidden' }}
                    >
                      <div className={styles.fileGroupBody}>
                        {group.hits.map((hit) => (
                          <HitCard
                            key={`${hit.fileId}-${hit.topicId}`}
                            hit={hit}
                            flat={false}
                            active={
                              selection?.fileId === hit.fileId &&
                              selection?.topicId === hit.topicId
                            }
                            onClick={() => onSelectHit(hit)}
                          />
                        ))}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            );
          })
        ) : (
          (searchResponse?.hits ?? []).map((hit) => (
            <HitCard
              key={`${hit.fileId}-${hit.topicId}`}
              hit={hit}
              flat
              active={
                selection?.fileId === hit.fileId && selection?.topicId === hit.topicId
              }
              onClick={() => onSelectHit(hit)}
            />
          ))
        )}
      </div>
    </aside>
  );
}
