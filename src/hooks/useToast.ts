import { useCallback, useEffect, useRef, useState } from 'react';

export type ToastTone = 'ok' | 'warn' | 'error';

export interface ToastItem {
  id: number;
  tone: ToastTone;
  text: string;
}

export function useToast(duration = 2600) {
  const [toast, setToast] = useState<ToastItem | null>(null);
  const timer = useRef<number | null>(null);
  const seq = useRef(0);

  const dismiss = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    setToast(null);
  }, []);

  const show = useCallback(
    (tone: ToastTone, text: string) => {
      if (timer.current !== null) window.clearTimeout(timer.current);
      seq.current += 1;
      setToast({ id: seq.current, tone, text });
      timer.current = window.setTimeout(() => setToast(null), duration);
    },
    [duration],
  );

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  return { toast, show, dismiss };
}
