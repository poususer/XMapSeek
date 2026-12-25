import { useEffect, useRef, useState } from 'react';
import { ipc } from '../lib/ipc';
import type { Id, Outline } from '../lib/types';
import { errorText } from '../utils/labels';
import { LruCache } from '../utils/lru';

export interface OutlineState {
  outline: Outline | null;
  loading: boolean;
  error: string | null;
}

const OUTLINE_CACHE_MAX = 16;

/** 按需加载整图只读大纲（仅在用户切换至整图大纲视图时触发），定容 LRU 缓存 */
export function useOutline(fileId: Id | null, enabled: boolean, revision: number): OutlineState {
  const cache = useRef(new LruCache<Id, Outline>(OUTLINE_CACHE_MAX));
  const epochRef = useRef(0);
  const [state, setState] = useState<OutlineState>({ outline: null, loading: false, error: null });

  useEffect(() => {
    epochRef.current += 1;
    cache.current.clear();
  }, [revision]);

  useEffect(() => {
    if (!enabled || fileId === null) {
      return;
    }
    const cached = cache.current.get(fileId);
    if (cached) {
      setState({ outline: cached, loading: false, error: null });
      return;
    }
    let alive = true;
    const reqEpoch = epochRef.current;
    setState({ outline: null, loading: true, error: null });
    ipc
      .getOutline(fileId)
      .then((outline) => {
        if (epochRef.current !== reqEpoch) return;
        cache.current.set(fileId, outline);
        if (alive) setState({ outline, loading: false, error: null });
      })
      .catch((err: unknown) => {
        if (alive && epochRef.current === reqEpoch) {
          setState({ outline: null, loading: false, error: errorText(err) });
        }
      });
    return () => {
      alive = false;
    };
  }, [fileId, enabled, revision]);

  if (!enabled || fileId === null) {
    return { outline: null, loading: false, error: null };
  }

  return state;
}
