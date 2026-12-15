import { AnimatePresence, motion } from 'motion/react';
import { ChevronDown, FileText, Layers, List, Search, Sparkles } from 'lucide-react';
import { useMemo, useState } from 'react';
import type { FileGroup, Hit, SearchResponse } from '../../lib/types';
import { DEGRADED_COPY, MATCH_BY_LABEL } from './copy';
import { flattenHits, splitHighlight } from './logic';
import { Segmented, VB_EASE, useMotionOK } from './ui';
import type { ResultViewMode } from './useXms';

function HitRow({
  hit,
  selected,
  onSelect,
}: {
  hit: Hit;
  selected: boolean;
  onSelect: (hit: Hit) => void;
}) {
  const ok = useMotionOK();
  const segments = useMemo(() => splitHighlight(hit.title, hit.titleRanges), [hit.title, hit.titleRanges]);
  const crumb = hit.breadcrumb.length > 0 ? hit.breadcrumb.slice(0, -1) : [];
  return (
    <motion.button
      type="button"
      className="vb-hit"
      data-on={selected}
      onClick={() => onSelect(hit)}
      initial={ok ? { opacity: 0, y: 8 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.36, ease: VB_EASE }}
    >
      {crumb.length > 0 ? (
        <span className="vb-hit__crumb">
          {crumb.map((part, index) => (
            <span key={`${hit.topicId}-c-${index}`}>
              {index > 0 ? ' › ' : ''}
              {part}
            </span>
          ))}
        </span>
      ) : null}
      <span className="vb-hit__title">
        {segments.map((segment, index) =>
          segment.hit ? (
            <mark key={index} className="vb-hit__mark">
              {segment.text}
            </mark>
          ) : (
            <span key={index}>{segment.text}</span>
          ),
        )}
      </span>
      {hit.snippet ? <span className="vb-hit__snippet">{hit.snippet}</span> : null}
      <span className="vb-hit__tags">
        {hit.matchedBy.map((by) => (
          <span key={by} className="vb-tag vb-tag--how">
            {MATCH_BY_LABEL[by]}
          </span>
        ))}
        {hit.labels.map((label) => (
          <span key={label} className="vb-tag">
            {label}
          </span>
        ))}
        {hit.fileStale ? <span className="vb-tag vb-tag--warn">磁盘上已改动</span> : null}
      </span>
    </motion.button>
  );
}

function GroupBlock({
  group,
  selectedTopicId,
  onSelect,
}: {
  group: FileGroup;
  selectedTopicId: string | null;
  onSelect: (hit: Hit) => void;
}) {
  const ok = useMotionOK();
  const [open, setOpen] = useState(true);
  return (
    <section className="vb-group">
      <button
        type="button"
        className="vb-group__head"
        data-open={open}
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
      >
        <FileText size={15} strokeWidth={1.7} />
        <span className="vb-group__name">{group.fileName}</span>
        <span className="vb-group__path">{group.relPath}</span>
        <span className="vb-group__count">{group.count} 处命中</span>
        <ChevronDown size={15} strokeWidth={1.8} className="vb-group__chev" />
      </button>
      <AnimatePresence initial={false}>
        {open ? (
          <motion.div
            className="vb-group__body"
            key="body"
            initial={ok ? { height: 0, opacity: 0 } : false}
            animate={{ height: 'auto', opacity: 1 }}
            exit={ok ? { height: 0, opacity: 0 } : undefined}
            transition={{ duration: 0.36, ease: VB_EASE }}
          >
            {group.hits.map((hit) => (
              <HitRow
                key={`${hit.fileId}-${hit.topicId}`}
                hit={hit}
                selected={hit.topicId === selectedTopicId}
                onSelect={onSelect}
              />
            ))}
          </motion.div>
        ) : null}
      </AnimatePresence>
    </section>
  );
}

export function Results({
  response,
  viewMode,
  onViewMode,
  selectedTopicId,
  onSelect,
  searching,
}: {
  response: SearchResponse;
  viewMode: ResultViewMode;
  onViewMode: (mode: ResultViewMode) => void;
  selectedTopicId: string | null;
  onSelect: (hit: Hit) => void;
  searching: boolean;
}) {
  const ok = useMotionOK();
  const flat = useMemo(() => flattenHits(response.groups), [response.groups]);
  const degraded = response.degraded ? DEGRADED_COPY[response.degraded.reason] : null;

  return (
    <div className="vb-results">
      <div className="vb-results__bar">
        <span className="vb-results__count">
          找到 <b>{response.total}</b> 个节点
        </span>
        <span>来自 {response.groups.length} 份导图</span>
        <span>用时 {response.tookMs} 毫秒</span>
        <span className="vb-meta__spacer" />
        <Segmented<ResultViewMode>
          ariaLabel="结果排布方式"
          value={viewMode}
          onChange={onViewMode}
          options={[
            { value: 'grouped', label: '按文件', icon: <Layers size={13} strokeWidth={1.8} /> },
            { value: 'flat', label: '平铺', icon: <List size={13} strokeWidth={1.8} /> },
          ]}
        />
      </div>

      {degraded ? (
        <div className="vb-note">
          <Sparkles size={14} strokeWidth={1.8} style={{ flex: '0 0 auto', marginTop: 2 }} />
          <span>{degraded}</span>
        </div>
      ) : null}

      {response.total === 0 ? (
        <div className="vb-blank">
          <Search size={26} strokeWidth={1.4} />
          <div className="vb-blank__title">没有找到相关节点</div>
          <div className="vb-blank__hint">
            换个说法试试，或把上方的目录胶囊取消勾选，检索范围会变大。
          </div>
        </div>
      ) : (
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={viewMode}
            initial={ok ? { opacity: 0, y: 12 } : false}
            animate={{ opacity: 1, y: 0 }}
            exit={ok ? { opacity: 0, y: -8 } : undefined}
            transition={{ duration: 0.34, ease: VB_EASE }}
            data-busy={searching}
          >
            {viewMode === 'grouped'
              ? response.groups.map((group) => (
                  <GroupBlock
                    key={group.fileId}
                    group={group}
                    selectedTopicId={selectedTopicId}
                    onSelect={onSelect}
                  />
                ))
              : flat.map((hit) => (
                  <HitRow
                    key={`${hit.fileId}-${hit.topicId}`}
                    hit={hit}
                    selected={hit.topicId === selectedTopicId}
                    onSelect={onSelect}
                  />
                ))}
          </motion.div>
        </AnimatePresence>
      )}
    </div>
  );
}
