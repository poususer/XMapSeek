import { useEffect, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { Download, Eye, FolderOpen, Plus, RefreshCw, Trash2, X } from 'lucide-react';
import type { ModelDownloadSource, ModelTier, SemanticConfig, SemanticStatus } from '../../lib/types';
import { Button, IconButton, Segments, Switch, reveal, spring } from './Controls';
import { client, directoryName, type Library, type Actions } from './library';

export type Section = 'library' | 'semantic';
type Props = Actions & { library: Library };

function Directories({ library, perform, notify }: Props) {
  const [path, setPath] = useState('');
  const [name, setName] = useState('');
  const [removing, setRemoving] = useState<number>();
  const { directories, exclusions, indexing, refresh } = library;

  return <>
    {indexing && <div className="box progress">
      <strong>{{ idle: '索引就绪', scanning: '正在扫描', indexing: '正在建立索引' }[indexing.state]}</strong>
      <span>{indexing.current} / {indexing.total} 个文件</span>
      <div className="track"><motion.div animate={{ scaleX: indexing.total ? indexing.current / indexing.total : 0 }} /></div>
      {indexing.currentFile && <p>{indexing.currentFile}</p>}
      <small>{indexing.failedFiles} 个失败 · {indexing.embedPending} 个节点等待语义处理</small>
    </div>}
    <h3>搜索目录</h3>
    {directories.map(directory => <motion.div layout="position" className="box" key={directory.id}>
      <div className="line"><FolderOpen /><strong>{directoryName(directory)}</strong>
        <Switch label={`启用${directoryName(directory)}`} active={directory.enabled}
          onToggle={() => perform(async () => {
            await client.toggleDirectory(directory.id, !directory.enabled);
            await refresh();
          })} /></div>
      <p>{directory.path}</p>
      <div className="line">
        <small>{directory.enabled ? { scanning: '扫描中', watching: '自动同步', offline: '离线' }[directory.state] : '已屏蔽'}
          {' · '}{directory.fileCount} 份导图</small>
        <IconButton title="重新扫描" disabled={!directory.enabled} onClick={() => perform(async () => {
          await client.rescanDirectory(directory.id);
          await refresh();
          notify('已请求重新扫描');
        })}><RefreshCw /></IconButton>
        <IconButton title="移除目录" onClick={() => setRemoving(directory.id)}><Trash2 /></IconButton>
      </div>
      <AnimatePresence>
        {removing === directory.id && <motion.div {...reveal} className="line confirm">
          <span>移出索引？原文件会保留。</span>
          <Button onClick={() => setRemoving(undefined)}>取消</Button>
          <Button onClick={() => perform(async () => {
            await client.removeDirectory(directory.id);
            setRemoving(undefined);
            await refresh();
          })}>移除</Button>
        </motion.div>}
      </AnimatePresence>
      {exclusions.filter(item => item.dirId === directory.id).map(item =>
        <div className="line exclusion" key={item.id}><small>已屏蔽 · {item.relPath}</small>
          <Button onClick={() => perform(async () => {
            await client.removeExclusion(item.id);
            await refresh();
          })}><Eye />恢复</Button>
        </div>)}
    </motion.div>)}
    <form className="box fields" onSubmit={event => {
      event.preventDefault();
      void perform(async () => {
        await client.addDirectory(path.trim(), name.trim() || null);
        setPath(''); setName('');
        await refresh();
        notify('目录已收录');
      });
    }}>
      <label>本地目录<input value={path} placeholder="粘贴文件夹完整路径" onChange={event => setPath(event.target.value)} /></label>
      <label>显示名称<input value={name} placeholder="选填" onChange={event => setName(event.target.value)} /></label>
      <Button className="solid" type="submit" disabled={!path.trim()}><Plus />添加目录</Button>
    </form>
  </>;
}

function Semantic({ status, library, perform, notify }: Props & { status: SemanticStatus }) {
  const [draft, setDraft] = useState<SemanticConfig>(status.config);
  const [secret, setSecret] = useState('');
  const [source, setSource] = useState<ModelDownloadSource>('auto');
  const [saving, setSaving] = useState(false);
  const { download, setDownload, refresh } = library;
  const provider = draft.provider;
  const tier = draft.onnxTier ?? 'fast';
  const inProgress = download && (download.state === 'downloading' || download.state === 'verifying');
  const external = provider === 'ollama' || provider === 'openai';
  const cloud = provider === 'openai';
  const valid = !external || (!!draft.baseUrl?.trim() && !!draft.model?.trim() &&
    (!cloud || (draft.cloudConsent && (status.hasApiKey || !!secret.trim()))));

  function change(next: SemanticConfig['provider']) {
    if (next === provider) return;
    setSecret('');
    setDraft(next === status.config.provider ? status.config : { provider: next });
  }

  async function save(test: boolean) {
    setSaving(true);
    try {
      if (cloud && secret.trim()) {
        await client.setApiKey(secret.trim());
        setSecret('');
      }
      await client.configureSemantic(provider === 'onnx' ? { provider, onnxTier: tier } : draft);
      await refresh();
      if (!test) notify('语义设置已保存');
      else {
        const result = await client.testSemanticConnection();
        notify(result.ok ? '连接成功' + (result.latencyMs != null ? ` · ${result.latencyMs} 毫秒` : '') :
          '连接失败，请检查服务、模型和访问权限');
      }
    } finally {
      setSaving(false);
    }
  }

  async function install(choice: ModelTier) {
    await client.downloadModel(choice, source);
    await refresh();
  }

  return <>
    <div className="box progress">
      <strong>{status.config.provider === 'off' ? '语义搜索已关闭' : status.ready ? '语义服务就绪' : '语义服务未就绪'}</strong>
      <span>{status.vectorReady} / {status.eligible} 个节点</span>
      <div className="track"><motion.div animate={{ scaleX: status.eligible ? status.vectorReady / status.eligible : 0 }} /></div>
      {status.lastError && <p>服务遇到问题，请检查配置后重试</p>}
    </div>
    <h3>语义服务</h3>
    <Segments label="语义服务" value={provider} onChange={change}
      options={[[ 'off', '关闭' ], [ 'onnx', '本地 ONNX' ], [ 'ollama', 'Ollama' ], [ 'openai', 'OpenAI' ]]} />
    <AnimatePresence mode="wait">
      <motion.div {...reveal} key={provider} className="fields">
        {provider === 'off' && <p>仅在本机按文字、拼音、标签和备注搜索。</p>}
        {provider === 'onnx' && <>
          {status.packages.map(pkg => {
            const active = inProgress && download.tier === pkg.tier;
            const progress = active && download.total ? Math.round(download.downloaded * 100 / download.total) : 0;
            return <div className="box line" key={pkg.tier}>
              <Button className="tier" aria-pressed={tier === pkg.tier}
                onClick={() => setDraft({ provider, onnxTier: pkg.tier })}>
                <span /><strong>{pkg.tier === 'fast' ? '轻量' : '精准'}</strong>
                <small>{Math.round(pkg.total / 1e6)} MB · {active ? download.state === 'verifying' ? '校验中' : progress + '%' :
                  { missing: '未下载', installed: '已安装', partial: '未完成', invalid: '需重装' }[pkg.state]}</small>
              </Button>
              {active ? <Button onClick={() => perform(async () => {
                await client.cancelModelDownload(); setDownload(undefined); await refresh();
              })}>取消</Button> : pkg.state !== 'installed' &&
                <Button disabled={!!inProgress} onClick={() => perform(() => install(pkg.tier))}><Download />下载</Button>}
            </div>;
          })}
          <small>下载来源</small>
          <Segments label="下载来源" value={source} onChange={setSource}
            options={[[ 'auto', '自动' ], [ 'huggingface', 'Hugging Face' ], [ 'hf-mirror', '镜像' ], [ 'modelscope', '魔搭' ]]} />
        </>}
        {external && <>
          <label>服务地址<input value={draft.baseUrl ?? ''} placeholder={cloud ? '兼容 OpenAI 的服务地址' : '本机 Ollama 服务地址'}
            onChange={event => setDraft({ ...draft, baseUrl: event.target.value, ...(cloud ? { cloudConsent: false } : {}) })} /></label>
          <label>向量模型<input value={draft.model ?? ''} placeholder="输入模型名称"
            onChange={event => setDraft({ ...draft, model: event.target.value })} /></label>
          {cloud && <>
            <label>访问密钥<input type="password" autoComplete="new-password" value={secret}
              placeholder={status.hasApiKey ? '已保存，留空沿用' : '输入访问密钥'} onChange={event => setSecret(event.target.value)} /></label>
            {status.hasApiKey && <Button onClick={() => perform(async () => {
              await client.clearApiKey(); setSecret(''); await refresh(); notify('已清除密钥');
            })}>清除已保存的密钥</Button>}
            <div className="line"><span>同意向该服务发送导图文本和搜索词</span>
              <Switch active={!!draft.cloudConsent} label="同意发送到云端"
                onToggle={() => setDraft({ ...draft, cloudConsent: !draft.cloudConsent })} /></div>
          </>}
        </>}
      </motion.div>
    </AnimatePresence>
    <div className="line">
      {external && <Button className="soft" disabled={saving || !valid} onClick={() => perform(() => save(true))}>保存并测试连接</Button>}
      <Button className="solid" disabled={saving || !valid} onClick={() => perform(() => save(false))}>保存设置</Button>
    </div>
  </>;
}

export function SettingsPanel({ initial, close, ...props }: Props & { initial: Section; close: () => void }) {
  const [section, setSection] = useState(initial);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    const previous = document.activeElement;
    panel.current?.focus();
    return () => { if (previous instanceof HTMLElement) previous.focus(); };
  }, []);

  return <motion.div className="overlay" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}
    onClick={event => { if (event.target === event.currentTarget) close(); }}>
    <motion.aside role="dialog" aria-modal="true" aria-label="设置" tabIndex={-1} ref={panel}
      initial={{ x: '100%' }} animate={{ x: 0 }} exit={{ x: '100%' }} transition={spring}
      onKeyDown={event => {
        if (event.key === 'Escape') close();
        if (event.key !== 'Tab') return;
        const controls = event.currentTarget.querySelectorAll<HTMLElement>('button:enabled,input:enabled');
        const first = controls[0];
        const last = controls[controls.length - 1];
        if (event.shiftKey && (document.activeElement === first || document.activeElement === panel.current)) {
          event.preventDefault(); last?.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault(); first?.focus();
        }
      }}>
      <div className="pane-head"><h2>设置</h2><IconButton title="关闭设置" onClick={close}><X /></IconButton></div>
      <Segments label="设置分类" value={section} onChange={setSection}
        options={[[ 'library', '目录与索引' ], [ 'semantic', '语义搜索' ]]} />
      <div className="settings-body">
        <AnimatePresence mode="wait">
          <motion.div {...reveal} key={section}>
            {section === 'library' ? <Directories {...props} /> : props.library.semantic ?
              <Semantic {...props} status={props.library.semantic} /> :
              <Button className="soft" onClick={props.library.refresh}>重新读取配置</Button>}
          </motion.div>
        </AnimatePresence>
      </div>
    </motion.aside>
  </motion.div>;
}
