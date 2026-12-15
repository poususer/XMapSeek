import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  Activity,
  Brain,
  CheckCircle2,
  Download,
  FolderPlus,
  KeyRound,
  RefreshCw,
  RotateCcw,
  Settings2,
  Trash2,
  X,
} from 'lucide-react';
import type {
  Directory,
  Exclusion,
  Id,
  IndexingStatus,
  ModelDownloadSource,
  ModelTier,
  SemanticConfig,
  SemanticProvider,
  SemanticStatus,
  Settings,
} from '../../../lib/types';
import {
  DIRECTORY_STATE_LABELS,
  INDEXING_STATE_LABELS,
  MODEL_PACKAGE_STATE_LABELS,
  MODEL_SOURCE_LABELS,
  MODEL_TIER_META,
  PROVIDER_META,
  formatBytes,
  formatModelDisplayName,
} from '../i18n';
import type { DownloadProgressView, DrawerTab } from '../types';
import {
  FolioCheckbox,
  FolioDropdown,
  FolioSwitch,
  SegmentedControl,
} from './UiPrimitives';
import styles from '../variant-c.module.css';

interface StudioDrawerProps {
  open: boolean;
  tab: DrawerTab;
  onTabChange: (tab: DrawerTab) => void;
  onClose: () => void;
  directories: Directory[];
  exclusions: Exclusion[];
  indexingStatus: IndexingStatus;
  semanticStatus: SemanticStatus | null;
  settings: Settings;
  downloadProgress: DownloadProgressView | null;
  onAddDirectory: (path: string, alias?: string) => Promise<boolean>;
  onToggleDirectory: (dirId: Id, enabled: boolean) => Promise<void>;
  onRescanDirectory: (dirId: Id, label: string) => Promise<void>;
  onRemoveDirectory: (dirId: Id, label: string) => Promise<void>;
  onRemoveExclusion: (exclusionId: Id, label: string) => Promise<void>;
  onConfigureSemantic: (config: SemanticConfig) => Promise<boolean>;
  onSaveApiKey: (secret: string) => Promise<boolean>;
  onClearApiKey: () => Promise<void>;
  onDownloadModel: (tier: ModelTier, source: ModelDownloadSource) => Promise<void>;
  onCancelDownload: () => Promise<void>;
  onTestSemantic: () => Promise<unknown>;
  onUpdateShortcut: (shortcut: string) => Promise<void>;
  onToggleLocate: (locate: boolean) => Promise<void>;
}

const SOURCE_OPTIONS: { value: ModelDownloadSource; label: string }[] = (
  ['auto', 'hf-mirror', 'modelscope', 'huggingface'] as ModelDownloadSource[]
).map((value) => ({ value, label: MODEL_SOURCE_LABELS[value] }));

export function StudioDrawer({
  open,
  tab,
  onTabChange,
  onClose,
  directories,
  exclusions,
  indexingStatus,
  semanticStatus,
  settings,
  downloadProgress,
  onAddDirectory,
  onToggleDirectory,
  onRescanDirectory,
  onRemoveDirectory,
  onRemoveExclusion,
  onConfigureSemantic,
  onSaveApiKey,
  onClearApiKey,
  onDownloadModel,
  onCancelDownload,
  onTestSemantic,
  onUpdateShortcut,
  onToggleLocate,
}: StudioDrawerProps) {
  const [newDirPath, setNewDirPath] = useState('');
  const [newDirAlias, setNewDirAlias] = useState('');

  const [provider, setProvider] = useState<SemanticProvider>('off');
  const [onnxTier, setOnnxTier] = useState<ModelTier>('fast');
  const [downloadSource, setDownloadSource] = useState<ModelDownloadSource>('auto');
  const [baseUrl, setBaseUrl] = useState('');
  const [modelName, setModelName] = useState('');
  const [cloudConsent, setCloudConsent] = useState(false);
  const [apiKeyDraft, setApiKeyDraft] = useState('');
  const [testingConn, setTestingConn] = useState(false);

  const [shortcutDraft, setShortcutDraft] = useState(settings.shortcut);

  useEffect(() => {
    if (!semanticStatus) return;
    setProvider(semanticStatus.config.provider);
    setOnnxTier(semanticStatus.config.onnxTier ?? 'fast');
    setBaseUrl(
      semanticStatus.config.baseUrl ??
        (semanticStatus.config.provider === 'ollama'
          ? 'http://127.0.0.1:11434'
          : 'https://api.openai.com/v1'),
    );
    setModelName(
      semanticStatus.config.model ??
        (semanticStatus.config.provider === 'ollama'
          ? 'bge-m3'
          : 'text-embedding-3-small'),
    );
    setCloudConsent(Boolean(semanticStatus.config.cloudConsent));
  }, [semanticStatus, open]);

  useEffect(() => {
    setShortcutDraft(settings.shortcut);
  }, [settings.shortcut]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const handleAddDir = async () => {
    if (!newDirPath.trim()) return;
    const ok = await onAddDirectory(newDirPath.trim(), newDirAlias.trim());
    if (ok) {
      setNewDirPath('');
      setNewDirAlias('');
    }
  };

  const handleApplySemantic = async () => {
    const payload: SemanticConfig =
      provider === 'off'
        ? { provider: 'off' }
        : provider === 'onnx'
          ? { provider: 'onnx', onnxTier }
          : provider === 'ollama'
            ? {
                provider: 'ollama',
                baseUrl: baseUrl.trim() || 'http://127.0.0.1:11434',
                model: modelName.trim() || 'bge-m3',
              }
            : {
                provider: 'openai',
                baseUrl: baseUrl.trim() || 'https://api.openai.com/v1',
                model: modelName.trim() || 'text-embedding-3-small',
                cloudConsent,
              };
    await onConfigureSemantic(payload);
  };

  const handleSaveKey = async () => {
    if (!apiKeyDraft.trim()) return;
    const ok = await onSaveApiKey(apiKeyDraft.trim());
    if (ok) setApiKeyDraft('');
  };

  const coveragePct =
    semanticStatus && semanticStatus.eligible > 0
      ? Math.round((semanticStatus.vectorReady / semanticStatus.eligible) * 100)
      : 0;

  return (
    <AnimatePresence>
      {open && (
        <>
          <motion.div
            className={styles.drawerBackdrop}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.22 }}
            onClick={onClose}
          />
          <motion.aside
            role="dialog"
            aria-modal="true"
            aria-label="笺络工坊设置"
            className={styles.drawerPanel}
            initial={{ x: 40, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            exit={{ x: 40, opacity: 0 }}
            transition={{ type: 'spring', stiffness: 360, damping: 32 }}
          >
            <div className={styles.drawerHeader}>
              <div className={styles.drawerTitleGroup}>
                <h2 className={styles.drawerTitle}>笺络工坊</h2>
                <span className={styles.drawerSub}>管理导图目录、索引状态与语义理解引擎</span>
              </div>
              <button
                type="button"
                className={`${styles.btn} ${styles.btnGhost} ${styles.btnSm}`}
                aria-label="关闭工坊抽屉"
                onClick={onClose}
              >
                <X size={16} />
              </button>
            </div>

            <div className={styles.drawerTabRow}>
              <SegmentedControl<DrawerTab>
                ariaLabel="工坊分页"
                layoutGroupId="vc-drawer-tab"
                value={tab}
                onChange={onTabChange}
                options={[
                  { value: 'library', label: '目录与索引', icon: <Activity size={13} /> },
                  { value: 'semantic', label: '语义引擎', icon: <Brain size={13} /> },
                  { value: 'preferences', label: '偏好与屏蔽', icon: <Settings2 size={13} /> },
                ]}
              />
            </div>

            <div className={styles.drawerBody}>
              <AnimatePresence mode="wait" initial={false}>
                {tab === 'library' && (
                  <motion.div
                    key="drawer-library"
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -6 }}
                    transition={{ duration: 0.18 }}
                    style={{ display: 'flex', flexDirection: 'column', gap: 14 }}
                  >
                    {/* Index Status Card */}
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>
                        <span>本地索引状态</span>
                        <span className={styles.dirStatusPill}>
                          {INDEXING_STATE_LABELS[indexingStatus.state]}
                        </span>
                      </h3>
                      <p className={styles.folioCardDesc}>
                        已守护 {indexingStatus.current} / {indexingStatus.total} 份导图文件
                        {indexingStatus.failedFiles > 0
                          ? ` · ${indexingStatus.failedFiles} 份解析异常`
                          : ' · 全部健康'}
                        {indexingStatus.embedPending > 0
                          ? ` · 待生成语义向量 ${indexingStatus.embedPending} 个节点`
                          : ''}
                      </p>
                      {indexingStatus.currentFile && (
                        <div style={{ fontSize: 12, color: 'var(--vc-ink-muted)' }}>
                          正在读取：{indexingStatus.currentFile}
                        </div>
                      )}
                    </div>

                    {/* Multi-Directory List */}
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>
                        <span>已接入导图目录（{directories.length}）</span>
                      </h3>
                      {directories.length === 0 ? (
                        <p className={styles.folioCardDesc}>
                          尚未接入任何导图目录，请在下方添加包含 .xmind 文件的文件夹。
                        </p>
                      ) : (
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                          {directories.map((dir) => {
                            const displayName = dir.alias || dir.path;
                            return (
                              <div key={dir.id} className={styles.dirRow}>
                                <div className={styles.dirRowMain}>
                                  <div className={styles.dirName}>
                                    <span>{displayName}</span>
                                    <span className={styles.dirStatusPill}>
                                      {DIRECTORY_STATE_LABELS[dir.state]} · {dir.fileCount} 份
                                    </span>
                                  </div>
                                  <span className={styles.dirPath} title={dir.path}>
                                    {dir.path}
                                  </span>
                                </div>
                                <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                                  <FolioSwitch
                                    checked={dir.enabled}
                                    onChange={(next) => void onToggleDirectory(dir.id, next)}
                                    ariaLabel={`启用或停用目录 ${displayName}`}
                                  />
                                  <button
                                    type="button"
                                    className={`${styles.btn} ${styles.btnGhost} ${styles.btnSm}`}
                                    title="重新扫描此目录"
                                    onClick={() => void onRescanDirectory(dir.id, displayName)}
                                  >
                                    <RefreshCw size={13} />
                                  </button>
                                  <button
                                    type="button"
                                    className={`${styles.btn} ${styles.btnGhost} ${styles.btnSm}`}
                                    title="移除此目录"
                                    onClick={() => void onRemoveDirectory(dir.id, displayName)}
                                  >
                                    <Trash2 size={13} style={{ color: 'var(--vc-vermilion)' }} />
                                  </button>
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>

                    {/* Add Directory Card */}
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>
                        <span>接入新导图目录</span>
                      </h3>
                      <div className={styles.fieldGroup}>
                        <label className={styles.fieldLabel}>本地目录路径</label>
                        <input
                          type="text"
                          className={styles.textInput}
                          value={newDirPath}
                          onChange={(e) => setNewDirPath(e.target.value)}
                          placeholder="例如：D:/Notes/MindMaps"
                        />
                      </div>
                      <div className={styles.formRow}>
                        <input
                          type="text"
                          className={styles.textInput}
                          value={newDirAlias}
                          onChange={(e) => setNewDirAlias(e.target.value)}
                          placeholder="目录别名（可选，如「项目资料」）"
                        />
                        <button
                          type="button"
                          className={`${styles.btn} ${styles.btnPrimary}`}
                          disabled={!newDirPath.trim()}
                          onClick={() => void handleAddDir()}
                        >
                          <FolderPlus size={14} />
                          <span>接入</span>
                        </button>
                      </div>
                    </div>
                  </motion.div>
                )}

                {tab === 'semantic' && (
                  <motion.div
                    key="drawer-semantic"
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -6 }}
                    transition={{ duration: 0.18 }}
                    style={{ display: 'flex', flexDirection: 'column', gap: 14 }}
                  >
                    {/* Semantic Status Banner */}
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>
                        <span>{formatModelDisplayName(semanticStatus?.modelId ?? null)}</span>
                        <span className={styles.dirStatusPill}>
                          {semanticStatus?.ready ? '语义已就绪' : '仅关键词检索'}
                        </span>
                      </h3>
                      <div className={styles.progressTrack}>
                        <motion.div
                          className={styles.progressFill}
                          initial={{ width: 0 }}
                          animate={{ width: `${coveragePct}%` }}
                          transition={{ duration: 0.45, ease: [0.22, 1, 0.36, 1] }}
                        />
                      </div>
                      <p className={styles.folioCardDesc}>
                        已完成语义索引节点：{semanticStatus?.vectorReady ?? 0} /{' '}
                        {semanticStatus?.eligible ?? 0}（{coveragePct}%）
                      </p>
                    </div>

                    {/* Provider Selector */}
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>选择语义计算方式</h3>
                      <div className={styles.providerGrid}>
                        {(['off', 'onnx', 'ollama', 'openai'] as SemanticProvider[]).map((p) => (
                          <button
                            key={p}
                            type="button"
                            className={`${styles.providerOption} ${provider === p ? styles.providerOptionActive : ''}`}
                            onClick={() => {
                              setProvider(p);
                              if (p === 'ollama' && !baseUrl) {
                                setBaseUrl('http://127.0.0.1:11434');
                                setModelName('bge-m3');
                              } else if (p === 'openai' && !baseUrl) {
                                setBaseUrl('https://api.openai.com/v1');
                                setModelName('text-embedding-3-small');
                              }
                            }}
                          >
                            <span className={styles.providerOptionTitle}>
                              {PROVIDER_META[p].label}
                            </span>
                            <span className={styles.providerOptionDesc}>
                              {PROVIDER_META[p].desc}
                            </span>
                          </button>
                        ))}
                      </div>
                    </div>

                    {/* ONNX Two-Tier Local Model Setup */}
                    {provider === 'onnx' && (
                      <div className={styles.folioCard}>
                        <h3 className={styles.folioCardTitle}>本地离线模型档位</h3>
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 9 }}>
                          {(['fast', 'precise'] as ModelTier[]).map((tier) => {
                            const pkg = semanticStatus?.packages.find((x) => x.tier === tier);
                            const isSelected = onnxTier === tier;
                            const isDownloadingThis =
                              downloadProgress &&
                              downloadProgress.tier === tier &&
                              downloadProgress.state === 'downloading';
                            const pct =
                              isDownloadingThis && downloadProgress.total > 0
                                ? Math.round(
                                    (downloadProgress.downloaded / downloadProgress.total) * 100,
                                  )
                                : pkg && pkg.total > 0
                                  ? Math.round((pkg.bytes / pkg.total) * 100)
                                  : 0;

                            return (
                              <div
                                key={tier}
                                className={`${styles.providerOption} ${isSelected ? styles.providerOptionActive : ''}`}
                                style={{ width: '100%', gap: 8 }}
                                onClick={() => setOnnxTier(tier)}
                                role="button"
                                tabIndex={0}
                                onKeyDown={(e) => {
                                  if (e.key === 'Enter' || e.key === ' ') {
                                    e.preventDefault();
                                    setOnnxTier(tier);
                                  }
                                }}
                              >
                                <div
                                  style={{
                                    width: '100%',
                                    display: 'flex',
                                    alignItems: 'center',
                                    justifyContent: 'space-between',
                                    gap: 8,
                                  }}
                                >
                                  <span className={styles.providerOptionTitle}>
                                    {MODEL_TIER_META[tier].name} · {MODEL_TIER_META[tier].badge}
                                  </span>
                                  <span className={styles.dirStatusPill}>
                                    {pkg ? MODEL_PACKAGE_STATE_LABELS[pkg.state] : '未下载'}
                                  </span>
                                </div>
                                <span className={styles.providerOptionDesc}>
                                  {MODEL_TIER_META[tier].subtitle}
                                </span>
                                {(isDownloadingThis || (pkg && pkg.state === 'partial')) && (
                                  <div style={{ width: '100%', display: 'flex', flexDirection: 'column', gap: 4 }}>
                                    <div className={styles.progressTrack}>
                                      <div
                                        className={styles.progressFill}
                                        style={{ width: `${pct}%` }}
                                      />
                                    </div>
                                    <span style={{ fontSize: 11, color: 'var(--vc-ink-muted)' }}>
                                      {isDownloadingThis
                                        ? `正在下载 ${formatBytes(downloadProgress.downloaded)} / ${formatBytes(downloadProgress.total)}`
                                        : `已下载 ${pct}%`}
                                    </span>
                                  </div>
                                )}
                                <div
                                  style={{
                                    width: '100%',
                                    display: 'flex',
                                    justifyContent: 'flex-end',
                                    gap: 8,
                                    marginTop: 2,
                                  }}
                                  onClick={(e) => e.stopPropagation()}
                                >
                                  {isDownloadingThis ? (
                                    <button
                                      type="button"
                                      className={`${styles.btn} ${styles.btnSm}`}
                                      onClick={() => void onCancelDownload()}
                                    >
                                      取消下载
                                    </button>
                                  ) : pkg?.state === 'installed' ? (
                                    <span
                                      style={{
                                        display: 'inline-flex',
                                        alignItems: 'center',
                                        gap: 4,
                                        fontSize: 12,
                                        color: 'var(--vc-teal)',
                                        fontWeight: 600,
                                      }}
                                    >
                                      <CheckCircle2 size={14} />
                                      本地模型已就绪
                                    </span>
                                  ) : (
                                    <button
                                      type="button"
                                      className={`${styles.btn} ${styles.btnSm}`}
                                      onClick={() => void onDownloadModel(tier, downloadSource)}
                                    >
                                      <Download size={13} />
                                      <span>下载并安装</span>
                                    </button>
                                  )}
                                </div>
                              </div>
                            );
                          })}
                        </div>

                        <div className={styles.fieldGroup}>
                          <span className={styles.fieldLabel}>模型下载线路</span>
                          <FolioDropdown<ModelDownloadSource>
                            ariaLabel="选择模型下载线路"
                            value={downloadSource}
                            onChange={setDownloadSource}
                            options={SOURCE_OPTIONS}
                          />
                        </div>
                      </div>
                    )}

                    {/* Ollama Setup */}
                    {provider === 'ollama' && (
                      <div className={styles.folioCard}>
                        <h3 className={styles.folioCardTitle}>本地 Ollama 服务</h3>
                        <div className={styles.fieldGroup}>
                          <label className={styles.fieldLabel}>服务地址</label>
                          <input
                            type="text"
                            className={styles.textInput}
                            value={baseUrl}
                            onChange={(e) => setBaseUrl(e.target.value)}
                            placeholder="http://127.0.0.1:11434"
                          />
                        </div>
                        <div className={styles.fieldGroup}>
                          <label className={styles.fieldLabel}>向量模型名称</label>
                          <input
                            type="text"
                            className={styles.textInput}
                            value={modelName}
                            onChange={(e) => setModelName(e.target.value)}
                            placeholder="例如：bge-m3 或 nomic-embed-text"
                          />
                        </div>
                      </div>
                    )}

                    {/* OpenAI-Compatible Setup */}
                    {provider === 'openai' && (
                      <div className={styles.folioCard}>
                        <h3 className={styles.folioCardTitle}>云端兼容接口</h3>
                        <div className={styles.fieldGroup}>
                          <label className={styles.fieldLabel}>接口地址</label>
                          <input
                            type="text"
                            className={styles.textInput}
                            value={baseUrl}
                            onChange={(e) => setBaseUrl(e.target.value)}
                            placeholder="https://api.openai.com/v1"
                          />
                        </div>
                        <div className={styles.fieldGroup}>
                          <label className={styles.fieldLabel}>模型名称</label>
                          <input
                            type="text"
                            className={styles.textInput}
                            value={modelName}
                            onChange={(e) => setModelName(e.target.value)}
                            placeholder="text-embedding-3-small"
                          />
                        </div>
                        <div className={styles.fieldGroup}>
                          <label className={styles.fieldLabel}>
                            接口密钥（{semanticStatus?.hasApiKey ? '已安全存入凭据库' : '尚未设置'}）
                          </label>
                          <div className={styles.formRow}>
                            <input
                              type="password"
                              className={styles.textInput}
                              value={apiKeyDraft}
                              onChange={(e) => setApiKeyDraft(e.target.value)}
                              placeholder="输入密钥后点击保存，绝不明文落盘"
                            />
                            <button
                              type="button"
                              className={`${styles.btn} ${styles.btnSm}`}
                              disabled={!apiKeyDraft.trim()}
                              onClick={() => void handleSaveKey()}
                            >
                              <KeyRound size={13} />
                              <span>保存</span>
                            </button>
                            {semanticStatus?.hasApiKey && (
                              <button
                                type="button"
                                className={`${styles.btn} ${styles.btnGhost} ${styles.btnSm}`}
                                onClick={() => void onClearApiKey()}
                              >
                                清除
                              </button>
                            )}
                          </div>
                        </div>

                        <FolioCheckbox
                          checked={cloudConsent}
                          onChange={setCloudConsent}
                          label="我知悉开启云端语义服务后，用于生成向量的导图节点文本将发送至上述接口地址。"
                        />
                      </div>
                    )}

                    <div className={styles.formRow} style={{ justifyContent: 'flex-end' }}>
                      <button
                        type="button"
                        className={styles.btn}
                        disabled={testingConn}
                        onClick={async () => {
                          setTestingConn(true);
                          await onTestSemantic();
                          setTestingConn(false);
                        }}
                      >
                        <span>{testingConn ? '检测中…' : '测试连通性'}</span>
                      </button>
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnPrimary}`}
                        onClick={() => void handleApplySemantic()}
                      >
                        <span>应用配置</span>
                      </button>
                    </div>
                  </motion.div>
                )}

                {tab === 'preferences' && (
                  <motion.div
                    key="drawer-prefs"
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -6 }}
                    transition={{ duration: 0.18 }}
                    style={{ display: 'flex', flexDirection: 'column', gap: 14 }}
                  >
                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>交互与唤起偏好</h3>
                      <div className={styles.fieldGroup}>
                        <label className={styles.fieldLabel}>全局唤起快捷键</label>
                        <div className={styles.formRow}>
                          <input
                            type="text"
                            className={styles.textInput}
                            value={shortcutDraft}
                            onChange={(e) => setShortcutDraft(e.target.value)}
                            placeholder="例如：Alt+Space"
                          />
                          <button
                            type="button"
                            className={styles.btn}
                            disabled={!shortcutDraft.trim() || shortcutDraft === settings.shortcut}
                            onClick={() => void onUpdateShortcut(shortcutDraft.trim())}
                          >
                            保存
                          </button>
                        </div>
                      </div>

                      <div
                        style={{
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          gap: 12,
                          paddingTop: 4,
                        }}
                      >
                        <div>
                          <div style={{ fontSize: 13, fontWeight: 600 }}>打开 XMind 时默认定位节点</div>
                          <div style={{ fontSize: 12, color: 'var(--vc-ink-muted)' }}>
                            打开原导图后自动尝试跳转至当前选中的主题节点
                          </div>
                        </div>
                        <FolioSwitch
                          checked={settings.locateEnabled}
                          onChange={(next) => void onToggleLocate(next)}
                          ariaLabel="默认开启打开并定位"
                        />
                      </div>
                    </div>

                    <div className={styles.folioCard}>
                      <h3 className={styles.folioCardTitle}>
                        <span>已屏蔽目录与文件（{exclusions.length}）</span>
                      </h3>
                      {exclusions.length === 0 ? (
                        <p className={styles.folioCardDesc}>
                          当前没有屏蔽项。在主界面右键点击任意子目录胶囊即可临时屏蔽。
                        </p>
                      ) : (
                        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                          {exclusions.map((ex) => (
                            <div key={ex.id} className={styles.dirRow}>
                              <div className={styles.dirRowMain}>
                                <span className={styles.dirName}>{ex.relPath}</span>
                                <span className={styles.dirPath}>
                                  {ex.kind === 'dir' ? '子目录屏蔽' : '单文件屏蔽'}
                                </span>
                              </div>
                              <button
                                type="button"
                                className={`${styles.btn} ${styles.btnSm}`}
                                onClick={() => void onRemoveExclusion(ex.id, ex.relPath)}
                              >
                                <RotateCcw size={12} />
                                <span>恢复</span>
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
          </motion.aside>
        </>
      )}
    </AnimatePresence>
  );
}
