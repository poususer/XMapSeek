import type { ReactNode, SVGProps } from 'react';

export type IconName =
  | 'search'
  | 'gear'
  | 'copy'
  | 'open'
  | 'file'
  | 'folder'
  | 'refresh'
  | 'trash'
  | 'close'
  | 'check'
  | 'alert'
  | 'branch'
  | 'plus'
  | 'clock'
  | 'outline'
  | 'shield'
  | 'undo'
  | 'download'
  | 'plug'
  | 'key'
  | 'filter';

const PATHS: Record<IconName, ReactNode> = {
  search: (
    <>
      <circle cx="11" cy="11" r="6.5" />
      <path d="m16 16 4.5 4.5" />
    </>
  ),
  gear: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 3.5v2.2M12 18.3v2.2M3.5 12h2.2M18.3 12h2.2M6 6l1.6 1.6M16.4 16.4 18 18M6 18l1.6-1.6M16.4 7.6 18 6" />
    </>
  ),
  copy: (
    <>
      <rect x="8.5" y="8.5" width="11" height="11" rx="2.5" />
      <path d="M15.5 8.5V6.5a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2" />
    </>
  ),
  open: (
    <>
      <path d="M14 4.5h5.5V10" />
      <path d="m19.5 4.5-8 8" />
      <path d="M17 14.5V17a2.5 2.5 0 0 1-2.5 2.5H7A2.5 2.5 0 0 1 4.5 17V9.5A2.5 2.5 0 0 1 7 7h2.5" />
    </>
  ),
  file: (
    <>
      <path d="M7 3.5h6.5L18.5 8.5v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-13a2 2 0 0 1 2-2Z" />
      <path d="M13.5 3.5v5h5" />
    </>
  ),
  folder: <path d="M4 7.5a2 2 0 0 1 2-2h3.6l2 2H18a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z" />,
  refresh: (
    <>
      <path d="M19.5 12a7.5 7.5 0 1 1-2.3-5.4" />
      <path d="M19.5 4.5v4h-4" />
    </>
  ),
  trash: (
    <>
      <path d="M5 7h14M10 7V5h4v2M7 7l.8 11.2a1.5 1.5 0 0 0 1.5 1.3h5.4a1.5 1.5 0 0 0 1.5-1.3L17 7" />
    </>
  ),
  close: <path d="m6.5 6.5 11 11m0-11-11 11" />,
  check: <path d="m5.5 12.5 4.2 4.2 8.8-9.4" />,
  alert: (
    <>
      <path d="M12 4.5 20.5 19h-17Z" />
      <path d="M12 10v4M12 16.6v.1" />
    </>
  ),
  branch: (
    <>
      <circle cx="6.5" cy="6.5" r="2" />
      <circle cx="6.5" cy="17.5" r="2" />
      <circle cx="17.5" cy="12" r="2" />
      <path d="M6.5 8.5v7M8.5 6.5h3a4 4 0 0 1 4 4v.5M8.5 17.5h3a4 4 0 0 0 4-4v-.5" />
    </>
  ),
  plus: <path d="M12 5.5v13M5.5 12h13" />,
  clock: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  outline: (
    <>
      <path d="M5 6.5h14M9 12h10M9 17.5h10" />
      <circle cx="5.5" cy="12" r="1" fill="currentColor" stroke="none" />
      <circle cx="5.5" cy="17.5" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  shield: (
    <>
      <path d="M12 3.8 18.5 6.4v5.2c0 4.3-2.8 7.5-6.5 8.6-3.7-1.1-6.5-4.3-6.5-8.6V6.4L12 3.8Z" />
      <path d="M9.5 12h5" />
    </>
  ),
  undo: (
    <>
      <path d="M8 8H4.5v3.5" />
      <path d="M5 8a7.5 7.5 0 1 1-1 7.2" />
    </>
  ),
  download: (
    <>
      <path d="M12 4.5v10.5M8 11.5l4 4 4-4M5.5 19h13" />
    </>
  ),
  plug: (
    <>
      <path d="M9 5v4M15 5v4M7.5 9h9v2.5a4.5 4.5 0 0 1-9 0V9ZM12 16v3.5" />
    </>
  ),
  key: (
    <>
      <circle cx="8.5" cy="12" r="3.5" />
      <path d="M12 12h7.5M16.5 12v2.8M19 12v2" />
    </>
  ),
  filter: <path d="M4.5 6h15l-5.8 6.8v4.7l-3.4 1.5v-6.2Z" />,
};

interface IconProps extends Omit<SVGProps<SVGSVGElement>, 'name'> {
  name: IconName;
  size?: number;
}

export function Icon({ name, size = 18, ...rest }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...rest}
    >
      {PATHS[name]}
    </svg>
  );
}
