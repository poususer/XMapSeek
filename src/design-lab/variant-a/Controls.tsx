import { useId, type ComponentProps, type ReactNode } from 'react';
import { motion } from 'motion/react';

export const spring = { type: 'spring', stiffness: 340, damping: 31 } as const;
export const reveal = {
  initial: { opacity: 0, y: 7 }, animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -5, transition: { duration: 0.14 } }, transition: spring,
};

export function Button({ className = '', type = 'button', ...props }: ComponentProps<'button'>) {
  return <button type={type} className={`btn ${className}`} {...props} />;
}

export function IconButton({ title, className = '', ...props }: ComponentProps<'button'> & { title: string }) {
  return <Button title={title} aria-label={title} className={`icon ${className}`} {...props} />;
}

export function Segments<Value extends string>({ label, options, value, onChange }: {
  label: string;
  options: readonly (readonly [Value, string, ReactNode?])[];
  value: Value;
  onChange: (value: Value) => void;
}) {
  const id = useId();
  return <div className="segments" role="group" aria-label={label}>
    {options.map(([key, title, content]) =>
      <Button key={key} aria-label={title} title={title} aria-pressed={value === key} onClick={() => onChange(key)}>
        {value === key && <motion.span className="slider" layoutId={id} transition={spring} />}
        <span>{content ?? title}</span>
      </Button>)}
  </div>;
}

export function Switch({ active, label, onToggle }: {
  active: boolean; label: string; onToggle: () => void;
}) {
  return <Button role="switch" aria-checked={active} aria-label={label} className="toggle" onClick={onToggle}>
    <motion.span animate={{ x: active ? 15 : 0 }} transition={spring} />
  </Button>;
}
