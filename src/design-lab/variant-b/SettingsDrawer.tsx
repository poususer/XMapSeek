import { motion } from 'motion/react';
import {
  Cloud,
  Cpu,
  FolderPlus,
  Key,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react';
import { useState } from 'react';
import type {
  Directory,
  IndexingStatus,
  ModelDownloadSource,
  ModelTier,
  SemanticConfig,
  SemanticConnectionTestResult,
  SemanticProvider,
  SemanticStatus,
} from '../../lib/types';
import {
  DIRECTORY_STATE_LABEL,
  INDEXING_STATE_LABEL,
  MODEL_DOWNLOAD_STATE_LABEL,
  MODEL_PACKAGE_STATE_LABEL,
  MODEL_SOURCE_LABEL,
  MODEL_TIER_HINT,
  MODEL_TIER_LABEL,
  PROVIDER_HINT,
  PROVIDER_LABEL,
  formatBytes,
  formatCount,
} from './copy';
import { Switch, VB_EASE, useMotionOK } from './ui';

const PROVIDERS: SemanticProvider[] = ['off', 'onnx', 'ollama', 'openai'];
const TIERS: ModelTier[] = ['fast', 'precise'];
const SOURCES: ModelDownloadSource[] = ['auto', 'huggingface', 'hf-mirror', 'modelscope'];

export function SettingsDrawer({
  onClose,
  directories,
  indexing,
  semantic,
  download,
  onAddDirectory,
  onRemoveDirectory,
  onToggleDirectory,
  onRescanDirectory,
  onConfigureSemantic,
  onSetApiKey,
  onClearApiKey,
  onDownloadModel,
  onCancelDownload,
  onTestConnection,
}: {
  onClose: () => void;
  directories: readonly Directory[];
  indexing: IndexingStatus | null;
  semantic: SemanticStatus | null;
  download: { tier: ModelTier; downloaded: number; total: number; state: string } | null;
  onAddDirectory: (path: string, alias: string) => Promise<void>;
  onRemoveDirectory: (dirId: number) => Promise<void>;
  onToggleDirectory: (dirId: number, enabled: boolean) => Promise<void>;
  onRescanDirectory: (dirId: number) => Promise<void>;
  onConfigureSemantic: (config: SemanticConfig) => Promise<boolean>;
  onSetApiKey: (secret: string) => Promise<boolean>;
  onClearApiKey: () => Promise<boolean>;
  onDownloadModel: (tier: ModelTier, source: ModelDownloadSource) => Promise<void>;
  onCancelDownload: () => Promise<void>;
  onTestConnection: () => Promise<SemanticConnectionTestResult>;
}) {
  const ok = useMotionOK();
  const [path, setPath] = useState('');
  const [alias, setAlias] = useState('');
  const [adding, setAdding] = useState(false);
  const [secret, setSecret] = useState('');
  const [testResult, setTestResult] = useState<SemanticConnectionTestResult | null>(null);
  const [testing, setTesting] = useState(false);
  const [source, setSource] = useState<ModelDownloadSource>('auto');

  const provider = semantic?.config.provider ?? 'off';
  const tier = semantic?.config.onnxTier ?? 'fast';

  const patchConfig = async (patch: Partial<SemanticConfig>) => {
    const base: SemanticConfig = semantic?.config ?? { provider: 'off' };
    await onConfigureSemantic({ ...base, ...patch });
  };

  const handleAdd = async () => {
    if (!path.trim() || adding) {
      return;
    }
    setAdding(true);
    try {
      await onAddDirectory(path, alias);
      setPath('');
      setAlias('');
    } catch {
      /* 提示已由上层给出 */
    } finally {
      setAdding(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    const result = await onTestConnection();
    setTestResult(result);
    setTesting(false);
  };

  const progress =
    download && download.total > 0 ? Math.min(1, download.downloaded / download.total) : 0;

  return (
    <>
      <motion.div
        className="vb-scrim"
        onClick={onClose}
        initial={ok ? { opacity: 0 } : false}
        animate={{ opacity: 1 }}
        exit={ok ? { opacity: 0 } : undefined}
        transition={{ duration: 0.25, ease: VB_EASE }}
      />
      <motion.aside
        className="vb-drawer"
        role="dialog"
        aria-label="目录与语义设置"
        initial={ok ? { x: '100%' } : false}
        animate={{ x: 0 }}
        exit={ok ? { x: '100%' } : undefined}
        transition={{ type: 'spring', stiffness: 320, damping: 34, duration: ok ? undefined : 0 }}
      >
        <div className="vb-drawer__head">
          <div className="vb-drawer__title">目录与语义</div>
          <button type="button" className="vb-icon-btn" onClick={onClose} aria-label="收起">
            <X size={16} strokeWidth={1.8} />
          </button>
        </div>

        <div className="vb-drawer__body">
          {/* 目录 */}
          <section>
            <div className="vb-sec__head">
              <span className="vb-sec__title">检索目录</span>
              <span className="vb-sec__sub">共 {directories.length} 个</span>
            </div>
            {directories.map((dir) => (
              <div className="vb-dir" key={dir.id}>
                <div className="vb-dir__top">
                  <span className="vb-dir__name">{dir.alias ?? '未命名目录'}</span>
                  <span className="vb-tag vb-tag--good">{DIRECTORY_STATE_LABEL[dir.state]}</span>
                </div>
                <div className="vb-dir__path">{dir.path}</div>
                <div className="vb-dir__foot">
                  <span className="vb-kv">
                    <span className="vb-kv__k">导图</span>
                    {formatCount(dir.fileCount)} 份
                  </span>
                  <span className="vb-meta__spacer" />
                  <Switch
                    checked={dir.enabled}
                    onChange={(next) => void onToggleDirectory(dir.id, next)}
                    label={dir.enabled ? '参与检索' : '已暂停'}
                  />
                  <button
                    type="button"
                    className="vb-btn vb-btn--quiet vb-btn--sm"
                    onClick={() => void onRescanDirectory(dir.id)}
                  >
                    <RefreshCw size={12} strokeWidth={1.8} />
                    重新扫描
                  </button>
                  <button
                    type="button"
                    className="vb-btn vb-btn--quiet vb-btn--sm"
                    onClick={() => void onRemoveDirectory(dir.id)}
                  >
                    <Trash2 size={12} strokeWidth={1.8} />
                    移除
                  </button>
                </div>
              </div>
            ))}
            <div className="vb-card" style={{ marginTop: 10 }}>
              <div className="vb-field">
                <span className="vb-field__label">新增目录</span>
                <input
                  className="vb-field__input"
                  value={path}
                  onChange={(event) => setPath(event.target.value)}
                  placeholder="例如 D:/Notes/MindMaps"
                  spellCheck={false}
                />
                <input
                  className="vb-field__input"
                  value={alias}
                  onChange={(event) => setAlias(event.target.value)}
                  placeholder="别名（可留空）"
                  spellCheck={false}
                />
                <span className="vb-field__hint">
                  不能与已有目录互相包含，否则会重复索引。
                </span>
              </div>
              <div className="vb-row" style={{ marginTop: 10 }}>
                <button
                  type="button"
                  className="vb-btn vb-btn--ink vb-btn--sm"
                  onClick={() => void handleAdd()}
                  disabled={!path.trim() || adding}
                >
                  <FolderPlus size={13} strokeWidth={1.8} />
                  {adding ? '正在添加…' : '加入检索范围'}
                </button>
              </div>
            </div>
          </section>

          {/* 索引状态 */}
          <section>
            <div className="vb-sec__head">
              <span className="vb-sec__title">索引状态</span>
              <span className="vb-sec__sub">
                {indexing ? INDEXING_STATE_LABEL[indexing.state] : '读取中'}
              </span>
            </div>
            <div className="vb-card">
              <div className="vb-row vb-row--between">
                <span className="vb-kv">
                  <span className="vb-kv__k">已处理</span>
                  {indexing ? `${formatCount(indexing.current)} / ${formatCount(indexing.total)} 份` : '—'}
                </span>
                <span className="vb-kv">
                  <span className="vb-kv__k">读取失败</span>
                  {indexing ? `${formatCount(indexing.failedFiles)} 份` : '—'}
                </span>
              </div>
              {indexing && indexing.total > 0 ? (
                <div className="vb-meter" style={{ marginTop: 8 }}>
                  <motion.div
                    className="vb-meter__fill"
                    initial={false}
                    animate={{ width: `${Math.min(100, (indexing.current / indexing.total) * 100)}%` }}
                    transition={{ duration: 0.5, ease: VB_EASE }}
                  />
                </div>
              ) : null}
              {indexing?.currentFile ? (
                <div className="vb-field__hint" style={{ marginTop: 8 }}>
                  正在处理：{indexing.currentFile}
                </div>
              ) : null}
              {indexing && indexing.embedPending > 0 ? (
                <div className="vb-field__hint" style={{ marginTop: 6 }}>
                  还有 {formatCount(indexing.embedPending)} 个节点等待生成语义向量
                </div>
              ) : null}
            </div>
          </section>

          {/* 语义档位 */}
          <section>
            <div className="vb-sec__head">
              <span className="vb-sec__title">语义检索</span>
              <span className="vb-sec__sub">
                {semantic ? (semantic.ready ? '已就绪' : '尚未就绪') : '读取中'}
              </span>
            </div>

            <div className="vb-choices">
              {PROVIDERS.map((item) => (
                <button
                  key={item}
                  type="button"
                  className="vb-choice"
                  data-on={provider === item}
                  onClick={() => void patchConfig({ provider: item })}
                >
                  <span className="vb-choice__name">{PROVIDER_LABEL[item]}</span>
                  <span className="vb-choice__hint">{PROVIDER_HINT[item]}</span>
                </button>
              ))}
            </div>

            {provider === 'onnx' ? (
              <div className="vb-card" style={{ marginTop: 10 }}>
                <div className="vb-field__label" style={{ marginBottom: 6 }}>
                  模型档位
                </div>
                <div className="vb-choices">
                  {TIERS.map((item) => {
                    const pkg = semantic?.packages.find((p) => p.tier === item);
                    return (
                      <button
                        key={item}
                        type="button"
                        className="vb-choice"
                        data-on={tier === item}
                        onClick={() => void patchConfig({ onnxTier: item })}
                      >
                        <span className="vb-choice__name">{MODEL_TIER_LABEL[item]}</span>
                        <span className="vb-choice__hint">
                          {pkg ? MODEL_PACKAGE_STATE_LABEL[pkg.state] : '—'} · {MODEL_TIER_HINT[item]}
                        </span>
                      </button>
                    );
                  })}
                </div>

                <div className="vb-field" style={{ marginTop: 10 }}>
                  <span className="vb-field__label">下载来源</span>
                  <div className="vb-choices">
                    {SOURCES.map((item) => (
                      <button
                        key={item}
                        type="button"
                        className="vb-choice"
                        data-on={source === item}
                        onClick={() => {
                          setSource(item);
                          void onDownloadModel(tier, item);
                        }}
                      >
                        <span className="vb-choice__name">{MODEL_SOURCE_LABEL[item]}</span>
                      </button>
                    ))}
                  </div>
                  <span className="vb-field__hint">
                    点选来源即开始下载「{MODEL_TIER_LABEL[tier]}」模型；下载可随时暂停。
                  </span>
                </div>

                {download ? (
                  <div style={{ marginTop: 10 }}>
                    <div className="vb-row vb-row--between">
                      <span className="vb-kv">
                        <span className="vb-kv__k">下载</span>
                        {MODEL_TIER_LABEL[download.tier]} ·{' '}
                        {MODEL_DOWNLOAD_STATE_LABEL[download.state as keyof typeof MODEL_DOWNLOAD_STATE_LABEL] ??
                          '进行中'}
                      </span>
                      <span className="vb-kv">
                        {formatBytes(download.downloaded)} / {formatBytes(download.total)}
                      </span>
                    </div>
                    <div className="vb-meter" style={{ marginTop: 6 }}>
                      <motion.div
                        className="vb-meter__fill"
                        initial={false}
                        animate={{ width: `${progress * 100}%` }}
                        transition={{ duration: 0.4, ease: VB_EASE }}
                      />
                    </div>
                    <div className="vb-row" style={{ marginTop: 8 }}>
                      <button
                        type="button"
                        className="vb-btn vb-btn--quiet vb-btn--sm"
                        onClick={() => void onCancelDownload()}
                      >
                        暂停下载
                      </button>
                    </div>
                  </div>
                ) : null}
              </div>
            ) : null}

            {provider === 'ollama' ? (
              <div className="vb-card" style={{ marginTop: 10 }}>
                <div className="vb-field">
                  <span className="vb-field__label">服务地址</span>
                  <input
                    className="vb-field__input"
                    defaultValue={semantic?.config.baseUrl ?? 'http://127.0.0.1:11434'}
                    onBlur={(event) => void patchConfig({ baseUrl: event.target.value })}
                    spellCheck={false}
                  />
                </div>
                <div className="vb-field" style={{ marginTop: 8 }}>
                  <span className="vb-field__label">模型名称</span>
                  <input
                    className="vb-field__input"
                    defaultValue={semantic?.config.model ?? 'bge-m3'}
                    onBlur={(event) => void patchConfig({ model: event.target.value })}
                    spellCheck={false}
                  />
                </div>
              </div>
            ) : null}

            {provider === 'openai' ? (
              <div className="vb-card" style={{ marginTop: 10 }}>
                <div className="vb-field">
                  <span className="vb-field__label">接口地址</span>
                  <input
                    className="vb-field__input"
                    defaultValue={semantic?.config.baseUrl ?? 'https://api.openai.com/v1'}
                    onBlur={(event) => void patchConfig({ baseUrl: event.target.value })}
                    spellCheck={false}
                  />
                </div>
                <div className="vb-field" style={{ marginTop: 8 }}>
                  <span className="vb-field__label">模型名称</span>
                  <input
                    className="vb-field__input"
                    defaultValue={semantic?.config.model ?? 'text-embedding-3-small'}
                    onBlur={(event) => void patchConfig({ model: event.target.value })}
                    spellCheck={false}
                  />
                </div>
                <div className="vb-field" style={{ marginTop: 8 }}>
                  <span className="vb-field__label">访问密钥</span>
                  <input
                    className="vb-field__input"
                    type="password"
                    value={secret}
                    onChange={(event) => setSecret(event.target.value)}
                    placeholder={semantic?.hasApiKey ? '已保存，留空则不变' : '粘贴密钥'}
                    spellCheck={false}
                  />
                  <span className="vb-field__hint">密钥保存在系统密钥保险箱，不会写进配置文件。</span>
                </div>
                <div className="vb-row" style={{ marginTop: 10 }}>
                  <Switch
                    checked={semantic?.config.cloudConsent === true}
                    onChange={(next) => void patchConfig({ cloudConsent: next })}
                    label="同意把节点文本发往云端"
                  />
                </div>
                <div className="vb-row" style={{ marginTop: 10 }}>
                  <button
                    type="button"
                    className="vb-btn vb-btn--ink vb-btn--sm"
                    onClick={() => {
                      if (secret.trim()) {
                        void onSetApiKey(secret).then((done) => {
                          if (done) {
                            setSecret('');
                          }
                        });
                      }
                    }}
                    disabled={!secret.trim()}
                  >
                    <Key size={13} strokeWidth={1.8} />
                    保存密钥
                  </button>
                  {semantic?.hasApiKey ? (
                    <button
                      type="button"
                      className="vb-btn vb-btn--quiet vb-btn--sm"
                      onClick={() => void onClearApiKey()}
                    >
                      清除密钥
                    </button>
                  ) : null}
                </div>
              </div>
            ) : null}

            <div className="vb-card" style={{ marginTop: 10 }}>
              <div className="vb-row vb-row--between">
                <span className="vb-kv">
                  <span className="vb-kv__k">向量覆盖</span>
                  {semantic ? `${formatCount(semantic.vectorReady)} / ${formatCount(semantic.eligible)} 个节点` : '—'}
                </span>
                <button
                  type="button"
                  className="vb-btn vb-btn--quiet vb-btn--sm"
                  onClick={() => void handleTest()}
                  disabled={testing}
                >
                  {provider === 'openai' ? <Cloud size={12} strokeWidth={1.8} /> : <Cpu size={12} strokeWidth={1.8} />}
                  {testing ? '测试中…' : '测试连接'}
                </button>
              </div>
              {testResult ? (
                <div className="vb-field__hint" style={{ marginTop: 8 }}>
                  {testResult.ok
                    ? `连接正常 · 向量维度 ${testResult.dim ?? '未知'} · 延迟 ${testResult.latencyMs ?? 0} 毫秒`
                    : `连接未通过：${testResult.error ?? '服务没有回应'}`}
                </div>
              ) : null}
            </div>
          </section>
        </div>
      </motion.aside>
    </>
  );
}
