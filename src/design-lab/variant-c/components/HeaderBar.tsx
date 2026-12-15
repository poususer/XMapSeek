import { useRef } from 'react';
import { motion } from 'motion/react';
import { Search, SlidersHorizontal, X } from 'lucide-react';
import type { IndexingStatus, SearchMode, SemanticStatus } from '../../../lib/types';
import { INDEXING_STATE_LABELS, SEARCH_MODE_META } from '../i18n';
import { SegmentedControl } from './UiPrimitives';
import styles from '../variant-c.module.css';

interface HeaderBarProps {
  query: string;
  onQueryChange: (val: string) => void;
  searchMode: SearchMode;
  onSearchModeChange: (mode: SearchMode) => void;
  searching: boolean;
  indexingStatus: IndexingStatus;
  semanticStatus: SemanticStatus | null;
  onOpenStudio: () => void;
  onBrandClick: () => void;
}

export function HeaderBar({
  query,
  onQueryChange,
  searchMode,
  onSearchModeChange,
  searching,
  indexingStatus,
  semanticStatus,
  onOpenStudio,
  onBrandClick,
}: HeaderBarProps) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const isBusy = indexingStatus.state !== 'idle' || searching;

  const statusText =
    indexingStatus.state !== 'idle'
      ? INDEXING_STATE_LABELS[indexingStatus.state]
      : semanticStatus?.ready
        ? '工坊 · 语义就绪'
        : '工坊与目录';

  return (
    <header className={styles.headerRow}>
      <button
        type="button"
        className={styles.brandMark}
        onClick={onBrandClick}
        title="返回总览并重置筛选"
      >
        <span className={styles.sealStamp} aria-hidden="true">
          笺
        </span>
        <span className={styles.brandText}>
          <span className={styles.brandTitle}>笺络</span>
          <span className={styles.brandSub}>XMapSeek</span>
        </span>
      </button>

      <div className={styles.searchBarWrap} role="search">
        <motion.span
          className={styles.searchIconBox}
          animate={searching ? { rotate: [0, -12, 12, 0] } : { rotate: 0 }}
          transition={searching ? { duration: 0.7, repeat: Infinity } : { duration: 0.2 }}
        >
          <Search size={18} strokeWidth={2} />
        </motion.span>

        <input
          ref={inputRef}
          type="text"
          className={styles.searchInput}
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder="搜索导图主题、备注、标签，或输入拼音首字母…"
          aria-label="搜索思维导图节点"
        />

        {query.length > 0 && (
          <motion.button
            type="button"
            initial={{ opacity: 0, scale: 0.8 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.8 }}
            className={styles.searchClearBtn}
            aria-label="清空搜索词"
            onClick={() => {
              onQueryChange('');
              inputRef.current?.focus();
            }}
          >
            <X size={14} />
          </motion.button>
        )}

        <span className={styles.searchDivider} aria-hidden="true" />

        <SegmentedControl<SearchMode>
          ariaLabel="检索模式"
          layoutGroupId="vc-search-mode"
          value={searchMode}
          onChange={onSearchModeChange}
          options={(['hybrid', 'lexical', 'semantic'] as SearchMode[]).map((mode) => ({
            value: mode,
            label: SEARCH_MODE_META[mode].label,
            title: SEARCH_MODE_META[mode].shortDesc,
          }))}
        />
      </div>

      <div className={styles.headerActions}>
        <motion.button
          type="button"
          whileHover={{ y: -1 }}
          whileTap={{ scale: 0.98 }}
          className={styles.studioTrigger}
          onClick={onOpenStudio}
        >
          <span className={`${styles.pulseDot} ${isBusy ? styles.pulseDotBusy : ''}`} />
          <span>{statusText}</span>
          <SlidersHorizontal size={14} style={{ color: 'var(--vc-ink-muted)' }} />
        </motion.button>
      </div>
    </header>
  );
}
