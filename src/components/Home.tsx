import type { Directory, IndexingStatus } from '../lib/types';
import { scanErrorText } from '../utils/labels';
import { Icon } from './ui/Icon';

interface HomeProps {
  recent: string[];
  directories: Directory[];
  indexing: IndexingStatus | null;
  loaded: boolean;
  initError?: string | null;
  onRetryInit?: () => void;
  onRetryScan?: () => void;
  onConfirmResumeScanning?: () => void;
  onPick: (q: string) => void;
  onClearRecent: () => void;
  onOpenSettings: () => void;
}

/** 未输入时的“待机页”：一句提示 + 最近用过的词 + 索引概况 */
export function Home({
  recent,
  directories,
  indexing,
  loaded,
  initError,
  onRetryInit,
  onRetryScan,
  onConfirmResumeScanning,
  onPick,
  onClearRecent,
  onOpenSettings,
}: HomeProps) {
  const active = directories.filter((d) => d.enabled);
  const offlineCount = active.filter((d) => d.state === 'offline').length;
  const hasFailedFiles = (indexing?.failedFiles ?? 0) > 0;
  const files = active.reduce((sum, d) => sum + d.fileCount, 0);
  const noDirs = loaded && active.length === 0 && !initError;

  return (
    <div className="home">
      <div className="home__mark" aria-hidden="true">
        <i />
        <i />
        <i />
      </div>
      <h1 className="home__title">敲几个字，直达那根枝杈</h1>
      <div className="home__caps">
        {['中文', '英文', '拼音', '首字母'].map((c) => (
          <span key={c} className="chip chip--static">
            {c}
          </span>
        ))}
      </div>

      {recent.length > 0 && (
        <div className="home__recent">
          <div className="home__label">
            <Icon name="clock" size={13} />
            最近搜过
            <button type="button" className="linkbtn" onClick={onClearRecent}>
              清除
            </button>
          </div>
          <div className="home__chips">
            {recent.map((q) => (
              <button key={q} type="button" className="chip" onClick={() => onPick(q)}>
                {q}
              </button>
            ))}
          </div>
        </div>
      )}

      <p className="home__stat">
        {initError ? (
          <>
            初始化读取失败：{initError}{' '}
            {onRetryInit && (
              <button type="button" className="linkbtn" onClick={onRetryInit}>
                重试
              </button>
            )}
          </>
        ) : noDirs ? (
          <>
            还没有监视任何目录，
            <button type="button" className="linkbtn" onClick={onOpenSettings}>
              去添加
            </button>
          </>
        ) : loaded ? (
          <>
            已收录 <b>{files}</b> 份导图 · 来自 {active.length} 个目录
            {indexing && indexing.state !== 'idle' && '（仍在建立索引）'}
          </>
        ) : (
          '正在准备…'
        )}
      </p>

      {indexing?.pausedReason && (
        <div className="home__warn" role="status">
          <Icon name="alert" size={13} />
          <span>数据库异常恢复后屏蔽规则待确认，已暂停自动扫描</span>
          {onConfirmResumeScanning && (
            <button
              type="button"
              className="btn btn--sm btn--primary"
              onClick={onConfirmResumeScanning}
            >
              确认恢复扫描
            </button>
          )}
          <button type="button" className="linkbtn" onClick={onOpenSettings}>
            目录与屏蔽
          </button>
        </div>
      )}

      {!indexing?.pausedReason && (offlineCount > 0 || Boolean(indexing?.lastError) || hasFailedFiles) && (
        <div className="home__warn" role="status">
          <Icon name="alert" size={13} />
          <span>
            {scanErrorText(
              offlineCount > 0
                ? 'OFFLINE'
                : (indexing?.lastError ?? (hasFailedFiles ? 'PARSE_FAILED' : undefined)),
            )}
          </span>
          {onRetryScan && (
            <button type="button" className="btn btn--sm" onClick={onRetryScan}>
              重试扫描
            </button>
          )}
        </div>
      )}
    </div>
  );
}

interface NoResultProps {
  query: string;
  scoped: boolean;
  error: string | null;
  onClearScope: () => void;
}

export function NoResult({ query, scoped, error, onClearScope }: NoResultProps) {
  return (
    <div className="home home--none">
      <div className="home__mark home__mark--dim" aria-hidden="true">
        <i />
        <i />
        <i />
      </div>
      {error ? (
        <>
          <h2 className="home__title home__title--sm">搜索出错了</h2>
          <p className="home__sub">{error}</p>
        </>
      ) : (
        <>
          <h2 className="home__title home__title--sm">没找到「{query}」</h2>
          <p className="home__sub">
            换个更短的词，或试试拼音首字母（如 <code>zwjs</code>）
            {scoped && (
              <>
                ；当前限定了范围，
                <button type="button" className="linkbtn" onClick={onClearScope}>
                  看看全部
                </button>
              </>
            )}
          </p>
        </>
      )}
    </div>
  );
}
