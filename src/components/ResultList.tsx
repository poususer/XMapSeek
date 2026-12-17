import { useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import type { Hit } from '../lib/types';
import { matchTags } from '../utils/labels';
import { displayFileName, findRanges } from '../utils/text';
import { Highlight } from './ui/Highlight';
import { Icon } from './ui/Icon';

interface ResultListProps {
  hits: Hit[];
  query: string;
  selected: number;
  stale: boolean;
  onSelect: (i: number) => void;
  onOpen: (i: number) => void;
}

export function hitKey(h: Hit): string {
  return `${h.fileId}:${h.topicId}`;
}

export function ResultList({ hits, query, selected, stale, onSelect, onOpen }: ResultListProps) {
  const listRef = useRef<HTMLUListElement>(null);
  const rows = useRef(new Map<string, HTMLLIElement>());
  const [cursor, setCursor] = useState<{ y: number; h: number } | null>(null);

  const current = hits[selected];
  const currentKey = current ? hitKey(current) : null;

  // 选中光标：单个滑块在行间平滑移动，并保证选中行可见
  useLayoutEffect(() => {
    const box = listRef.current;
    const el = currentKey ? rows.current.get(currentKey) : undefined;
    if (!box || !el) {
      setCursor(null);
      return;
    }
    setCursor({ y: el.offsetTop, h: el.offsetHeight });
    const top = el.offsetTop;
    const bottom = top + el.offsetHeight;
    if (top < box.scrollTop + 6) box.scrollTop = Math.max(0, top - 6);
    else if (bottom > box.scrollTop + box.clientHeight - 6) {
      box.scrollTop = bottom - box.clientHeight + 6;
    }
  }, [currentKey, hits]);

  return (
    <ul
      ref={listRef}
      className={`results${stale ? ' is-stale' : ''}`}
      role="listbox"
      aria-label="检索结果"
    >
      <li
        className="results__cursor"
        aria-hidden="true"
        style={
          cursor
            ? { transform: `translateY(${cursor.y}px)`, height: cursor.h, opacity: 1 }
            : { opacity: 0 }
        }
      />
      {hits.map((hit, i) => (
        <ResultRow
          key={hitKey(hit)}
          hit={hit}
          index={i}
          query={query}
          selected={i === selected}
          refCb={(el) => {
            const k = hitKey(hit);
            if (el) rows.current.set(k, el);
            else rows.current.delete(k);
          }}
          onSelect={() => onSelect(i)}
          onOpen={() => onOpen(i)}
        />
      ))}
    </ul>
  );
}

interface RowProps {
  hit: Hit;
  index: number;
  query: string;
  selected: boolean;
  refCb: (el: HTMLLIElement | null) => void;
  onSelect: () => void;
  onOpen: () => void;
}

function ResultRow({ hit, index, query, selected, refCb, onSelect, onOpen }: RowProps) {
  const trail = hit.breadcrumb.slice(1, -1);
  const shownTrail = trail.length > 3 ? ['…', ...trail.slice(-2)] : trail;
  const tags = matchTags(hit.matchedBy);
  const notesOnly = hit.matchedBy.includes('notes') && hit.snippet;
  return (
    <li
      ref={refCb}
      role="option"
      aria-selected={selected}
      className={`row${selected ? ' is-selected' : ''}`}
      style={{ '--i': Math.min(index, 8) } as CSSProperties}
      onMouseMove={selected ? undefined : onSelect}
      onClick={onSelect}
      onDoubleClick={onOpen}
    >
      <div className="row__main">
        <div className="row__title">
          <Highlight text={hit.title} ranges={hit.titleRanges} />
        </div>
        <div className="row__meta">
          <Icon name="file" size={12} />
          <span className="row__file">{displayFileName(hit.fileName)}</span>
          {shownTrail.map((t, i) => (
            <span key={`${t}-${i}`} className="row__crumb">
              <i className="row__sep">›</i>
              {t}
            </span>
          ))}
        </div>
        {notesOnly && (
          <div className="row__snippet">
            <Highlight text={hit.snippet} ranges={findRanges(hit.snippet, query)} />
          </div>
        )}
      </div>
      <div className="row__side">
        {hit.fileStale && <span className="tag tag--warn">待更新</span>}
        {tags.slice(0, 2).map((t) => (
          <span key={t} className="tag">
            {t}
          </span>
        ))}
        {index < 9 && <span className="row__num">{index + 1}</span>}
      </div>
    </li>
  );
}
