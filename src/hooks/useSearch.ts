import { useEffect, useRef, useState } from 'react';
import { ipc, isAppError } from '../lib/ipc';
import type { DegradedReason, Hit, PathFilter, SearchCoverage, SearchMode } from '../lib/types';
import { errorText } from '../utils/labels';

export interface SearchState {
  /** 这批结果对应的查询词 */
  forQuery: string;
  hits: Hit[];
  total: number;
  tookMs: number;
  coverage: SearchCoverage | null;
  degraded: DegradedReason | null;
  loading: boolean;
  error: string | null;
}

const EMPTY: SearchState = {
  forQuery: '',
  hits: [],
  total: 0,
  tookMs: 0,
  coverage: null,
  degraded: null,
  loading: false,
  error: null,
};

const DEBOUNCE_MS = 40;

/** 边敲边搜：防抖 + 单调 requestId 丢弃/取消过期响应，仅在请求真正发出时切入 loading，避免连敲抖动 */
export function useSearch(
  query: string,
  filters: PathFilter[],
  mode: SearchMode,
  revision: number,
): SearchState {
  const [state, setState] = useState<SearchState>(EMPTY);
  const reqSeqRef = useRef(0);
  const filterKey = JSON.stringify(filters);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setState(EMPTY);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      if (!alive) return;
      setState((prev) => (prev.loading && prev.error === null ? prev : { ...prev, loading: true, error: null }));
      const requestId = `q-${++reqSeqRef.current}`;
      ipc
        .search({
          query: q,
          mode,
          limit: 40,
          requestId,
          ...(filters.length > 0 ? { pathFilters: filters } : {}),
        })
        .then((res) => {
          if (!alive) return;
          setState({
            forQuery: q,
            hits: res.hits,
            total: res.total,
            tookMs: res.tookMs,
            coverage: res.coverage,
            degraded:
              res.degraded && res.degraded.reason !== 'semanticOff' ? res.degraded.reason : null,
            loading: false,
            error: null,
          });
        })
        .catch((err: unknown) => {
          if (!alive) return;
          if (isAppError(err) && err.code === 'CANCELLED') {
            return;
          }
          setState({ ...EMPTY, forQuery: q, error: errorText(err) });
        });
    }, DEBOUNCE_MS);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query, mode, filterKey, revision]);

  return state;
}
