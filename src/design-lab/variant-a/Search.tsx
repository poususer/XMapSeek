import { useEffect, useRef, useState, type ReactNode } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  ArrowRight, ChevronDown, Eye, EyeOff, Folder, FolderOpen, FolderTree, Layers,
  List, Search, Settings2, X,
} from 'lucide-react';
import type { Hit, PathFilter, SearchMode, SearchResponse } from '../../lib/types';
import { shouldUseRealIpc } from '../../lib/events';
import { Button, IconButton, Segments, reveal, spring } from './Controls';
import { client, describe, directoryName, hitKey, matches, reasons, type Actions, type Library } from './library';

type ScopeItem = PathFilter & { label: string; path: string; disabled: boolean };

function Scopes({ library, perform, manage }: {
  library: Library; perform: Actions['perform']; manage: () => void;
}) {
  const { directories, capsules, exclusions, refresh, scope, setScope } = library;
  const [menu, setMenu] = useState<{ item: ScopeItem; left: number; top: number }>();
  const items: ScopeItem[] = directories.flatMap(root => [
    { dirId: root.id, label: directoryName(root), path: root.path, disabled: !root.enabled },
    ...capsules.filter(folder => folder.dirId === root.id && root.enabled).map(folder => ({
      dirId: root.id, subdir: folder.subdir, label: folder.displayName,
      path: [root.path, folder.subdir].join('/'), disabled: folder.excluded,
    })),
  ]);

  async function toggleScope(item: ScopeItem) {
    setMenu(undefined);
    if (item.subdir == null) await client.toggleDirectory(item.dirId, item.disabled);
    else if (item.disabled) {
      const exclusion = exclusions.find(entry => entry.dirId === item.dirId && entry.kind === 'dir' &&
        entry.relPath.toLowerCase() === item.subdir?.toLowerCase());
      if (exclusion) await client.removeExclusion(exclusion.id);
    } else await client.addExclusion(item.dirId, 'dir', item.subdir);
    await refresh();
  }

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(undefined);
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') close(); };
    window.addEventListener('keydown', escape);
    window.addEventListener('resize', close);
    return () => {
      window.removeEventListener('keydown', escape);
      window.removeEventListener('resize', close);
    };
  }, [menu]);

  return <>
    <div className="scopes">
      <Button aria-pressed={!scope} onClick={() => setScope(undefined)}><Layers />全部</Button>
      {items.map(item => {
        const Icon = item.disabled ? EyeOff : item.subdir == null ? FolderOpen : item.subdir ? FolderTree : Folder;
        return <Button key={JSON.stringify([item.dirId, item.subdir])}
          className={item.disabled ? 'excluded' : ''}
          aria-pressed={scope?.dirId === item.dirId && scope.subdir === item.subdir}
          title={item.path + (item.subdir === '' ? '' : item.disabled ? ' · 点击恢复' : ' · 右键屏蔽')}
          onClick={() => {
            if (item.disabled) void perform(() => toggleScope(item));
            else setScope({ dirId: item.dirId, subdir: item.subdir });
          }}
          onContextMenu={event => {
            event.preventDefault();
            const box = event.currentTarget.getBoundingClientRect();
            setMenu({ item, top: box.bottom + 5, left: Math.max(8, Math.min(box.left, window.innerWidth - 205)) });
          }}>
          <Icon /><span>{item.label}</span>
        </Button>;
      })}
      <IconButton title="管理目录" onClick={manage}><Settings2 /></IconButton>
    </div>
    <AnimatePresence>
      {menu && <motion.div className="menu-layer" initial={{ opacity: 0 }} animate={{ opacity: 1 }}
        exit={{ opacity: 0 }} onPointerDown={() => setMenu(undefined)}
        onContextMenu={event => { event.preventDefault(); setMenu(undefined); }}>
        <motion.div {...reveal} className="menu" style={{ left: menu.left, top: menu.top }}
          onPointerDown={event => event.stopPropagation()}>
          {menu.item.subdir === '' ? <span>根目录文件不能整组屏蔽</span> :
            <Button autoFocus onClick={() => perform(() => toggleScope(menu.item))}>
              {menu.item.disabled ? <Eye /> : <EyeOff />}{menu.item.disabled ? '恢复目录' : '屏蔽目录'}
            </Button>}
          <Button onClick={() => { setMenu(undefined); manage(); }}><Settings2 />管理目录</Button>
        </motion.div>
      </motion.div>}
    </AnimatePresence>
  </>;
}

export function useSearch({ scope, revision }: Library) {
  const [query, setQuery] = useState(() => shouldUseRealIpc() ? '' : '索引');
  const [mode, setMode] = useState<SearchMode>('lexical');
  const [page, setPage] = useState(0);
  const [attempt, setAttempt] = useState(0);
  const [response, setResponse] = useState<SearchResponse>();
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [selected, setSelected] = useState<Hit>();
  const [expanded, setExpanded] = useState<number[]>([]);
  const [composing, setComposing] = useState(false);
  const term = query.trim();
  const pageSize = 100;
  const filter = JSON.stringify([term, mode, scope]);
  const previous = useRef(filter);

  useEffect(() => {
    if (composing || !revision) return;
    const changed = previous.current !== filter;
    previous.current = filter;
    if (changed && page !== 0) {
      setPage(0);
      return;
    }
    setError('');
    if (!term || [...term].length > 256) {
      setResponse(undefined);
      setSelected(undefined);
      setLoading(false);
      if (term) setError('搜索内容请控制在 256 个字以内');
      return;
    }
    let current = true;
    setLoading(true);
    const timer = window.setTimeout(async () => {
      try {
        const result = await client.search({ query: term, mode, pathFilters: scope ? [scope] : undefined,
          offset: page * pageSize, limit: pageSize });
        if (!current) return;
        setResponse(result);
        setSelected(previousHit => !changed && previousHit ?
          result.hits.find(hit => hitKey(hit) === hitKey(previousHit)) ?? result.hits[0] : result.hits[0]);
        setExpanded(previousIds => {
          const retained = previousIds.filter(id => result.groups.some(group => group.fileId === id));
          return !changed && retained.length ? retained : result.groups.slice(0, 1).map(group => group.fileId);
        });
      } catch (failure) {
        if (current) {
          setResponse(undefined);
          setSelected(undefined);
          setError(describe(failure));
        }
      } finally {
        if (current) setLoading(false);
      }
    }, 160);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [filter, attempt, composing, page, mode, term, scope, revision]);

  return { query, setQuery, mode, setMode, response, error, loading, selected, setSelected, expanded,
    setExpanded, setComposing, page, pageSize, setPage, retry: () => setAttempt(value => value + 1) };
}

export type SearchState = ReturnType<typeof useSearch>;

export function Finder({ library, search, perform, manage }: {
  library: Library; search: SearchState; perform: Actions['perform']; manage: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  return <motion.div className="finder" layout="position" transition={spring}>
    <form className="bar" onSubmit={event => {
      event.preventDefault();
      search.retry();
      input.current?.focus();
    }}>
      <Search size={26} strokeWidth={1.7} />
      <input ref={input} aria-label="搜索导图" value={search.query} placeholder="搜索导图、拼音或备注"
        autoComplete="off" spellCheck={false} onChange={event => search.setQuery(event.target.value)}
        onCompositionStart={() => search.setComposing(true)} onCompositionEnd={() => search.setComposing(false)}
        onKeyDown={event => {
          if (event.key === 'Escape' && !event.nativeEvent.isComposing) search.setQuery('');
        }} />
      {search.query && <IconButton title="清空" onClick={() => {
        search.setQuery(''); input.current?.focus();
      }}><X /></IconButton>}
      <Segments label="搜索模式" value={search.mode} onChange={search.setMode}
        options={[[ 'hybrid', '混合' ], [ 'lexical', '精确' ], [ 'semantic', '语义' ]]} />
      <IconButton title="搜索" type="submit" className={`go ${search.loading ? 'busy' : ''}`}><ArrowRight /></IconButton>
    </form>
    <Scopes library={library} perform={perform} manage={manage} />
  </motion.div>;
}

function Highlight({ hit }: { hit: Hit }) {
  const pieces: ReactNode[] = [];
  let cursor = 0;
  for (const [start, end] of hit.titleRanges) {
    pieces.push(hit.title.slice(cursor, start), <mark key={start}>{hit.title.slice(start, end)}</mark>);
    cursor = end;
  }
  return <>{pieces}{hit.title.slice(cursor)}</>;
}

export function Results({ search, configure, choose }: {
  search: SearchState; configure: () => void; choose: (hit: Hit) => void;
}) {
  const { response, expanded, setExpanded, selected, page, setPage, pageSize } = search;
  const [format, setFormat] = useState<'group' | 'flat'>('group');
  const scroll = useRef<HTMLDivElement>(null);
  useEffect(() => { scroll.current?.scrollTo({ top: 0 }); }, [response]);
  function row(hit: Hit) {
    const path = [...(format === 'flat' ? [hit.fileName] : []), ...hit.breadcrumb.slice(0, -1)].join('  ›  ');
    return <Button key={hitKey(hit)} className="hit" aria-pressed={!!selected && hitKey(selected) === hitKey(hit)}
      onClick={() => choose(hit)}>
      <span className="hit-path" title={path}>{path}</span>
      <span className="hit-line"><strong><Highlight hit={hit} /></strong>
        <small>{hit.matchedBy.map(match => matches[match]).join(' · ')}</small></span>
      {hit.snippet && <span className="snippet">{hit.snippet}</span>}
      {hit.fileStale && <small>文件已变化，请重新扫描</small>}
    </Button>;
  }

  return <section className="results" aria-label="搜索结果" aria-busy={search.loading}>
    <div className="pane-head">
      <h2>搜索结果 <em>{response?.total ?? '—'}</em></h2>
      <Segments label="结果视图" value={format} onChange={next => {
        if (next === 'group' && selected && !expanded.includes(selected.fileId)) {
          setExpanded([...expanded, selected.fileId]);
        }
        setFormat(next);
      }}
        options={[[ 'group', '按文件分组', <Layers /> ], [ 'flat', '平铺', <List /> ]]} />
    </div>
    {response?.degraded && <Button className="degraded" onClick={configure}>
      {reasons[response.degraded.reason]}，{response.coverage.mode === 'lexical' ? '已按文字搜索' : '已混合搜索'} <ArrowRight />
    </Button>}
    <div ref={scroll} className="result-scroll">
      <AnimatePresence mode="wait" initial={false}>
        <motion.div {...reveal} key={format + search.page + (response?.hits.map(hitKey).join() ?? '')}>
          {format === 'flat' ? response?.hits.map(row) : response?.groups.map(group => {
            const open = expanded.includes(group.fileId);
            return <div className="file" key={group.fileId}>
              <Button className="file-name" aria-expanded={open} title={group.relPath}
                onClick={() => setExpanded(open ? expanded.filter(id => id !== group.fileId) : [...expanded, group.fileId])}>
                <span className="file-logo">X</span><strong>{group.fileName}</strong>
                <small>{group.count}</small><ChevronDown />
              </Button>
              <AnimatePresence initial={false}>
                {open && <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }}
                  exit={{ height: 0, opacity: 0 }} transition={spring} style={{ overflow: 'hidden' }}>
                  {group.hits.map(row)}
                </motion.div>}
              </AnimatePresence>
            </div>;
          })}
        </motion.div>
      </AnimatePresence>
      {response && (response.total > pageSize || page > 0) && <div className="pages">
        <Button disabled={!page} onClick={() => setPage(page - 1)}>上一页</Button>
        {page + 1} / {Math.ceil(response.total / pageSize)}
        <Button disabled={(page + 1) * pageSize >= response.total} onClick={() => setPage(page + 1)}>下一页</Button>
      </div>}
      {response?.truncated && <small>结果较多，可缩小搜索范围</small>}
    </div>
  </section>;
}
