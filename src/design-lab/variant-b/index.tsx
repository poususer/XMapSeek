import { AnimatePresence, motion } from 'motion/react';
import {
  EyeOff,
  FolderOpen,
  Loader,
  RotateCcw,
  Search,
  Sparkles,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Capsule, Hit, SearchMode } from '../../lib/types';
import { Inspector } from './Inspector';
import { Results } from './Results';
import { SettingsDrawer } from './SettingsDrawer';
import { INDEXING_STATE_LABEL, SEARCH_MODE_HINT, SEARCH_MODE_LABEL, formatCount } from './copy';
import { capsuleKey } from './logic';
import { BrushUnderline, FloatingMenu, Seal, Segmented, Toast, VB_EASE, useMotionOK } from './ui';
import { useXms } from './useXms';
import './styles.css';

export const VARIANT_META = {
  id: 'variant-b',
  name: '墨与纸',
  tagline: '把散落的导图收拢成一张可检索的纸面，笔锋所到即命中',
  model: 'MiniMax-M4',
};

const MODE_OPTIONS: readonly { value: SearchMode; label: string }[] = [
  { value: 'hybrid', label: SEARCH_MODE_LABEL.hybrid },
  { value: 'lexical', label: SEARCH_MODE_LABEL.lexical },
  { value: 'semantic', label: SEARCH_MODE_LABEL.semantic },
];

const SAMPLE_QUERIES = ['中文检索', '重庆', '语义', 'DDIA'];

export default function VariantB() {
  const xms = useXms();
  const ok = useMotionOK();
  const rootRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [focused, setFocused] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [menu, setMenu] = useState<{ anchor: DOMRect; capsule: Capsule } | null>(null);

  const hasQuery = xms.query.trim().length > 0;
  const docked = hasQuery || xms.searching;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing =
        target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
      if ((event.key === '/' && !typing) || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k')) {
        event.preventDefault();
        inputRef.current?.focus();
      }
      if (event.key === 'Escape') {
        setDrawerOpen(false);
        setMenu(null);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const selectedHit: Hit | null = useMemo(() => {
    if (!xms.selection || !xms.response) {
      return null;
    }
    return xms.response.hits.find((hit) => hit.topicId === xms.selection?.topicId) ?? null;
  }, [xms.selection, xms.response]);

  const openMenu = useCallback((event: React.MouseEvent<HTMLButtonElement>, capsule: Capsule) => {
    event.preventDefault();
    setMenu({ anchor: event.currentTarget.getBoundingClientRect(), capsule });
  }, []);

  const menuItems = useMemo(() => {
    if (!menu) {
      return [];
    }
    const capsule = menu.capsule;
    if (capsule.excluded) {
      return [
        {
          key: 'restore',
          label: '恢复这个目录',
          icon: <RotateCcw size={13} strokeWidth={1.8} />,
          onSelect: () => void xms.restoreCapsule(capsule),
        },
      ];
    }
    if (!capsule.subdir) {
      return [
        {
          key: 'noop',
          label: '根目录文件不能整体屏蔽',
          icon: <EyeOff size={13} strokeWidth={1.8} />,
          onSelect: () => undefined,
        },
      ];
    }
    return [
      {
        key: 'exclude',
        label: '不再检索这个目录',
        icon: <EyeOff size={13} strokeWidth={1.8} />,
        onSelect: () => void xms.excludeCapsule(capsule),
      },
    ];
  }, [menu, xms]);

  const fileTotal = useMemo(
    () => xms.directories.reduce((acc, dir) => acc + dir.fileCount, 0),
    [xms.directories],
  );

  const indexBusy = xms.indexing !== null && xms.indexing.state !== 'idle';
  const semanticReady = xms.semantic?.ready === true;

  return (
    <div className="vb-root" data-variant="variant-b" ref={rootRef}>
      <div className="vb-grain" aria-hidden="true" />
      <div className="vb-aura" aria-hidden="true" />

      <motion.header
        className={`vb-hero${docked ? ' vb-hero--docked' : ''}`}
        initial={false}
        animate={{ paddingTop: docked ? 14 : '17vh' }}
        transition={{ duration: ok ? 0.6 : 0, ease: VB_EASE }}
      >
        <motion.div
          className="vb-brand"
          initial={false}
          animate={{
            height: docked ? 0 : 'auto',
            opacity: docked ? 0 : 1,
            marginBottom: docked ? 0 : 22,
          }}
          transition={{ duration: ok ? 0.5 : 0, ease: VB_EASE }}
        >
          <div className="vb-brand__mark">
            <Seal size="lg" />
            <span className="vb-brand__name">XMapSeek</span>
          </div>
          <div className="vb-brand__tag">把散落的导图，收拢成一张可检索的纸</div>
        </motion.div>

        <motion.div
          className={`vb-desk${focused ? ' vb-desk--focus' : ''}`}
          style={{ maxWidth: docked ? 1080 : 720 }}
          initial={false}
          animate={{ width: '100%' }}
          transition={{ duration: ok ? 0.6 : 0, ease: VB_EASE }}
        >
          <div className="vb-desk__row">
            {docked ? <Seal size="sm" /> : null}
            <Search size={20} strokeWidth={1.7} style={{ color: 'var(--vb-ink-3)', flex: '0 0 auto' }} />
            <input
              ref={inputRef}
              className="vb-desk__input"
              value={xms.query}
              onChange={(event) => xms.setQuery(event.target.value)}
              onFocus={() => setFocused(true)}
              onBlur={() => setFocused(false)}
              placeholder="在所有导图里找一个念头…"
              aria-label="搜索导图节点"
              spellCheck={false}
            />
            {xms.searching ? (
              <Loader size={16} strokeWidth={1.8} style={{ color: 'var(--vb-ink-3)' }} />
            ) : null}
            {xms.query ? (
              <button
                type="button"
                className="vb-icon-btn"
                onClick={() => xms.setQuery('')}
                aria-label="清空关键词"
              >
                <X size={15} strokeWidth={1.8} />
              </button>
            ) : (
              <span className="vb-desk__hint">按 / 聚焦</span>
            )}
          </div>
          <BrushUnderline active={focused || hasQuery} />

          <div className="vb-desk__foot">
            <Segmented<SearchMode>
              ariaLabel="检索方式"
              value={xms.mode}
              onChange={xms.setMode}
              options={MODE_OPTIONS}
            />
            <span className="vb-field__hint">{SEARCH_MODE_HINT[xms.mode]}</span>
          </div>

          <div className="vb-caps">
            <span className="vb-caps__label">范围</span>
            {xms.capsules.map((capsule) => {
              const key = capsuleKey(capsule);
              const on = xms.activeCapsules.includes(key);
              return (
                <button
                  key={key}
                  type="button"
                  className="vb-cap"
                  data-on={on}
                  data-muted={capsule.excluded}
                  aria-pressed={on}
                  onClick={() => xms.toggleCapsule(capsule)}
                  onContextMenu={(event) => openMenu(event, capsule)}
                  title={
                    capsule.excluded
                      ? '已屏蔽，右键可恢复'
                      : '点击限定到这个目录，右键可屏蔽'
                  }
                >
                  <span className="vb-cap__dot" />
                  <span>{capsule.displayName}</span>
                  <span className="vb-cap__count">{capsule.fileCount}</span>
                  {capsule.excluded ? <span className="vb-cap__more">已屏蔽</span> : null}
                </button>
              );
            })}
            {xms.activeCapsules.length > 0 ? (
              <button type="button" className="vb-link" onClick={xms.clearCapsules}>
                清除限定
              </button>
            ) : null}
          </div>
        </motion.div>

        <div className="vb-meta" style={{ width: '100%', maxWidth: docked ? 1080 : 720, marginTop: 8 }}>
          <span className="vb-meta__dot" data-busy={indexBusy} />
          <span>{xms.indexing ? INDEXING_STATE_LABEL[xms.indexing.state] : '正在连接…'}</span>
          <span className="vb-meta__sep" />
          <span>{formatCount(fileTotal)} 份导图</span>
          <span className="vb-meta__sep" />
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
            <Sparkles size={12} strokeWidth={1.8} />
            {semanticReady ? '语义检索已就绪' : '语义检索未开启'}
          </span>
          <span className="vb-meta__spacer" />
          <button type="button" className="vb-link" onClick={() => setDrawerOpen(true)}>
            目录与语义设置
          </button>
        </div>
      </motion.header>

      {xms.bootError ? (
        <div className="vb-blank">
          <div className="vb-blank__title">{xms.bootError.title}</div>
          <div className="vb-blank__hint">{xms.bootError.hint}</div>
        </div>
      ) : docked ? (
        <main className={`vb-stage${xms.response && xms.response.total > 0 ? '' : ' vb-stage--empty'}`}>
          {xms.searchError ? (
            <div className="vb-blank">
              <div className="vb-blank__title">{xms.searchError.title}</div>
              <div className="vb-blank__hint">{xms.searchError.hint}</div>
              <button type="button" className="vb-btn vb-btn--paper" onClick={xms.retrySearch} style={{ marginTop: 8 }}>
                重试一次
              </button>
            </div>
          ) : xms.response ? (
            <Results
              response={xms.response}
              viewMode={xms.viewMode}
              onViewMode={xms.setViewMode}
              selectedTopicId={xms.selection?.topicId ?? null}
              onSelect={(hit) => xms.select({ fileId: hit.fileId, topicId: hit.topicId })}
              searching={xms.searching}
            />
          ) : (
            <div className="vb-results">
              <div className="vb-skel" style={{ width: 180, marginBottom: 14 }} />
              <div className="vb-skel" style={{ width: '72%', height: 20, marginBottom: 10 }} />
              <div className="vb-skel" style={{ width: '54%', marginBottom: 10 }} />
              <div className="vb-skel" style={{ width: '64%', marginBottom: 10 }} />
              <div className="vb-skel" style={{ width: '48%' }} />
            </div>
          )}

          {xms.response && xms.response.total > 0 ? (
            <Inspector
              hit={selectedHit}
              tree={xms.tree}
              treeLoading={xms.treeLoading}
              treeError={xms.treeError}
              outline={xms.outline}
              outlineLoading={xms.outlineLoading}
              tab={xms.inspectorTab}
              onTab={xms.setInspectorTab}
              locateEnabled={xms.settings.locateEnabled}
              onLocateChange={(enabled) => void xms.setLocateEnabled(enabled)}
              onFocusTopic={(topicId) => {
                if (xms.selection) {
                  xms.focusTopic(xms.selection.fileId, topicId);
                }
              }}
              onCopyBranch={() => void xms.copyBranch()}
              onOpen={(locate) => void xms.openInXMind(locate)}
            />
          ) : null}
        </main>
      ) : (
        <div className="vb-blank">
          <div className="vb-blank__title">从一个念头开始</div>
          <div className="vb-blank__hint">
            支持中文、拼音与首字母；例如输入「swdt」也能找到「思维导图节点展平」。
          </div>
          <div className="vb-row" style={{ justifyContent: 'center', marginTop: 6 }}>
            {SAMPLE_QUERIES.map((sample) => (
              <button
                key={sample}
                type="button"
                className="vb-cap"
                onClick={() => {
                  xms.setQuery(sample);
                  inputRef.current?.focus();
                }}
              >
                <span className="vb-cap__dot" />
                {sample}
              </button>
            ))}
          </div>
          <div className="vb-row" style={{ justifyContent: 'center', marginTop: 10 }}>
            <button type="button" className="vb-btn vb-btn--quiet vb-btn--sm" onClick={() => setDrawerOpen(true)}>
              <FolderOpen size={13} strokeWidth={1.8} />
              管理检索目录
            </button>
          </div>
        </div>
      )}

      <AnimatePresence>
        {drawerOpen ? (
          <SettingsDrawer
            key="drawer"
            onClose={() => setDrawerOpen(false)}
            directories={xms.directories}
            indexing={xms.indexing}
            semantic={xms.semantic}
            download={xms.download}
            onAddDirectory={xms.addDirectory}
            onRemoveDirectory={xms.removeDirectory}
            onToggleDirectory={xms.toggleDirectory}
            onRescanDirectory={xms.rescanDirectory}
            onConfigureSemantic={xms.configureSemantic}
            onSetApiKey={xms.setApiKey}
            onClearApiKey={xms.clearApiKey}
            onDownloadModel={xms.downloadModel}
            onCancelDownload={xms.cancelDownload}
            onTestConnection={xms.testConnection}
          />
        ) : null}
      </AnimatePresence>

      <FloatingMenu
        anchor={menu?.anchor ?? null}
        container={rootRef.current}
        title={menu?.capsule.displayName ?? ''}
        items={menuItems}
        onClose={() => setMenu(null)}
      />

      <Toast text={xms.notice?.text ?? null} tone={xms.notice?.tone ?? 'ink'} />
    </div>
  );
}
