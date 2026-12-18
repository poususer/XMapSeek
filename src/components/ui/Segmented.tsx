export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
  title?: string;
}

interface SegmentedProps<T extends string> {
  options: readonly SegmentedOption<T>[];
  value: T;
  onChange: (next: T) => void;
  label: string;
  size?: 'xs' | 'sm';
}

/** 墨×朱砂自绘分段控件，替代原生 select / radio */
export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
  size = 'sm',
}: SegmentedProps<T>) {
  return (
    <div
      className={`ui-seg ui-seg--${size}`}
      role="radiogroup"
      aria-label={label}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={opt.disabled}
            title={opt.title}
            className={`ui-seg__btn${active ? ' is-on' : ''}`}
            onClick={() => {
              if (!active && !opt.disabled) onChange(opt.value);
            }}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
