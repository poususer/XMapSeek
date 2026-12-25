import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActionBar, type BusyAction } from './components/ActionBar';
import { BranchPreview, type PreviewMode } from './components/BranchPreview';
import { Home, NoResult } from './components/Home';
import { ResultList } from './components/ResultList';
import { capsuleKey, ScopeChips } from './components/ScopeChips';
import { SearchBar } from './components/SearchBar';
import { Toast } from './components/Toast';
import { Icon } from './components/ui/Icon';
import { useBranchTree } from './hooks/useBranchTree';
import { useOutline } from './hooks/useOutline';
import { usePrefs } from './hooks/usePrefs';
import { useSearch } from './hooks/useSearch';
import { useToast } from './hooks/useToast';
import { useWorkspace } from './hooks/useWorkspace';
import { ipc } from './lib/ipc';
import type { Capsule, Hit, Id, PathFilter, SearchMode } from './lib/types';
import { copyPlainText } from './utils/clipboard';
import { resolveEscapeLayer } from './utils/escape';
import { describeLocate, errorText } from './utils/labels';
import { hideWindow, inTauri, onWindowShown } from './utils/tauriWindow';
import { displayFileName } from './utils/text';

const SettingsPopover = lazy(() =>
  import('./components/SettingsPopover').then((m) => ({ default: m.SettingsPopover })),
);

export async function runExclusiveAction(
  lock: { current: boolean },
  task: () => Promise<void>,
): Promise<boolean> {
  if (lock.current) return false;
  lock.current = true;
  try {
    await task();
    return true;
  } finally {
    lock.current = false;
  }
}

export function App() {
  const { toast, show } = useToast();
  const ws = useWorkspace(show);
  const { prefs, setAutoHide, pushRecent, clearRecent } = usePrefs();

  const [query, setQuery] = useState('');
  const [searchMode, setSearchMode] = useState<SearchMode>('hybrid');
  const [scope, setScope] = useState<string[]>([]);
  const [selected, setSelected] = useState(0);
  const [previewMode, setPreviewMode] = useState<PreviewMode>('local');
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [busy, setBusy] = useState<BusyAction | null>(null);
  const busyLock = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;

  const filters = useMemo<PathFilter[]>(
    () =>
      ws.capsules
        .filter((c) => !c.excluded && scope.includes(capsuleKey(c)))
        .map((c) => ({ dirId: c.dirId, subdir: c.subdir })),
    [ws.capsules, scope],
  );

  // 清除已失效的范围选中
  useEffect(() => {
    const valid = new Set(ws.capsules.filter((c) => !c.excluded).map((c) => capsuleKey(c)));
    setScope((prev) => {
      const next = prev.filter((k) => valid.has(k));
      return next.length === prev.length ? prev : next;
    });
  }, [ws.capsules]);

  const search = useSearch(query, filters, searchMode, ws.revision);
  const hits = search.hits;
  const hit: Hit | null = hits[selected] ?? null;
  const branch = useBranchTree(hit, ws.revision);
  const outline = useOutline(hit?.fileId ?? null, previewMode === 'outline', ws.revision);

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
        if (settingsOpenRef.current) return;
        inputRef.current?.focus();
        inputRef.current?.select();
      }),
    [],
  );

  const finish = useCallback(() => {
    if (prefs.autoHide) window.setTimeout(() => void hideWindow(), 380);
  }, [prefs.autoHide]);

  const runBusy = useCallback(
    (kind: BusyAction, task: () => Promise<void>) =>
      runExclusiveAction(busyLock, async () => {
        setBusy(kind);
        try {
          await task();
        } finally {
          setBusy(null);
        }
      }),
    [],
  );

  const openHit = useCallback(
    async (h: Hit | null) => {
      if (!h) return;
      await runBusy('open', async () => {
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
        }
      });
    },
    [finish, locateOn, pushRecent, query, runBusy, show],
  );

  const copyHit = useCallback(
    async (h: Hit | null) => {
      if (!h) return;
      await runBusy('copy', async () => {
        try {
          const r = await ipc.copyBranchMarkdown(h.fileId, h.topicId);
          show('ok', `已复制「${h.title}」整条分支 · 共 ${r.nodeCount} 个节点`);
          pushRecent(query);
          finish();
        } catch (err) {
          show('error', errorText(err));
        }
      });
    },
    [finish, pushRecent, query, runBusy, show],
  );

  const revealHit = useCallback(
    async (h: Hit | null) => {
      if (!h) return;
      await runBusy('reveal', async () => {
        try {
          await ipc.revealInFileManager(h.fileId);
          if (!inTauri()) {
            show('warn', '浏览器预览模式暂不支持打开本地资源管理器，请在桌面端使用');
          } else {
            show('ok', `已在资源管理器中显示「${displayFileName(h.fileName)}」`);
          }
        } catch (err) {
          show('error', errorText(err));
        }
      });
    },
    [runBusy, show],
  );

  const copyPlainHitText = useCallback(
    async (text: string, label: string) => {
      await runBusy('text-copy', async () => {
        const ok = await copyPlainText(text);
        if (ok) {
          show('ok', `已复制${label}`);
        } else {
          show('error', '写入剪贴板失败，请检查系统剪贴板权限后重试');
        }
      });
    },
    [runBusy, show],
  );

  const filterByCapsule = useCallback(
    (c: Capsule) => {
      setScope([capsuleKey(c)]);
      show('ok', `已筛选至「${c.displayName}」`);
    },
    [show],
  );

  const toggleSettings = useCallback(() => setSettingsOpen((v) => !v), []);
  const closeSettings = useCallback(() => setSettingsOpen(false), []);

  // 全局键盘：↑↓ 选择 · ↵ 打开 · Ctrl+↵ 复制 · Alt+1..9 直达 · Esc 逐层退出
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      const mod = e.ctrlKey || e.metaKey;

      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        e.preventDefault();
        const layer = resolveEscapeLayer({
          contextMenuOpen: false,
          settingsOpen,
          hasQueryOrScope: Boolean(query || scope.length > 0),
        });
        if (layer === 'settings') setSettingsOpen(false);
        else if (layer === 'queryOrScope') {
          setQuery('');
          setScope([]);
        }
        return;
      }
      if (mod && e.key === ',') {
        e.preventDefault();
        setSettingsOpen((v) => !v);
        return;
      }
      if (settingsOpen) return;

      if (
        e.key === 'ArrowDown' ||
        e.key === 'ArrowUp' ||
        e.key === 'PageDown' ||
        e.key === 'PageUp'
      ) {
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
  }, [copyHit, hit, hits, openHit, query, scope.length, settingsOpen]);

  const toggleScope = useCallback((key: string) => {
    setScope((s) => (s.includes(key) ? s.filter((k) => k !== key) : [...s, key]));
  }, []);
  const clearScope = useCallback(() => setScope([]), []);

  const pickRecent = useCallback((q: string) => {
    setQuery(q);
    inputRef.current?.focus();
  }, []);

  const handleOpenHit = useCallback((target: Hit) => void openHit(target), [openHit]);
  const handleCopyHit = useCallback((target: Hit) => void copyHit(target), [copyHit]);
  const handleRevealHit = useCallback((target: Hit) => void revealHit(target), [revealHit]);
  const handleCopyText = useCallback(
    (text: string, label: string) => void copyPlainHitText(text, label),
    [copyPlainHitText],
  );
  const handleRestoreExclusion = useCallback(
    (id: Id) => void ws.removeExclusion(id),
    [ws.removeExclusion],
  );

  const excludeCapsule = useCallback(
    (c: Capsule) => {
      if (!c.subdir) return;
      void ws.addExclusion(c.dirId, 'dir', c.subdir, c.displayName);
    },
    [ws.addExclusion],
  );

  const excludeFile = useCallback(
    (h: Hit) => {
      void ws.addExclusion(h.dirId, 'file', h.relPath, h.fileName.replace(/\.xmind$/i, ''));
    },
    [ws.addExclusion],
  );

  const excludeSubdir = useCallback(
    (dirId: Id, subdir: string) => {
      void ws.addExclusion(dirId, 'dir', subdir, subdir);
    },
    [ws.addExclusion],
  );

  if (ws.versionError) {
    return (
      <main className="shell" data-testid="xmapseek-shell">
        <div className="home home--none">
          <div className="home__mark home__mark--dim" aria-hidden="true">
            <i />
            <i />
            <i />
          </div>
          <h1 className="home__title home__title--sm">
            <Icon name="alert" size={18} /> 协议版本不兼容
          </h1>
          <p className="home__sub">{ws.versionError}</p>
        </div>
      </main>
    );
  }

  return (
    <main className="shell" data-testid="xmapseek-shell">
      <SearchBar
        value={query}
        onChange={setQuery}
        mode={searchMode}
        onModeChange={setSearchMode}
        semanticReady={ws.semantic?.ready ?? false}
        inputRef={inputRef}
        busy={search.loading}
        indexing={ws.indexing}
        settingsOpen={settingsOpen}
        onToggleSettings={toggleSettings}
      />
      <ScopeChips
        capsules={ws.capsules}
        directories={ws.directories}
        exclusions={ws.exclusions}
        active={scope}
        onToggle={toggleScope}
        onClear={clearScope}
        onExcludeCapsule={excludeCapsule}
        onRestoreExclusion={handleRestoreExclusion}
      />

      <div className="body">
        {hasResults ? (
          <>
            <ResultList
              hits={hits}
              query={trimmed}
              selected={selected}
              stale={search.loading}
              busy={busy}
              locateOn={locateOn}
              directories={ws.directories}
              capsules={ws.capsules}
              onSelect={setSelected}
              onOpen={handleOpenHit}
              onCopyBranch={handleCopyHit}
              onRevealFile={handleRevealHit}
              onCopyText={handleCopyText}
              onFilterCapsule={filterByCapsule}
              onExcludeFile={excludeFile}
              onExcludeSubdir={excludeSubdir}
            />
            <BranchPreview
              hit={hit}
              state={branch}
              outlineState={outline}
              viewMode={previewMode}
              onViewModeChange={setPreviewMode}
            />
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
            initError={ws.initError}
            onRetryInit={() => void ws.retryInit()}
            onRetryScan={() => void ws.retryScan()}
            onConfirmResumeScanning={() => void ws.confirmResumeScanning()}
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
        <Suspense fallback={null}>
          <SettingsPopover
            ws={ws}
            autoHide={prefs.autoHide}
            onAutoHide={setAutoHide}
            onClose={closeSettings}
          />
        </Suspense>
      )}
      <Toast toast={toast} />
    </main>
  );
}

export default App;
