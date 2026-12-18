import type { ButtonHTMLAttributes, ReactNode } from 'react';

interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  label: string;
  active?: boolean;
  danger?: boolean;
  children: ReactNode;
}

export function IconButton({ label, active, danger, className, children, ...rest }: IconButtonProps) {
  const cls = ['ui-iconbtn', active ? 'is-active' : '', danger ? 'is-danger' : '', className ?? '']
    .filter(Boolean)
    .join(' ');
  return (
    <button type="button" aria-label={label} title={label} className={cls} {...rest}>
      {children}
    </button>
  );
}
