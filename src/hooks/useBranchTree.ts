import { useEffect, useRef, useState } from 'react';
import { ipc } from '../lib/ipc';
import type { Hit, LocalTree } from '../lib/types';
import { errorText } from '../utils/labels';
import { LruCache } from '../utils/lru';

export interface TreeState {
  tree: LocalTree | null;
  loading: boolean;
  error: string | null;
}

const BRANCH_CACHE_MAX = 64;
const COALESCE_MS = 16;

/** 选中命中项后加载其局部枝杈；定容 LRU 缓存，上下切换秒出且长跑零泄漏 */
export function useBranchTree(hit: Hit | null, revision: number): TreeState {
  const cache = useRef(new LruCache<string, LocalTree>(BRANCH_CACHE_MAX));
  const epochRef = useRef(0);
  const [state, setState] = useState<TreeState>({ tree: null, loading: false, error: null });

  useEffect(() => {
    epochRef.current += 1;
    cache.current.clear();
  }, [revision]);

  const key = hit ? `${hit.fileId}:${hit.topicId}` : null;
  const fileId = hit?.fileId;
  const topicId = hit?.topicId;

  useEffect(() => {
    if (key === null || fileId === undefined || topicId === undefined) {
      setState({ tree: null, loading: false, error: null });
      return;
    }
    const cached = cache.current.get(key);
    if (cached) {
      setState({ tree: cached, loading: false, error: null });
      return;
    }
    let alive = true;
    const reqEpoch = epochRef.current;
    setState({ tree: null, loading: true, error: null });
    const timer = window.setTimeout(() => {
      ipc
        .getLocalTree(fileId, topicId, 6)
        .then((tree) => {
          if (epochRef.current !== reqEpoch) return;
          cache.current.set(key, tree);
          if (alive) setState({ tree, loading: false, error: null });
        })
        .catch((err: unknown) => {
          if (alive && epochRef.current === reqEpoch) {
            setState({ tree: null, loading: false, error: errorText(err) });
          }
        });
    }, COALESCE_MS);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [key, fileId, topicId, revision]);

  return state;
}
