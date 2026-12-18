import { useEffect, useRef, useState } from 'react';
import { ipc } from '../lib/ipc';
import type { Hit, LocalTree } from '../lib/types';
import { errorText } from '../utils/labels';

export interface TreeState {
  tree: LocalTree | null;
  loading: boolean;
  error: string | null;
}

/** 选中命中项后加载其局部枝杈；带缓存，上下切换时秒出 */
export function useBranchTree(hit: Hit | null, revision: number): TreeState {
  const cache = useRef(new Map<string, LocalTree>());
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
    }, 60);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [key, fileId, topicId, revision]);

  return state;
}
