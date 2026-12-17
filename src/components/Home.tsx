import type { Directory, IndexingStatus } from '../lib/types';
import { Icon } from './ui/Icon';

interface HomeProps {
  recent: string[];
  directories: Directory[];
  indexing: IndexingStatus | null;
  loaded: boolean;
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
  onPick,
  onClearRecent,
  onOpenSettings,
}: HomeProps) {
  const active = directories.filter((d) => d.enabled);
  const files = active.reduce((sum, d) => sum + d.fileCount, 0);
  const noDirs = loaded && active.length === 0;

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
        {noDirs ? (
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
