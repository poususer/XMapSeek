import type { DegradedReason, Hit } from '../lib/types';
import { DEGRADED_TEXT } from '../utils/labels';
import { isMac } from '../utils/text';
import { Icon } from './ui/Icon';
import { Kbd } from './ui/Kbd';

export type BusyAction = 'open' | 'copy' | 'reveal' | 'text-copy';

interface ActionBarProps {
  hit: Hit | null;
  total: number;
  tookMs: number;
  degraded: DegradedReason | null;
  busy: BusyAction | null;
  locateOn: boolean;
  onOpen: () => void;
  onCopy: () => void;
}

export function ActionBar({
  hit,
  total,
  tookMs,
  degraded,
  busy,
  locateOn,
  onOpen,
  onCopy,
}: ActionBarProps) {
  const mod = isMac() ? '⌘' : 'Ctrl';
  const note = degraded ? DEGRADED_TEXT[degraded] : null;
  return (
    <footer className="actions">
      <div className="actions__info">
        {note ? (
          <span className="actions__warn">
            <Icon name="alert" size={13} />
            {note}
          </span>
        ) : hit ? (
          <span>
            共 {total} 处命中 · {tookMs} 毫秒
          </span>
        ) : (
          <span className="actions__hint">
            <Kbd>↑</Kbd>
            <Kbd>↓</Kbd> 选择
            <i />
            <Kbd>Esc</Kbd> 清空搜索
          </span>
        )}
      </div>
      <div className="actions__btns">
        <button
          type="button"
          className="btn"
          disabled={!hit || busy !== null}
          onClick={onCopy}
          title="复制整条分支（Markdown）"
        >
          <Icon name="copy" size={15} />
          {busy === 'copy' ? '复制中…' : '复制分支'}
          <Kbd>{mod}+↵</Kbd>
        </button>
        <button
          type="button"
          className="btn btn--primary"
          disabled={!hit || busy !== null}
          onClick={onOpen}
          title={locateOn ? '用 XMind 打开并定位到该枝杈' : '用 XMind 打开这份导图'}
        >
          <Icon name="open" size={15} />
          {busy === 'open' ? '打开中…' : locateOn ? '打开并定位' : '在 XMind 打开'}
          <Kbd>↵</Kbd>
        </button>
      </div>
    </footer>
  );
}
