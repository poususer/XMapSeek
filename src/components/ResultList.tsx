import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from 'react';
import type { Capsule, Directory, Hit, Id } from '../lib/types';
import { formatBreadcrumbPath, joinLocalPath } from '../utils/clipboard';
import { registerCaptureEscape } from '../utils/escape';
import { matchTags } from '../utils/labels';
import { computeMenuPosition, type MenuCoords } from '../utils/menuPosition';
import { displayFileName, findRanges } from '../utils/text';
import type { BusyAction } from './ActionBar';
import { Highlight } from './ui/Highlight';
import { Icon } from './ui/Icon';
import { IconButton } from './ui/IconButton';

interface ResultListProps {
  hits: Hit[];
  query: string;
  selected: number;
  stale: boolean;
  busy: BusyAction | null;
  locateOn: boolean;
  directories: Directory[];
  capsules: Capsule[];
  onSelect: (i: number) => void;
  onOpen: (hit: Hit) => void;
  onCopyBranch: (hit: Hit) => void;
  onRevealFile: (hit: Hit) => void;
  onCopyText: (text: string, label: string) => void;
  onFilterCapsule: (capsule: Capsule) => void;
  onExcludeFile?: (hit: Hit) => void;
  onExcludeSubdir?: (dirId: Id, subdir: string) => void;
}

export function hitKey(h: Hit): string {
  return `${h.fileId}:${h.topicId}`;
}

export function ResultList({
  hits,
  query,
  selected,
  stale,
  busy,
  locateOn,
  directories,
  capsules,
  onSelect,
  onOpen,
  onCopyBranch,
  onRevealFile,
  onCopyText,
  onFilterCapsule,
  onExcludeFile,
  onExcludeSubdir,
}: ResultListProps) {
  const listRef = useRef<HTMLUListElement>(null);
  const rows = useRef(new Map<string, HTMLLIElement>());
  const [cursor, setCursor] = useState<{ y: number; h: number } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; hit: Hit } | null>(null);
  const [menuPos, setMenuPos] = useState<MenuCoords | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const isBusy = busy !== null;

  const current = hits[selected];
  const currentKey = current ? hitKey(current) : null;

  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setMenu(null);
      }
    };
    const onResize = () => setMenu(null);
    document.addEventListener('mousedown', onDown);
    window.addEventListener('resize', onResize);
    const offEsc = registerCaptureEscape(true, () => setMenu(null));
    return () => {
      document.removeEventListener('mousedown', onDown);
      window.removeEventListener('resize', onResize);
      offEsc();
    };
  }, [menu]);

  useEffect(() => {
    if (isBusy) setMenu(null);
  }, [isBusy]);

  useLayoutEffect(() => {
    if (!menu || !menuRef.current) {
      setMenuPos(null);
      return;
    }
    const { offsetWidth, offsetHeight } = menuRef.current;
    setMenuPos(
      computeMenuPosition({
        x: menu.x,
        y: menu.y,
        width: offsetWidth,
        height: offsetHeight,
        viewportWidth: window.innerWidth,
        viewportHeight: window.innerHeight,
      }),
    );
  }, [menu]);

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

  const registerRow = useCallback((key: string, el: HTMLLIElement | null) => {
    if (el) rows.current.set(key, el);
    else rows.current.delete(key);
  }, []);

  const handleRowContextMenu = useCallback(
    (e: React.MouseEvent<HTMLLIElement>, index: number, target: Hit) => {
      e.preventDefault();
      if (isBusy) return;
      onSelect(index);
      setMenu({ x: e.clientX, y: e.clientY, hit: target });
    },
    [isBusy, onSelect],
  );

  const topSubdir = menu ? (menu.hit.relPath.split('/')[0] ?? '') : '';
  const hasSubdir = Boolean(menu && menu.hit.relPath.includes('/') && topSubdir);
  const menuHitSubdir = menu ? (menu.hit.relPath.includes('/') ? topSubdir : '') : '';
  const matchingCapsule = menu
    ? capsules.find(
        (c) =>
          !c.excluded &&
          c.dirId === menu.hit.dirId &&
          c.subdir.toLowerCase() === menuHitSubdir.toLowerCase(),
      )
    : undefined;
  const menuDir = menu ? directories.find((d) => d.id === menu.hit.dirId) : undefined;
  const menuFullPath = menu
    ? menuDir
      ? joinLocalPath(menuDir.path, menu.hit.relPath)
      : menu.hit.relPath
    : '';
  const runMenuAction = (action: () => void) => {
    if (isBusy) return;
    setMenu(null);
    action();
  };

  return (
    <>
      <ul
        ref={listRef}
        className={`results${stale ? ' is-stale' : ''}`}
        role="listbox"
        aria-label="检索结果"
        onScroll={() => {
          if (menu) setMenu(null);
        }}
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
            rowKey={hitKey(hit)}
            hit={hit}
            index={i}
            query={query}
            selected={i === selected}
            locateOn={locateOn}
            busy={isBusy}
            registerRow={registerRow}
            onSelect={onSelect}
            onOpen={onOpen}
            onCopyBranch={onCopyBranch}
            onContextMenu={handleRowContextMenu}
          />
        ))}
      </ul>

      {menu && (
        <div
          ref={menuRef}
          className="ctxmenu ctxmenu--float"
          style={
            menuPos
              ? { left: menuPos.left, top: menuPos.top, maxHeight: menuPos.maxHeight }
              : { left: menu.x, top: menu.y, maxHeight: Math.max(80, window.innerHeight - 16) }
          }
          role="menu"
          aria-label="结果操作菜单"
        >
          <div className="ctxmenu__group" role="group" aria-label="打开与定位">
            <div className="ctxmenu__head">打开与定位</div>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() => runMenuAction(() => onOpen(menu.hit))}
            >
              <Icon name="open" size={14} />
              <span>{locateOn ? '在 XMind 中打开并定位' : '在 XMind 中打开'}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() => runMenuAction(() => onRevealFile(menu.hit))}
            >
              <Icon name="folder" size={14} />
              <span>在资源管理器中显示文件</span>
            </button>
          </div>

          <div className="ctxmenu__sep" role="separator" />

          <div className="ctxmenu__group" role="group" aria-label="多格式复制">
            <div className="ctxmenu__head">复制</div>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() => runMenuAction(() => onCopyBranch(menu.hit))}
            >
              <Icon name="branch" size={14} />
              <span>复制整条分支（Markdown）</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() => runMenuAction(() => onCopyText(menu.hit.title, '节点标题'))}
            >
              <Icon name="copy" size={14} />
              <span>复制当前节点标题</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() =>
                runMenuAction(() => onCopyText(formatBreadcrumbPath(menu.hit), '节点路径'))
              }
            >
              <Icon name="outline" size={14} />
              <span>复制节点路径（面包屑）</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className="ctxmenu__item"
              disabled={isBusy}
              onClick={() => runMenuAction(() => onCopyText(menuFullPath, '文件完整路径'))}
            >
              <Icon name="file" size={14} />
              <span>复制文件完整路径</span>
            </button>
          </div>

          {(matchingCapsule || onExcludeFile || (hasSubdir && onExcludeSubdir)) && (
            <>
              <div className="ctxmenu__sep" role="separator" />
              <div className="ctxmenu__group" role="group" aria-label="筛选与屏蔽">
                <div className="ctxmenu__head">筛选与屏蔽</div>
                {matchingCapsule && (
                  <button
                    type="button"
                    role="menuitem"
                    className="ctxmenu__item"
                    onClick={() => {
                      const target = matchingCapsule;
                      setMenu(null);
                      onFilterCapsule(target);
                    }}
                  >
                    <Icon name="filter" size={14} />
                    <span>仅看所属目录的结果</span>
                  </button>
                )}
                {onExcludeFile && (
                  <button
                    type="button"
                    role="menuitem"
                    className="ctxmenu__item"
                    onClick={() => {
                      const target = menu.hit;
                      setMenu(null);
                      onExcludeFile(target);
                    }}
                  >
                    <Icon name="shield" size={14} />
                    <span>屏蔽此导图（{displayFileName(menu.hit.fileName)}）</span>
                  </button>
                )}
                {hasSubdir && onExcludeSubdir && (
                  <button
                    type="button"
                    role="menuitem"
                    className="ctxmenu__item"
                    onClick={() => {
                      const dirId = menu.hit.dirId;
                      setMenu(null);
                      onExcludeSubdir(dirId, topSubdir);
                    }}
                  >
                    <Icon name="folder" size={14} />
                    <span>屏蔽「{topSubdir}」子目录</span>
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}
    </>
  );
}

interface RowProps {
  rowKey: string;
  hit: Hit;
  index: number;
  query: string;
  selected: boolean;
  locateOn: boolean;
  busy: boolean;
  registerRow: (key: string, el: HTMLLIElement | null) => void;
  onSelect: (index: number) => void;
  onOpen: (hit: Hit) => void;
  onCopyBranch: (hit: Hit) => void;
  onContextMenu: (e: React.MouseEvent<HTMLLIElement>, index: number, hit: Hit) => void;
}

const ResultRow = memo(function ResultRow({
  rowKey,
  hit,
  index,
  query,
  selected,
  locateOn,
  busy,
  registerRow,
  onSelect,
  onOpen,
  onCopyBranch,
  onContextMenu,
}: RowProps) {
  const refCb = useCallback((el: HTMLLIElement | null) => registerRow(rowKey, el), [registerRow, rowKey]);
  const trail = hit.breadcrumb.slice(1, -1);
  const shownTrail = trail.length > 3 ? ['…', ...trail.slice(-2)] : trail;
  const tags = matchTags(hit.matchedBy);
  const notesOnly = hit.matchedBy.includes('notes') && hit.snippet;
  const fileLabel = displayFileName(hit.fileName);

  return (
    <li
      ref={refCb}
      role="option"
      aria-selected={selected}
      className={`row${selected ? ' is-selected' : ''}`}
      style={{ '--i': Math.min(index, 8) } as CSSProperties}
      onClick={() => onSelect(index)}
      onDoubleClick={() => onOpen(hit)}
      onContextMenu={(e) => onContextMenu(e, index, hit)}
    >
      <div className="row__main">
        <div className="row__title">
          <Highlight text={hit.title} ranges={hit.titleRanges} />
        </div>
        <div className="row__meta">
          <Icon name="file" size={12} />
          <span className="row__file">{fileLabel}</span>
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
      <div className="row__quick">
        <IconButton
          className="ui-iconbtn--mini"
          label={`复制「${hit.title}」分支`}
          title="复制分支"
          disabled={busy}
          onClick={(e) => {
            e.stopPropagation();
            if (busy) return;
            onCopyBranch(hit);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <Icon name="copy" size={13} />
        </IconButton>
        <IconButton
          className="ui-iconbtn--mini"
          label={`在 XMind 中打开「${fileLabel}」`}
          title={locateOn ? '打开并定位' : '在 XMind 打开'}
          disabled={busy}
          onClick={(e) => {
            e.stopPropagation();
            if (busy) return;
            onOpen(hit);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <Icon name="open" size={13} />
        </IconButton>
      </div>
    </li>
  );
});
