import type { Capsule, Directory } from '../lib/types';

export function capsuleKey(c: Pick<Capsule, 'dirId' | 'subdir'>): string {
  return `${c.dirId}:${c.subdir}`;
}

interface ScopeChipsProps {
  capsules: Capsule[];
  directories: Directory[];
  active: string[];
  onToggle: (key: string) => void;
  onClear: () => void;
}

/** 范围胶囊：多于一个子目录时才出现，点选即收窄检索范围 */
export function ScopeChips({ capsules, directories, active, onToggle, onClear }: ScopeChipsProps) {
  const usable = capsules.filter((c) => !c.excluded);
  if (usable.length < 2) return null;
  const multiDir = directories.filter((d) => d.enabled).length > 1;
  return (
    <div className="scope" role="group" aria-label="检索范围">
      <button
        type="button"
        className={`chip${active.length === 0 ? ' is-on' : ''}`}
        onClick={onClear}
        aria-pressed={active.length === 0}
      >
        全部
      </button>
      {usable.map((c) => {
        const key = capsuleKey(c);
        const on = active.includes(key);
        const dir = directories.find((d) => d.id === c.dirId);
        const prefix = multiDir && dir ? `${dir.alias ?? dir.path.split(/[\\/]/).pop() ?? ''} / ` : '';
        return (
          <button
            key={key}
            type="button"
            className={`chip${on ? ' is-on' : ''}`}
            onClick={() => onToggle(key)}
            aria-pressed={on}
          >
            {prefix}
            {c.displayName}
            <span className="chip__num">{c.fileCount}</span>
          </button>
        );
      })}
    </div>
  );
}
