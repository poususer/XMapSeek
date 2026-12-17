import { useEffect, useRef, useState } from 'react';
import type { Capsule, Directory, Exclusion, Id } from '../lib/types';
import { Icon } from './ui/Icon';

export function capsuleKey(c: Pick<Capsule, 'dirId' | 'subdir'>): string {
  return `${c.dirId}:${c.subdir}`;
}

interface ScopeChipsProps {
  capsules: Capsule[];
  directories: Directory[];
  exclusions: Exclusion[];
  active: string[];
  onToggle: (key: string) => void;
  onClear: () => void;
  onExcludeCapsule: (c: Capsule) => void;
  onRestoreExclusion: (exclusionId: Id) => void;
}

/** 范围胶囊：支持左键筛范围、右键屏蔽子目录、一键恢复已屏蔽项 */
export function ScopeChips({
  capsules,
  directories,
  exclusions,
  active,
  onToggle,
  onClear,
  onExcludeCapsule,
  onRestoreExclusion,
}: ScopeChipsProps) {
  const [menu, setMenu] = useState<{ x: number; y: number; capsule: Capsule } | null>(null);
  const [restoreOpen, setRestoreOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const restoreRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menu && !restoreOpen) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (menu && menuRef.current && target && !menuRef.current.contains(target)) {
        setMenu(null);
      }
      if (restoreOpen && restoreRef.current && target && !restoreRef.current.contains(target)) {
        setRestoreOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setMenu(null);
        setRestoreOpen(false);
      }
    };
    document.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [menu, restoreOpen]);

  const usable = capsules.filter((c) => !c.excluded);
  if (usable.length < 2 && exclusions.length === 0) return null;

  const multiDir = directories.filter((d) => d.enabled).length > 1;

  return (
    <div className="scope" role="group" aria-label="检索范围">
      {usable.length >= 2 && (
        <>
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
            const prefix =
              multiDir && dir ? `${dir.alias ?? dir.path.split(/[\\/]/).pop() ?? ''} / ` : '';
            const canExclude = c.subdir !== '';
            return (
              <button
                key={key}
                type="button"
                className={`chip${on ? ' is-on' : ''}`}
                title={canExclude ? '左键筛选范围 · 右键屏蔽该目录' : '根直属文件（不可整体屏蔽）'}
                onClick={() => onToggle(key)}
                onContextMenu={(e) => {
                  if (!canExclude) return;
                  e.preventDefault();
                  setRestoreOpen(false);
                  setMenu({ x: e.clientX, y: e.clientY, capsule: c });
                }}
                aria-pressed={on}
              >
                {prefix}
                {c.displayName}
                <span className="chip__num">{c.fileCount}</span>
              </button>
            );
          })}
        </>
      )}

      {exclusions.length > 0 && (
        <div className="scope__restore" ref={restoreRef}>
          <button
            type="button"
            className={`chip chip--muted${restoreOpen ? ' is-on' : ''}`}
            onClick={() => {
              setMenu(null);
              setRestoreOpen((v) => !v);
            }}
            aria-expanded={restoreOpen}
            title="查看并恢复已屏蔽的目录或文件"
          >
            <Icon name="shield" size={12} />
            已屏蔽
            <span className="chip__num">{exclusions.length}</span>
          </button>
          {restoreOpen && (
            <div className="ctxmenu ctxmenu--pop" role="dialog" aria-label="恢复已屏蔽项目">
              <div className="ctxmenu__head">已屏蔽项目</div>
              {exclusions.map((ex) => (
                <div key={ex.id} className="ctxmenu__row">
                  <span className="tag">{ex.kind === 'dir' ? '目录' : '文件'}</span>
                  <span className="ctxmenu__path" title={ex.relPath}>
                    {ex.relPath}
                  </span>
                  <button
                    type="button"
                    className="linkbtn"
                    onClick={() => {
                      onRestoreExclusion(ex.id);
                      if (exclusions.length <= 1) setRestoreOpen(false);
                    }}
                  >
                    恢复
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {menu && (
        <div
          ref={menuRef}
          className="ctxmenu ctxmenu--float"
          style={{ left: Math.min(menu.x, window.innerWidth - 220), top: Math.min(menu.y, window.innerHeight - 90) }}
          role="menu"
        >
          <button
            type="button"
            role="menuitem"
            className="ctxmenu__item"
            onClick={() => {
              const target = menu.capsule;
              setMenu(null);
              onExcludeCapsule(target);
            }}
          >
            <Icon name="shield" size={14} />
            屏蔽「{menu.capsule.displayName}」目录
          </button>
        </div>
      )}
    </div>
  );
}
