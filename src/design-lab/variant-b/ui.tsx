import { AnimatePresence, motion, useReducedMotion } from 'motion/react';
import type { ReactNode } from 'react';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';

export const VB_EASE: [number, number, number, number] = [0.22, 1, 0.36, 1];

export function useMotionOK(): boolean {
  const reduced = useReducedMotion();
  return !reduced;
}

function springOrInstant(ok: boolean, stiffness: number, damping: number) {
  return ok ? { type: 'spring' as const, stiffness, damping } : { duration: 0 };
}

/* ── 印章标 ─────────────────────────────────────────── */
export function Seal({ size }: { size: 'lg' | 'sm' }) {
  const px = size === 'lg' ? 30 : 19;
  return (
    <span className={`vb-seal vb-seal--${size}`} aria-hidden="true">
      <svg width={px} height={px} viewBox="0 0 32 32" fill="none">
        <path
          d="M16 16.2c0-3.3 2.6-5.8 5.9-5.8 2.9 0 5 2 5 4.8 0 4-3.6 7.5-9.2 8.9"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
        />
        <path
          d="M16 16.2c0 4.2-2.2 8.6-6.6 10.6M16 16.2c0-3.6-2.5-6.3-6-6.3-3 0-5.2 2.2-5.2 5 0 2.6 1.8 4.4 4.3 4.6"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
        />
        <circle cx="16" cy="16.2" r="2.3" fill="currentColor" />
      </svg>
    </span>
  );
}

/* ── 笔锋下划线 ─────────────────────────────────────── */
export function BrushUnderline({ active }: { active: boolean }) {
  const ok = useMotionOK();
  return (
    <svg className="vb-desk__brush" viewBox="0 0 600 10" preserveAspectRatio="none" aria-hidden="true">
      <motion.path
        d="M2 6.4C96 2.6 210 8.2 318 5.1 412 2.5 508 7.4 598 3.6"
        initial={false}
        animate={{ pathLength: active ? 1 : 0, opacity: active ? 0.55 : 0 }}
        transition={{ duration: ok ? 0.9 : 0, ease: VB_EASE }}
      />
    </svg>
  );
}

/* ── 分段控件（滑块跟随选中项） ─────────────────────── */
export interface SegOption<T extends string> {
  value: T;
  label: string;
  icon?: ReactNode;
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
}: {
  options: readonly SegOption<T>[];
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
}) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const [thumb, setThumb] = useState<{ left: number; width: number } | null>(null);
  const groupId = useId();
  const ok = useMotionOK();
  const signature = `${options.map((option) => option.value).join('|')}::${value}`;

  useLayoutEffect(() => {
    const wrap = wrapRef.current;
    if (!wrap) {
      return;
    }
    const measure = () => {
      const target = wrap.querySelector<HTMLButtonElement>(`[data-seg="${value}"]`);
      if (!target) {
        return;
      }
      setThumb({ left: target.offsetLeft, width: target.offsetWidth });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(wrap);
    return () => observer.disconnect();
  }, [signature]);

  return (
    <div className="vb-seg" role="radiogroup" aria-label={ariaLabel} ref={wrapRef}>
      {thumb ? (
        <motion.span
          className="vb-seg__thumb"
          initial={false}
          animate={{ left: thumb.left, width: thumb.width }}
          transition={springOrInstant(ok, 420, 34)}
          aria-hidden="true"
        />
      ) : null}
      {options.map((option) => (
        <button
          key={`${groupId}-${option.value}`}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          data-seg={option.value}
          data-on={option.value === value}
          className="vb-seg__btn"
          onClick={() => onChange(option.value)}
          title={option.label}
        >
          {option.icon}
          {option.label}
        </button>
      ))}
    </div>
  );
}

/* ── 开关 ───────────────────────────────────────────── */
export function Switch({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
}) {
  const ok = useMotionOK();
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      data-on={checked}
      className="vb-switch"
      onClick={() => onChange(!checked)}
    >
      <span className="vb-switch__track">
        <motion.span
          className="vb-switch__knob"
          initial={false}
          animate={{ x: checked ? 14 : 0 }}
          transition={springOrInstant(ok, 520, 32)}
        />
      </span>
      <span>{label}</span>
    </button>
  );
}

/* ── 浮层菜单（右键胶囊） ───────────────────────────── */
export interface MenuItem {
  key: string;
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
}

export function FloatingMenu({
  anchor,
  title,
  items,
  container,
  onClose,
}: {
  anchor: DOMRect | null;
  title: string;
  items: readonly MenuItem[];
  container: HTMLElement | null;
  onClose: () => void;
}) {
  const ok = useMotionOK();
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    if (!anchor) {
      setPos(null);
      return;
    }
    const host = container?.getBoundingClientRect();
    const baseLeft = host?.left ?? 0;
    const baseTop = host?.top ?? 0;
    const hostWidth = host?.width ?? window.innerWidth;
    const hostHeight = host?.height ?? window.innerHeight;
    const node = ref.current;
    const w = node?.offsetWidth ?? 180;
    const h = node?.offsetHeight ?? 96;
    const left = Math.min(Math.max(anchor.left - baseLeft, 12), hostWidth - w - 12);
    const top = Math.min(Math.max(anchor.bottom - baseTop + 6, 12), hostHeight - h - 12);
    setPos({ left, top });
  }, [anchor, container, items.length]);

  useEffect(() => {
    if (!anchor) {
      return;
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        onClose();
      }
    };
    const onPointer = (event: MouseEvent) => {
      if (ref.current && !ref.current.contains(event.target as Node)) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onPointer);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onPointer);
    };
  }, [anchor, onClose]);

  if (!anchor) {
    return null;
  }

  return (
    <AnimatePresence>
      <motion.div
        ref={ref}
        className="vb-menu"
        style={{ left: pos?.left ?? anchor.left, top: pos?.top ?? anchor.bottom }}
        initial={ok ? { opacity: 0, scale: 0.94, y: -4 } : false}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.96 }}
        transition={{ duration: 0.18, ease: VB_EASE }}
        role="menu"
        aria-label={title}
      >
        <div className="vb-menu__head">{title}</div>
        {items.map((item) => (
          <button
            key={item.key}
            type="button"
            role="menuitem"
            className="vb-menu__item"
            onClick={() => {
              item.onSelect();
              onClose();
            }}
          >
            {item.icon}
            {item.label}
          </button>
        ))}
      </motion.div>
    </AnimatePresence>
  );
}

/* ── 轻提示 ─────────────────────────────────────────── */
export function Toast({ text, tone }: { text: string | null; tone: 'ink' | 'warn' | 'good' }) {
  const ok = useMotionOK();
  return (
    <AnimatePresence>
      {text ? (
        <div className="vb-toast-wrap" key="vb-toast">
          <motion.div
            className="vb-toast"
            data-tone={tone}
            role="status"
            aria-live="polite"
            initial={ok ? { opacity: 0, y: 16, scale: 0.96 } : false}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 10, scale: 0.98 }}
            transition={{ duration: 0.28, ease: VB_EASE }}
          >
            <span className="vb-toast__mark" />
            {text}
          </motion.div>
        </div>
      ) : null}
    </AnimatePresence>
  );
}
