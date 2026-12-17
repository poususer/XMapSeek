import { useEffect, useRef, useState } from 'react';
import type { Workspace } from '../hooks/useWorkspace';
import { DIR_STATE_TEXT } from '../utils/labels';
import { lastPathSegment } from '../utils/text';
import { Icon } from './ui/Icon';
import { IconButton } from './ui/IconButton';
import { Kbd } from './ui/Kbd';
import { Switch } from './ui/Switch';

interface SettingsPopoverProps {
  ws: Workspace;
  autoHide: boolean;
  onAutoHide: (v: boolean) => void;
  onClose: () => void;
}

/** 低频设置的极简入口：目录开关、定位/收起选项、语义状态一行带过 */
export function SettingsPopover({ ws, autoHide, onAutoHide, onClose }: SettingsPopoverProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [path, setPath] = useState('');
  const [adding, setAdding] = useState(false);
  const [confirmId, setConfirmId] = useState<number | null>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const target = e.target as Element | null;
      if (ref.current && target && !ref.current.contains(target) && !target.closest('[data-settings-toggle]')) {
        onClose();
      }
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [onClose]);

  const submit = async () => {
    if (!path.trim() || adding) return;
    setAdding(true);
    const ok = await ws.addDirectory(path);
    setAdding(false);
    if (ok) setPath('');
  };

  const sem = ws.semantic;
  const semText = !sem
    ? '读取中…'
    : sem.config.provider === 'off'
      ? '未启用（仅关键词检索）'
      : sem.ready
        ? `已就绪 · 覆盖 ${sem.vectorReady}/${sem.eligible} 个节点`
        : '准备中（模型或密钥未就绪）';

  return (
    <div ref={ref} className="pop" role="dialog" aria-label="目录与选项">
      <section className="pop__sec">
        <div className="pop__h">导图目录</div>
        {ws.directories.length === 0 && <p className="pop__empty">还没有目录，在下面添加一个吧</p>}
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
                  <IconButton label="重新扫描" onClick={() => void ws.rescanDirectory(d.id)}>
                    <Icon name="refresh" size={15} />
                  </IconButton>
                  <IconButton label="移除目录" danger onClick={() => setConfirmId(d.id)}>
                    <Icon name="trash" size={15} />
                  </IconButton>
                  <Switch
                    label={`${d.enabled ? '停用' : '启用'}目录`}
                    checked={d.enabled}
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
            void submit();
          }}
        >
          <input
            className="field"
            value={path}
            onChange={(e) => setPath(e.target.value)}
            placeholder="粘贴要监视的文件夹路径"
            spellCheck={false}
            aria-label="目录路径"
          />
          <button type="submit" className="btn btn--sm" disabled={!path.trim() || adding}>
            <Icon name="plus" size={14} />
            添加
          </button>
        </form>
      </section>

      <section className="pop__sec">
        <div className="pop__h">选项</div>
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
          <span className="pop__k">语义检索</span> {semText}
        </div>
        <div>
          <span className="pop__k">全局呼出</span> <Kbd>{ws.settings?.shortcut ?? '—'}</Kbd>
        </div>
      </section>
    </div>
  );
}
