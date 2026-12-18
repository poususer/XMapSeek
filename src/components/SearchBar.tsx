import type { RefObject } from 'react';
import type { IndexingStatus, SearchMode } from '../lib/types';
import { Icon } from './ui/Icon';
import { IconButton } from './ui/IconButton';
import { Segmented, type SegmentedOption } from './ui/Segmented';

const MODE_OPTIONS: readonly SegmentedOption<SearchMode>[] = [
  { value: 'hybrid', label: '混合', title: '关键词 + 语义融合检索（语义未就绪时自动降级）' },
  { value: 'lexical', label: '精确', title: '仅关键词、拼音与首字母检索' },
  { value: 'semantic', label: '语义', title: '优先语义向量召回' },
];

interface SearchBarProps {
  value: string;
  onChange: (v: string) => void;
  mode: SearchMode;
  onModeChange: (m: SearchMode) => void;
  semanticReady: boolean;
  inputRef: RefObject<HTMLInputElement | null>;
  busy: boolean;
  indexing: IndexingStatus | null;
  settingsOpen: boolean;
  onToggleSettings: () => void;
}

export function SearchBar({
  value,
  onChange,
  mode,
  onModeChange,
  semanticReady,
  inputRef,
  busy,
  indexing,
  settingsOpen,
  onToggleSettings,
}: SearchBarProps) {
  const indexingNow = indexing !== null && indexing.state !== 'idle';
  const modeOptions = MODE_OPTIONS.map((o) =>
    o.value === 'semantic' && !semanticReady
      ? { ...o, title: '语义模型尚未就绪，可在设置中开启或下载' }
      : o,
  );

  return (
    <header className="searchbar">
      <span className="searchbar__icon">
        <Icon name="search" size={22} />
      </span>
      <input
        ref={inputRef}
        className="searchbar__input"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="想找哪根枝杈？中文 / 英文 / 拼音 / 首字母都行"
        maxLength={256}
        spellCheck={false}
        autoComplete="off"
        autoFocus
        aria-label="搜索思维导图"
      />
      {value && (
        <IconButton label="清空（Esc）" onClick={() => onChange('')} className="searchbar__clear">
          <Icon name="close" size={14} />
        </IconButton>
      )}
      {indexingNow && (
        <span className="pill pill--busy" title={indexing.currentFile ?? undefined}>
          <i className="pill__dot" />
          {indexing.state === 'scanning' ? '扫描中' : '索引中'}
          {indexing.total > 0 && (
            <span className="pill__num">
              {indexing.current}/{indexing.total}
            </span>
          )}
        </span>
      )}
      <Segmented
        label="检索模式"
        size="xs"
        options={modeOptions}
        value={mode}
        onChange={onModeChange}
      />
      <IconButton
        label="目录与选项（Ctrl+,）"
        data-settings-toggle="true"
        active={settingsOpen}
        onClick={onToggleSettings}
      >
        <Icon name="gear" size={18} />
      </IconButton>
      <div className={`searchbar__progress${busy ? ' is-on' : ''}`} aria-hidden="true" />
    </header>
  );
}
