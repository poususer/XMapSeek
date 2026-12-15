import { useEffect, useRef, useState, type ReactNode } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { Check, ChevronDown } from 'lucide-react';
import styles from '../variant-c.module.css';
import type { ToastItem } from '../types';

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  title?: string;
  icon?: ReactNode;
}

export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  layoutGroupId,
  compact = false,
  ariaLabel,
}: {
  options: SegmentedOption<T>[];
  value: T;
  onChange: (next: T) => void;
  layoutGroupId: string;
  compact?: boolean;
  ariaLabel?: string;
}) {
  return (
    <div
      className={`${styles.segmented} ${compact ? styles.segmentedCompact : ''}`}
      role="tablist"
      aria-label={ariaLabel}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="tab"
            aria-selected={active}
            title={opt.title}
            className={`${styles.segmentedItem} ${active ? styles.segmentedItemActive : ''}`}
            onClick={() => onChange(opt.value)}
          >
            {active && (
              <motion.span
                layoutId={layoutGroupId}
                className={styles.segmentedPillBg}
                transition={{ type: 'spring', stiffness: 460, damping: 34 }}
              />
            )}
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}

export function FolioSwitch({
  checked,
  onChange,
  ariaLabel,
  disabled = false,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  ariaLabel: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      className={`${styles.switchTrack} ${checked ? styles.switchTrackOn : ''}`}
      onClick={() => onChange(!checked)}
    >
      <motion.span
        className={styles.switchThumb}
        animate={{ x: checked ? 14 : 0 }}
        transition={{ type: 'spring', stiffness: 520, damping: 32 }}
      />
    </button>
  );
}

export function FolioCheckbox({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      className={styles.checkboxRow}
      onClick={() => onChange(!checked)}
    >
      <span
        className={`${styles.checkboxBox} ${checked ? styles.checkboxBoxChecked : ''}`}
      >
        <AnimatePresence initial={false}>
          {checked && (
            <motion.span
              initial={{ scale: 0.4, opacity: 0 }}
              animate={{ scale: 1, opacity: 1 }}
              exit={{ scale: 0.4, opacity: 0 }}
              transition={{ duration: 0.14 }}
              style={{ display: 'grid', placeItems: 'center' }}
            >
              <Check size={12} strokeWidth={3} />
            </motion.span>
          )}
        </AnimatePresence>
      </span>
      <span style={{ fontSize: 12.5, lineHeight: 1.5 }}>{label}</span>
    </button>
  );
}

export interface DropdownOption<T extends string> {
  value: T;
  label: string;
}

export function FolioDropdown<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
}: {
  options: DropdownOption<T>[];
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const current = options.find((o) => o.value === value);

  return (
    <div ref={wrapRef} className={styles.dropdownWrap}>
      <button
        type="button"
        aria-label={ariaLabel}
        aria-expanded={open}
        className={styles.dropdownTrigger}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span>{current?.label ?? ''}</span>
        <motion.span
          animate={{ rotate: open ? 180 : 0 }}
          transition={{ duration: 0.18 }}
          style={{ display: 'grid', placeItems: 'center', color: 'var(--vc-ink-muted)' }}
        >
          <ChevronDown size={15} />
        </motion.span>
      </button>
      <AnimatePresence>
        {open && (
          <motion.div
            className={styles.dropdownMenu}
            initial={{ opacity: 0, y: -6, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -6, scale: 0.98 }}
            transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
          >
            {options.map((opt) => {
              const active = opt.value === value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  className={`${styles.dropdownOption} ${active ? styles.dropdownOptionActive : ''}`}
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                >
                  <span>{opt.label}</span>
                  {active && <Check size={14} />}
                </button>
              );
            })}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function ToastStack({ toasts }: { toasts: ToastItem[] }) {
  return (
    <div className={styles.toastStack} aria-live="polite">
      <AnimatePresence>
        {toasts.map((toast) => (
          <motion.div
            key={toast.id}
            layout
            className={styles.toastPill}
            initial={{ opacity: 0, y: 18, scale: 0.95 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 12, scale: 0.96 }}
            transition={{ type: 'spring', stiffness: 420, damping: 30 }}
          >
            <span
              className={
                toast.tone === 'error'
                  ? styles.toastDotError
                  : toast.tone === 'warn'
                    ? styles.toastDotWarn
                    : styles.toastDotSuccess
              }
            />
            <span>{toast.message}</span>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}
