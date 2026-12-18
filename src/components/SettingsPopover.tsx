import { useEffect, useRef, useState } from 'react';
import type { Workspace } from '../hooks/useWorkspace';
import type {
  ModelDownloadSource,
  ModelTier,
  SemanticConnectionTestResult,
  SemanticProvider,
} from '../lib/types';
import {
  DIR_STATE_TEXT,
  DOWNLOAD_SOURCE_LABEL,
  DOWNLOAD_STATE_LABEL,
  PACKAGE_STATE_LABEL,
  PROVIDER_LABEL,
  TIER_DESC,
  TIER_LABEL,
  formatBytes,
  humanizeStatusMessage,
} from '../utils/labels';
import { inTauri } from '../utils/tauriWindow';
import { lastPathSegment } from '../utils/text';
import { Icon } from './ui/Icon';
import { IconButton } from './ui/IconButton';
import { Kbd } from './ui/Kbd';
import { Segmented, type SegmentedOption } from './ui/Segmented';
import { Switch } from './ui/Switch';

export type SettingsTab = 'dirs' | 'prefs' | 'semantic';

const TAB_OPTIONS: readonly SegmentedOption<SettingsTab>[] = [
  { value: 'dirs', label: '目录与屏蔽' },
  { value: 'prefs', label: '快捷键与选项' },
  { value: 'semantic', label: '语义检索' },
];

const PROVIDER_OPTIONS: readonly SegmentedOption<SemanticProvider>[] = [
  { value: 'off', label: PROVIDER_LABEL.off },
  { value: 'onnx', label: '本地模型' },
  { value: 'ollama', label: 'Ollama' },
  { value: 'openai', label: 'OpenAI' },
];

const SOURCE_OPTIONS: readonly SegmentedOption<ModelDownloadSource>[] = [
  { value: 'auto', label: DOWNLOAD_SOURCE_LABEL.auto },
  { value: 'hf-mirror', label: DOWNLOAD_SOURCE_LABEL['hf-mirror'] },
  { value: 'huggingface', label: DOWNLOAD_SOURCE_LABEL.huggingface },
  { value: 'modelscope', label: DOWNLOAD_SOURCE_LABEL.modelscope },
];

interface SettingsPopoverProps {
  ws: Workspace;
  autoHide: boolean;
  onAutoHide: (v: boolean) => void;
  onClose: () => void;
  initialTab?: SettingsTab;
}

/** 轻量设置浮层：目录与屏蔽 / 快捷键与选项 / 语义检索三页签，全部接入真后端 */
export function SettingsPopover({
  ws,
  autoHide,
  onAutoHide,
  onClose,
  initialTab = 'dirs',
}: SettingsPopoverProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [tab, setTab] = useState<SettingsTab>(initialTab);

  // 目录表单状态
  const [path, setPath] = useState('');
  const [alias, setAlias] = useState('');
  const [adding, setAdding] = useState(false);
  const [confirmId, setConfirmId] = useState<number | null>(null);

  // 快捷键表单状态
  const [shortcutDraft, setShortcutDraft] = useState(ws.settings?.shortcut ?? 'Alt+Space');
  const [savingShortcut, setSavingShortcut] = useState(false);

  // 语义设置表单状态
  const sem = ws.semantic;
  const [providerDraft, setProviderDraft] = useState<SemanticProvider>(
    sem?.config.provider ?? 'off',
  );
  const [downloadSource, setDownloadSource] = useState<ModelDownloadSource>('auto');
  const [ollamaUrl, setOllamaUrl] = useState(sem?.config.baseUrl ?? 'http://127.0.0.1:11434');
  const [ollamaModel, setOllamaModel] = useState(sem?.config.model ?? 'nomic-embed-text');
  const [openaiUrl, setOpenaiUrl] = useState(sem?.config.baseUrl ?? 'https://api.openai.com/v1');
  const [openaiModel, setOpenaiModel] = useState(sem?.config.model ?? 'text-embedding-3-small');
  const [cloudConsent, setCloudConsent] = useState(sem?.config.cloudConsent ?? false);
  const [apiKeyDraft, setApiKeyDraft] = useState('');
  const [semBusy, setSemBusy] = useState(false);
  const [connTest, setConnTest] = useState<SemanticConnectionTestResult | null>(null);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    if (ws.settings) setShortcutDraft(ws.settings.shortcut);
  }, [ws.settings?.shortcut]);

  useEffect(() => {
    if (!sem) return;
    setProviderDraft(sem.config.provider);
  }, [sem?.config.provider]);

  useEffect(() => {
    if (!sem) return;
    if (sem.config.provider === 'ollama') {
      if (sem.config.baseUrl) setOllamaUrl(sem.config.baseUrl);
      if (sem.config.model) setOllamaModel(sem.config.model);
    } else if (sem.config.provider === 'openai') {
      if (sem.config.baseUrl) setOpenaiUrl(sem.config.baseUrl);
      if (sem.config.model) setOpenaiModel(sem.config.model);
      setCloudConsent(sem.config.cloudConsent ?? false);
    }
  }, [sem?.config.provider, sem?.config.baseUrl, sem?.config.model, sem?.config.cloudConsent]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const target = e.target as Element | null;
      if (
        ref.current &&
        target &&
        !ref.current.contains(target) &&
        !target.closest('[data-settings-toggle]')
      ) {
        onClose();
      }
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [onClose]);

  const submitDir = async () => {
    if (Boolean(ws.indexing?.pausedReason) || !path.trim() || adding) return;
    setAdding(true);
    const ok = await ws.addDirectory(path, alias);
    setAdding(false);
    if (ok) {
      setPath('');
      setAlias('');
    }
  };

  const saveShortcut = async () => {
    if (!ws.settings || savingShortcut) return;
    setSavingShortcut(true);
    const ok = await ws.updateSettings({ ...ws.settings, shortcut: shortcutDraft.trim() });
    setSavingShortcut(false);
    if (!ok && ws.settings) {
      setShortcutDraft(ws.settings.shortcut);
    }
  };

  const handleProviderSelect = async (next: SemanticProvider) => {
    setProviderDraft(next);
    setConnTest(null);
    if (next === 'off') {
      setSemBusy(true);
      await ws.configureSemantic({ provider: 'off' });
      setSemBusy(false);
    } else if (next === 'onnx') {
      const tier = sem?.config.onnxTier ?? 'fast';
      setSemBusy(true);
      await ws.configureSemantic({ provider: 'onnx', onnxTier: tier });
      setSemBusy(false);
    }
  };

  const saveOllama = async (runTest: boolean) => {
    setSemBusy(true);
    setConnTest(null);
    const updated = await ws.configureSemantic({
      provider: 'ollama',
      baseUrl: ollamaUrl.trim() || undefined,
      model: ollamaModel.trim(),
    });
    if (updated && runTest) {
      const res = await ws.testSemanticConnection();
      setConnTest(res);
    }
    setSemBusy(false);
  };

  const saveApiKey = async () => {
    if (!apiKeyDraft.trim() || semBusy) return;
    setSemBusy(true);
    const ok = await ws.setApiKey(apiKeyDraft.trim());
    setSemBusy(false);
    if (ok) setApiKeyDraft('');
  };

  const handleCloudConsentChange = async (next: boolean) => {
    const prev = cloudConsent;
    setCloudConsent(next);
    if (!next && sem?.config.provider === 'openai') {
      setSemBusy(true);
      setConnTest(null);
      const updated = await ws.configureSemantic({
        provider: 'openai',
        baseUrl: openaiUrl.trim() || undefined,
        model: openaiModel.trim() || undefined,
        cloudConsent: false,
      });
      setSemBusy(false);
      if (!updated) {
        setCloudConsent(sem.config.cloudConsent ?? prev);
      }
    }
  };

  const saveOpenAi = async (runTest: boolean) => {
    if (!cloudConsent && sem?.config.provider === 'openai' && sem.config.cloudConsent !== true) {
      ws.notifyWarn('需要先确认云端外发说明才能继续');
      return;
    }
    setSemBusy(true);
    setConnTest(null);
    if (apiKeyDraft.trim()) {
      const keyOk = await ws.setApiKey(apiKeyDraft.trim());
      if (!keyOk) {
        setSemBusy(false);
        return;
      }
      setApiKeyDraft('');
    }
    const updated = await ws.configureSemantic({
      provider: 'openai',
      baseUrl: openaiUrl.trim() || undefined,
      model: openaiModel.trim(),
      cloudConsent,
    });
    if (updated && runTest) {
      const res = await ws.testSemanticConnection();
      setConnTest(res);
    }
    setSemBusy(false);
  };

  const semSummary = !sem
    ? '读取中…'
    : sem.config.provider === 'off'
      ? '未启用（仅关键词检索）'
      : sem.ready
        ? `已就绪 · 覆盖 ${sem.vectorReady}/${sem.eligible} 个节点`
        : `${PROVIDER_LABEL[sem.config.provider]} · 准备中`;

  const tauriMode = inTauri();
  const scanPaused = Boolean(ws.indexing?.pausedReason);

  return (
    <div ref={ref} className="pop" role="dialog" aria-label="设置与管理">
      <div className="pop__tabs">
        <Segmented
          label="设置分类"
          options={TAB_OPTIONS}
          value={tab}
          onChange={setTab}
        />
        <IconButton label="关闭设置（Esc）" onClick={onClose}>
          <Icon name="close" size={15} />
        </IconButton>
      </div>

      {tab === 'dirs' && (
        <>
          <section className="pop__sec">
            <div className="pop__h">
              <span>导图目录</span>
              {tauriMode && (
                <button
                  type="button"
                  className="linkbtn"
                  disabled={scanPaused}
                  title={scanPaused ? '请先在下方点击「确认恢复扫描」' : undefined}
                  onClick={() => void ws.pickAndAddDirectory()}
                >
                  选择文件夹…
                </button>
              )}
            </div>
            {scanPaused && (
              <div className="sem-warn sem-warn--action" role="status">
                <Icon name="alert" size={13} />
                <span>
                  数据库异常恢复后屏蔽规则待确认，已暂停单目录扫描操作；请核对目录与屏蔽项后点击「确认恢复扫描」
                </span>
                <button
                  type="button"
                  className="btn btn--sm btn--primary"
                  onClick={() => void ws.confirmResumeScanning()}
                >
                  确认恢复扫描
                </button>
              </div>
            )}
            {ws.directories.length === 0 && (
              <p className="pop__empty">还没有目录，选择文件夹或粘贴路径添加</p>
            )}
            <ul className="dirs">
              {ws.directories.map((d) => (
                <li key={d.id} className={`dir${d.enabled ? '' : ' is-off'}`}>
                  <Icon name="folder" size={16} />
                  <div className="dir__txt">
                    <div className="dir__name">{d.alias ?? lastPathSegment(d.path)}</div>
                    <div className="dir__path" title={d.path}>
                      {d.path}
                    </div>
                    <div className="dir__stat">
                      <span className={`dot dot--${d.state}`} />
                      {DIR_STATE_TEXT[d.state]} · {d.fileCount} 份
                      {d.state === 'offline' && '（请检查路径或磁盘连接后重试）'}
                    </div>
                  </div>
                  {confirmId === d.id ? (
                    <div className="dir__confirm">
                      <button
                        type="button"
                        className="linkbtn linkbtn--danger"
                        onClick={() => {
                          setConfirmId(null);
                          void ws.removeDirectory(d.id);
                        }}
                      >
                        确认移除
                      </button>
                      <button type="button" className="linkbtn" onClick={() => setConfirmId(null)}>
                        取消
                      </button>
                    </div>
                  ) : (
                    <div className="dir__ops">
                      <IconButton
                        label={scanPaused ? '请先确认恢复扫描' : '重新扫描'}
                        disabled={scanPaused}
                        onClick={() => void ws.rescanDirectory(d.id)}
                      >
                        <Icon name="refresh" size={15} />
                      </IconButton>
                      <IconButton label="移除目录" danger onClick={() => setConfirmId(d.id)}>
                        <Icon name="trash" size={15} />
                      </IconButton>
                      <Switch
                        label={`${d.enabled ? '停用' : '启用'}目录`}
                        checked={d.enabled}
                        disabled={scanPaused && !d.enabled}
                        onChange={(v) => void ws.toggleDirectory(d.id, v)}
                      />
                    </div>
                  )}
                </li>
              ))}
            </ul>
            <form
              className="adddir"
              onSubmit={(e) => {
                e.preventDefault();
                void submitDir();
              }}
            >
              <input
                className="field"
                value={path}
                onChange={(e) => setPath(e.target.value)}
                placeholder={scanPaused ? '请先确认恢复扫描后再添加目录' : '粘贴文件夹路径'}
                spellCheck={false}
                disabled={scanPaused}
                aria-label="目录路径"
              />
              <input
                className="field field--alias"
                value={alias}
                onChange={(e) => setAlias(e.target.value)}
                placeholder="别名（可选）"
                spellCheck={false}
                disabled={scanPaused}
                aria-label="目录别名"
              />
              <button
                type="submit"
                className="btn btn--sm"
                disabled={scanPaused || !path.trim() || adding}
              >
                <Icon name="plus" size={14} />
                添加
              </button>
            </form>
          </section>

          <section className="pop__sec pop__sec--last">
            <div className="pop__h">已屏蔽目录与文件</div>
            {ws.exclusions.length === 0 ? (
              <p className="pop__empty pop__empty--flat">
                暂无屏蔽项；可在范围胶囊或结果行右键屏蔽指定目录或导图
              </p>
            ) : (
              <ul className="excl-list">
                {ws.exclusions.map((ex) => {
                  const dir = ws.directories.find((d) => d.id === ex.dirId);
                  const dirName = dir ? (dir.alias ?? lastPathSegment(dir.path)) : `目录#${ex.dirId}`;
                  return (
                    <li key={ex.id} className="excl-item">
                      <span className="tag">{ex.kind === 'dir' ? '目录' : '文件'}</span>
                      <span className="excl-item__path" title={`${dirName} / ${ex.relPath}`}>
                        {dirName} / {ex.relPath}
                      </span>
                      <button
                        type="button"
                        className="linkbtn"
                        onClick={() => void ws.removeExclusion(ex.id)}
                      >
                        <Icon name="undo" size={12} /> 恢复
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        </>
      )}

      {tab === 'prefs' && (
        <>
          <section className="pop__sec">
            <div className="pop__h">交互与定位</div>
            <div className="opt opt--block">
              <div>
                <div className="opt__t">全局呼出快捷键</div>
                <div className="opt__d">随时呼出或隐藏窗口，如 Alt+Space、Ctrl+Alt+X</div>
              </div>
              <form
                className="hotkey-form"
                onSubmit={(e) => {
                  e.preventDefault();
                  void saveShortcut();
                }}
              >
                <input
                  className="field field--mono"
                  value={shortcutDraft}
                  onChange={(e) => setShortcutDraft(e.target.value)}
                  spellCheck={false}
                  aria-label="全局快捷键"
                />
                <button
                  type="submit"
                  className="btn btn--sm"
                  disabled={
                    !ws.settings ||
                    savingShortcut ||
                    !shortcutDraft.trim() ||
                    shortcutDraft.trim() === ws.settings.shortcut
                  }
                >
                  {savingShortcut ? '保存中…' : '应用'}
                </button>
              </form>
            </div>

            <label className="opt">
              <div>
                <div className="opt__t">打开时定位到枝杈</div>
                <div className="opt__d">自动选中该节点，过程中会临时借用剪贴板</div>
              </div>
              <Switch
                label="打开时定位到枝杈"
                checked={ws.settings?.locateEnabled ?? false}
                disabled={!ws.settings}
                onChange={(v) => void ws.setLocateEnabled(v)}
              />
            </label>

            <label className="opt">
              <div>
                <div className="opt__t">用完自动收起</div>
                <div className="opt__d">打开或复制成功后隐藏本窗口</div>
              </div>
              <Switch label="用完自动收起" checked={autoHide} onChange={onAutoHide} />
            </label>
          </section>

          <section className="pop__foot">
            <div>
              <span className="pop__k">语义检索</span> {semSummary}
            </div>
            <div>
              <span className="pop__k">当前热键</span>{' '}
              <Kbd>{ws.settings?.shortcut ?? '—'}</Kbd>
            </div>
            <div>
              <span className="pop__k">索引状态</span>{' '}
              {ws.indexing
                ? `待向量化 ${ws.indexing.embedPending} · 失败 ${ws.indexing.failedFiles} 份`
                : '读取中…'}
            </div>
            <div>
              <span className="pop__k">应用版本</span>{' '}
              {ws.appInfo ? `v${ws.appInfo.appVersion} · xms.ipc ${ws.appInfo.ipcVersion}` : '—'}
            </div>
          </section>
        </>
      )}

      {tab === 'semantic' && (
        <>
          <section className="pop__sec">
            <div className="pop__h">提供方</div>
            <Segmented
              label="语义提供方"
              options={PROVIDER_OPTIONS}
              value={providerDraft}
              onChange={(v) => void handleProviderSelect(v)}
            />
            {sem && (
              <div className="sem-stat">
                <span className={`dot ${sem.ready ? 'dot--watching' : sem.config.provider === 'off' ? '' : 'dot--scanning'}`} />
                <span>{semSummary}</span>
              </div>
            )}
            {sem?.lastError && sem.config.provider !== 'off' && (
              <p className="sem-warn">
                <Icon name="alert" size={13} />
                上次状态提示：{humanizeStatusMessage(sem.lastError)}
              </p>
            )}
          </section>

          {providerDraft === 'off' && (
            <section className="pop__sec pop__sec--last">
              <p className="pop__empty pop__empty--flat">
                当前仅启用本地字面与拼音检索，零网络通信、零内存模型开销。需要按语义相近度找节点时，可切换至本地模型、Ollama 或 OpenAI 兼容接口。
              </p>
            </section>
          )}

          {providerDraft === 'onnx' && (
            <section className="pop__sec pop__sec--last">
              <div className="pop__h">
                <span>本地 ONNX 模型</span>
                <Segmented
                  label="下载镜像源"
                  size="xs"
                  options={SOURCE_OPTIONS}
                  value={downloadSource}
                  onChange={setDownloadSource}
                />
              </div>
              <div className="tier-list">
                {(['fast', 'precise'] as ModelTier[]).map((tier) => {
                  const pkg = sem?.packages.find((p) => p.tier === tier);
                  const isActive = sem?.config.provider === 'onnx' && (sem.config.onnxTier ?? 'fast') === tier;
                  const isDownloading = ws.downloadingTier === tier;
                  const prog = isDownloading && ws.downloadProgress?.tier === tier ? ws.downloadProgress : null;
                  const pct =
                    prog && prog.total > 0
                      ? Math.min(100, Math.round((prog.downloaded / prog.total) * 100))
                      : 0;
                  const pkgState = pkg?.state ?? 'missing';

                  return (
                    <div key={tier} className={`tier-card${isActive ? ' is-on' : ''}`}>
                      <div className="tier-card__top">
                        <div>
                          <div className="tier-card__name">
                            {TIER_LABEL[tier]}
                            {isActive && <span className="tag tag--label">当前启用</span>}
                          </div>
                          <div className="tier-card__desc">{TIER_DESC[tier]}</div>
                        </div>
                        <span className={`tag${pkgState === 'invalid' ? ' tag--warn' : ''}`}>
                          {PACKAGE_STATE_LABEL[pkgState]}
                        </span>
                      </div>

                      {prog && (
                        <div className="dl-prog">
                          <div className="dl-prog__bar">
                            <div className="dl-prog__fill" style={{ width: `${pct}%` }} />
                          </div>
                          <div className="dl-prog__txt">
                            {DOWNLOAD_STATE_LABEL[prog.state]}
                            {prog.total > 0 && ` · ${formatBytes(prog.downloaded)} / ${formatBytes(prog.total)} (${pct}%)`}
                          </div>
                        </div>
                      )}

                      <div className="tier-card__ops">
                        {isDownloading ? (
                          <button
                            type="button"
                            className="btn btn--sm"
                            onClick={() => void ws.cancelModelDownload()}
                          >
                            取消下载
                          </button>
                        ) : (
                          pkgState !== 'installed' && (
                            <button
                              type="button"
                              className="btn btn--sm"
                              disabled={ws.downloadingTier !== null}
                              onClick={() => void ws.downloadModel(tier, downloadSource)}
                            >
                              <Icon name="download" size={13} />
                              {pkgState === 'partial' ? '断点续传' : '下载模型'}
                            </button>
                          )
                        )}
                        <button
                          type="button"
                          className={`btn btn--sm${pkgState === 'installed' && !isActive ? ' btn--primary' : ''}`}
                          disabled={semBusy || isActive}
                          onClick={async () => {
                            setSemBusy(true);
                            await ws.configureSemantic({ provider: 'onnx', onnxTier: tier });
                            setSemBusy(false);
                          }}
                        >
                          {isActive ? '使用中' : '设为当前模型'}
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          {providerDraft === 'ollama' && (
            <section className="pop__sec pop__sec--last">
              <div className="pop__h">本机 Ollama（仅回环地址）</div>
              <div className="sem-form">
                <label className="sem-field">
                  <span>服务地址</span>
                  <input
                    className="field field--mono"
                    value={ollamaUrl}
                    onChange={(e) => setOllamaUrl(e.target.value)}
                    placeholder="http://127.0.0.1:11434"
                    spellCheck={false}
                  />
                </label>
                <label className="sem-field">
                  <span>模型名称</span>
                  <input
                    className="field field--mono"
                    value={ollamaModel}
                    onChange={(e) => setOllamaModel(e.target.value)}
                    placeholder="nomic-embed-text"
                    spellCheck={false}
                  />
                </label>
                <div className="sem-actions">
                  <button
                    type="button"
                    className="btn btn--sm"
                    disabled={semBusy || !ollamaModel.trim()}
                    onClick={() => void saveOllama(true)}
                  >
                    <Icon name="plug" size={13} />
                    保存并测试
                  </button>
                  <button
                    type="button"
                    className="btn btn--sm btn--primary"
                    disabled={semBusy || !ollamaModel.trim()}
                    onClick={() => void saveOllama(false)}
                  >
                    启用 Ollama
                  </button>
                </div>
                {connTest && <ConnTestBadge res={connTest} />}
              </div>
            </section>
          )}

          {providerDraft === 'openai' && (
            <section className="pop__sec pop__sec--last">
              <div className="pop__h">OpenAI 兼容接口（HTTPS + 钥匙串）</div>
              <div className="sem-form">
                <label className="sem-field">
                  <span>接口地址</span>
                  <input
                    className="field field--mono"
                    value={openaiUrl}
                    onChange={(e) => setOpenaiUrl(e.target.value)}
                    placeholder="https://api.openai.com/v1"
                    spellCheck={false}
                  />
                </label>
                <label className="sem-field">
                  <span>模型名称</span>
                  <input
                    className="field field--mono"
                    value={openaiModel}
                    onChange={(e) => setOpenaiModel(e.target.value)}
                    placeholder="text-embedding-3-small"
                    spellCheck={false}
                  />
                </label>
                <div className="sem-field">
                  <div className="sem-field__head">
                    <span>API 密钥</span>
                    <span className={`tag${sem?.hasApiKey ? ' tag--label' : ''}`}>
                      <Icon name="key" size={11} />
                      {sem?.hasApiKey ? '钥匙串已存' : '未配置密钥'}
                    </span>
                  </div>
                  <div className="sem-key-row">
                    <input
                      type="password"
                      className="field field--mono"
                      value={apiKeyDraft}
                      onChange={(e) => setApiKeyDraft(e.target.value)}
                      placeholder={sem?.hasApiKey ? '已存入系统钥匙串（输入新密钥可覆盖）' : '输入 API Key，只写不读'}
                      autoComplete="off"
                      spellCheck={false}
                    />
                    <button
                      type="button"
                      className="btn btn--sm"
                      disabled={semBusy || !apiKeyDraft.trim()}
                      onClick={() => void saveApiKey()}
                    >
                      存入
                    </button>
                    {sem?.hasApiKey && (
                      <button
                        type="button"
                        className="btn btn--sm"
                        disabled={semBusy}
                        onClick={() => void ws.clearApiKey()}
                      >
                        清除
                      </button>
                    )}
                  </div>
                </div>

                <label className="opt opt--compact">
                  <div>
                    <div className="opt__t">确认向该云端接口发送节点文本</div>
                    <div className="opt__d">仅发送文件名与节点纯文本用于向量计算，绝不发送本地路径或原文件</div>
                  </div>
                  <Switch
                    label="确认向云端接口发送节点文本"
                    checked={cloudConsent}
                    disabled={semBusy}
                    onChange={(v) => void handleCloudConsentChange(v)}
                  />
                </label>

                <div className="sem-actions">
                  <button
                    type="button"
                    className="btn btn--sm"
                    disabled={semBusy || !openaiModel.trim()}
                    onClick={() => void saveOpenAi(true)}
                  >
                    <Icon name="plug" size={13} />
                    保存并测试
                  </button>
                  <button
                    type="button"
                    className="btn btn--sm btn--primary"
                    disabled={semBusy || !openaiModel.trim()}
                    onClick={() => void saveOpenAi(false)}
                  >
                    启用接口
                  </button>
                </div>
                {connTest && <ConnTestBadge res={connTest} />}
              </div>
            </section>
          )}
        </>
      )}
    </div>
  );
}

function ConnTestBadge({ res }: { res: SemanticConnectionTestResult }) {
  return (
    <div className={`conn-res ${res.ok ? 'is-ok' : 'is-err'}`}>
      <Icon name={res.ok ? 'check' : 'alert'} size={13} />
      {res.ok ? (
        <span>
          连通正常{res.dim ? ` · ${res.dim} 维` : ''}
          {res.latencyMs !== undefined ? ` · ${res.latencyMs} ms` : ''}
        </span>
      ) : (
        <span>
          连通失败{res.error ? `：${humanizeStatusMessage(res.error)}` : ''}
        </span>
      )}
    </div>
  );
}
