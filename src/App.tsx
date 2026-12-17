import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActionBar } from './components/ActionBar';
import { BranchPreview } from './components/BranchPreview';
import { Home, NoResult } from './components/Home';
import { ResultList } from './components/ResultList';
import { capsuleKey, ScopeChips } from './components/ScopeChips';
import { SearchBar } from './components/SearchBar';
import { SettingsPopover } from './components/SettingsPopover';
import { Toast } from './components/Toast';
import { useBranchTree } from './hooks/useBranchTree';
import { usePrefs } from './hooks/usePrefs';
import { useSearch } from './hooks/useSearch';
import { useToast } from './hooks/useToast';
import { useWorkspace } from './hooks/useWorkspace';
import { ipc } from './lib/ipc';
import type { Hit, PathFilter } from './lib/types';
import { describeLocate, errorText } from './utils/labels';
import { hideWindow, onWindowShown } from './utils/tauriWindow';

export function App() {
  const { toast, show } = useToast();
  const ws = useWorkspace(useCallback((text: string) => show('error', text), [show]));
  const { prefs, setAutoHide, pushRecent, clearRecent } = usePrefs();

  const [query, setQuery] = useState('');
  const [scope, setScope] = useState<string[]>([]);
  const [selected, setSelected] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [busy, setBusy] = useState<'open' | 'copy' | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const filters = useMemo<PathFilter[]>(
    () =>
      ws.capsules
        .filter((c) => scope.includes(capsuleKey(c)))
        .map((c) => ({ dirId: c.dirId, subdir: c.subdir })),
    [ws.capsules, scope],
  );
  const mode = ws.semantic?.ready ? 'hybrid' : 'lexical';
  const search = useSearch(query, filters, mode, ws.revision);
  const hits = search.hits;
  const hit: Hit | null = hits[selected] ?? null;
  const branch = useBranchTree(hit, ws.revision);

  const trimmed = query.trim();
  const hasQuery = trimmed.length > 0;
  const hasResults = hasQuery && hits.length > 0;
  const showNone = hasQuery && !search.loading && search.forQuery === trimmed && hits.length === 0;
  const locateOn = ws.settings?.locateEnabled ?? false;

  // 新一批结果到达 → 回到第一条
  useEffect(() => {
    setSelected(0);
  }, [hits]);

  // 窗口被呼出时：焦点回到输入框并全选，直接打字即可覆盖上一次的词
  useEffect(
    () =>
      onWindowShown(() => {
        inputRef.current?.focus();
        inputRef.current?.select();
      }),
    [],
  );

  const finish = useCallback(() => {
    if (prefs.autoHide) window.setTimeout(() => void hideWindow(), 380);
  }, [prefs.autoHide]);

  const openHit = useCallback(
    async (h: Hit | null) => {
      if (!h || busy) return;
      setBusy('open');
      try {
        const r = await ipc.openFileAndLocate(h.fileId, h.topicId, locateOn);
        const fb = describeLocate(r);
        show(fb.tone, fb.text);
        if (r.opened) {
          pushRecent(query);
          finish();
        }
      } catch (err) {
        show('error', errorText(err));
      } finally {
        setBusy(null);
      }
    },
    [busy, finish, locateOn, pushRecent, query, show],
  );

  const copyHit = useCallback(
    async (h: Hit | null) => {
      if (!h || busy) return;
      setBusy('copy');
      try {
        const r = await ipc.copyBranchMarkdown(h.fileId, h.topicId);
        show('ok', `已复制「${h.title}」整条分支 · 共 ${r.nodeCount} 个节点`);
        pushRecent(query);
        finish();
      } catch (err) {
        show('error', errorText(err));
      } finally {
        setBusy(null);
      }
    },
    [busy, finish, pushRecent, query, show],
  );

  const toggleSettings = useCallback(() => setSettingsOpen((v) => !v), []);
  const closeSettings = useCallback(() => setSettingsOpen(false), []);

  // 全局键盘：↑↓ 选择 · ↵ 打开 · Ctrl+↵ 复制 · Alt+1..9 直达 · Esc 逐层退出
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      const mod = e.ctrlKey || e.metaKey;

      if (e.key === 'Escape') {
        e.preventDefault();
        if (settingsOpen) setSettingsOpen(false);
        else if (query) {
          setQuery('');
          setScope([]);
        } else void hideWindow();
        return;
      }
      if (mod && e.key === ',') {
        e.preventDefault();
        setSettingsOpen((v) => !v);
        return;
      }
      if (settingsOpen) return;

      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'PageDown' || e.key === 'PageUp') {
        if (hits.length === 0) return;
        e.preventDefault();
        const step = e.key.startsWith('Page') ? 5 : 1;
        const dir = e.key === 'ArrowDown' || e.key === 'PageDown' ? 1 : -1;
        setSelected((i) => Math.min(hits.length - 1, Math.max(0, i + dir * step)));
        return;
      }
      if (e.key === 'Enter') {
        e.preventDefault();
        if (mod) void copyHit(hit);
        else void openHit(hit);
        return;
      }
      if (e.altKey && /^Digit[1-9]$/.test(e.code)) {
        const target = hits[Number(e.code.slice(5)) - 1];
        if (target) {
          e.preventDefault();
          void openHit(target);
        }
        return;
      }
      // 焦点跑偏时，直接打字也能回到输入框
      const el = document.activeElement;
      if (!mod && !e.altKey && e.key.length === 1 && (el === document.body || el === null)) {
        inputRef.current?.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [copyHit, hit, hits, openHit, query, settingsOpen]);

  const toggleScope = useCallback((key: string) => {
    setScope((s) => (s.includes(key) ? s.filter((k) => k !== key) : [...s, key]));
  }, []);
  const clearScope = useCallback(() => setScope([]), []);

  const pickRecent = useCallback((q: string) => {
    setQuery(q);
    inputRef.current?.focus();
  }, []);

  return (
    <main className="shell" data-testid="xmapseek-shell">
      <SearchBar
        value={query}
        onChange={setQuery}
        inputRef={inputRef}
        busy={search.loading}
        indexing={ws.indexing}
        settingsOpen={settingsOpen}
        onToggleSettings={toggleSettings}
      />
      <ScopeChips
        capsules={ws.capsules}
        directories={ws.directories}
        active={scope}
        onToggle={toggleScope}
        onClear={clearScope}
      />

      <div className="body">
        {hasResults ? (
          <>
            <ResultList
              hits={hits}
              query={trimmed}
              selected={selected}
              stale={search.loading}
              onSelect={setSelected}
              onOpen={(i) => void openHit(hits[i] ?? null)}
            />
            <BranchPreview hit={hit} state={branch} />
          </>
        ) : showNone || search.error ? (
          <NoResult
            query={trimmed}
            scoped={scope.length > 0}
            error={search.error}
            onClearScope={clearScope}
          />
        ) : hasQuery ? (
          <div className="body__wait" aria-hidden="true" />
        ) : (
          <Home
            recent={prefs.recent}
            directories={ws.directories}
            indexing={ws.indexing}
            loaded={ws.loaded}
            onPick={pickRecent}
            onClearRecent={clearRecent}
            onOpenSettings={() => setSettingsOpen(true)}
          />
        )}
      </div>

      <ActionBar
        hit={hasResults ? hit : null}
        total={search.total}
        tookMs={search.tookMs}
        degraded={search.degraded}
        busy={busy}
        locateOn={locateOn}
        onOpen={() => void openHit(hit)}
        onCopy={() => void copyHit(hit)}
      />

      {settingsOpen && (
        <SettingsPopover ws={ws} autoHide={prefs.autoHide} onAutoHide={setAutoHide} onClose={closeSettings} />
      )}
      <Toast toast={toast} />
    </main>
  );
}

export default App;
