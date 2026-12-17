import type { RefObject } from 'react';
import type { IndexingStatus } from '../lib/types';
import { IconButton } from './ui/IconButton';
import { Icon } from './ui/Icon';

interface SearchBarProps {
  value: string;
  onChange: (v: string) => void;
  inputRef: RefObject<HTMLInputElement | null>;
  busy: boolean;
  indexing: IndexingStatus | null;
  settingsOpen: boolean;
  onToggleSettings: () => void;
}

export function SearchBar({
  value,
  onChange,
  inputRef,
  busy,
  indexing,
  settingsOpen,
  onToggleSettings,
}: SearchBarProps) {
  const indexingNow = indexing !== null && indexing.state !== 'idle';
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
      <IconButton label="目录与选项（Ctrl+,）" active={settingsOpen} onClick={onToggleSettings}>
        <Icon name="gear" size={18} />
      </IconButton>
      <div className={`searchbar__progress${busy ? ' is-on' : ''}`} aria-hidden="true" />
    </header>
  );
}
