import { useEffect, useState } from 'react';
import { ipc } from '../lib/ipc';
import type { DegradedReason, Hit, PathFilter, SearchMode } from '../lib/types';
import { errorText } from '../utils/labels';

export interface SearchState {
  /** 这批结果对应的查询词 */
  forQuery: string;
  hits: Hit[];
  total: number;
  tookMs: number;
  degraded: DegradedReason | null;
  loading: boolean;
  error: string | null;
}

const EMPTY: SearchState = {
  forQuery: '',
  hits: [],
  total: 0,
  tookMs: 0,
  degraded: null,
  loading: false,
  error: null,
};

const DEBOUNCE_MS = 80;

/** 边敲边搜：防抖 + 丢弃过期响应，旧结果在新结果到达前保留，避免闪烁 */
export function useSearch(
  query: string,
  filters: PathFilter[],
  mode: SearchMode,
  revision: number,
): SearchState {
  const [state, setState] = useState<SearchState>(EMPTY);
  const filterKey = JSON.stringify(filters);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setState(EMPTY);
      return;
    }
    let alive = true;
    setState((prev) => ({ ...prev, loading: true, error: null }));
    const timer = window.setTimeout(() => {
      ipc
        .search({
          query: q,
          mode,
          limit: 40,
          ...(filters.length > 0 ? { pathFilters: filters } : {}),
        })
        .then((res) => {
          if (!alive) return;
          setState({
            forQuery: q,
            hits: res.hits,
            total: res.total,
            tookMs: res.tookMs,
            degraded:
              res.degraded && res.degraded.reason !== 'semanticOff' ? res.degraded.reason : null,
            loading: false,
            error: null,
          });
        })
        .catch((err: unknown) => {
          if (!alive) return;
          setState({ ...EMPTY, forQuery: q, error: errorText(err) });
        });
    }, DEBOUNCE_MS);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
    // filters 通过序列化后的 filterKey 参与依赖
  }, [query, mode, filterKey, revision]);

  return state;
}
