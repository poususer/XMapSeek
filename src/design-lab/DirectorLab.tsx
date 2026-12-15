/// <reference types="vite/client" />
import { useCallback, useEffect, useState, type CSSProperties, type ComponentType } from 'react';
import VariantA, { VARIANT_META as META_A } from './variant-a';
import VariantB, { VARIANT_META as META_B } from './variant-b';
import VariantC, { VARIANT_META as META_C } from './variant-c';
import './director-lab.css';

type VariantKey = 'a' | 'b' | 'c';

interface VariantEntry {
  key: VariantKey;
  badge: string;
  shortName: string;
  accent: string;
  meta: { id: string; name: string; tagline: string; model: string };
  Component: ComponentType;
}

const VARIANTS: Record<VariantKey, VariantEntry> = {
  a: {
    key: 'a',
    badge: 'A',
    shortName: '云岫',
    accent: '#d0583f',
    meta: META_A,
    Component: VariantA,
  },
  b: {
    key: 'b',
    badge: 'B',
    shortName: '墨与纸',
    accent: '#c8402b',
    meta: META_B,
    Component: VariantB,
  },
  c: {
    key: 'c',
    badge: 'C',
    shortName: '笺络',
    accent: '#cc4125',
    meta: META_C,
    Component: VariantC,
  },
};

const VARIANT_ORDER: readonly VariantKey[] = ['a', 'b', 'c'];
const DESIGN_LAB_PATH = '/__design-lab';

function isVariantKey(value: string | null): value is VariantKey {
  return value === 'a' || value === 'b' || value === 'c';
}

function readVariantFromUrl(): VariantKey {
  const value = new URLSearchParams(window.location.search).get('v')?.toLowerCase() ?? null;
  return isVariantKey(value) ? value : 'a';
}

function syncVariantUrl(key: VariantKey) {
  const url = new URL(window.location.href);
  url.pathname = DESIGN_LAB_PATH;
  url.searchParams.set('v', key);
  window.history.replaceState(
    window.history.state,
    '',
    `${url.pathname}${url.search}${url.hash}`,
  );
}

export function DirectorLab() {
  const [variant, setVariant] = useState<VariantKey>(readVariantFromUrl);
  const [collapsed, setCollapsed] = useState(false);
  const current = VARIANTS[variant];
  const ActiveVariant = current.Component;

  useEffect(() => {
    if (import.meta.env.DEV && window.location.pathname === '/') {
      syncVariantUrl(variant);
    }
  }, [variant]);

  useEffect(() => {
    const onPopState = () => setVariant(readVariantFromUrl());
    window.addEventListener('popstate', onPopState);
    return () => window.removeEventListener('popstate', onPopState);
  }, []);

  const selectVariant = useCallback((key: VariantKey) => {
    setVariant(key);
    syncVariantUrl(key);
  }, []);

  return (
    <div
      className="dl-root"
      data-dl-active={variant}
      style={{ '--dl-accent': current.accent } as CSSProperties}
    >
      <div className="dl-stage">
        <ActiveVariant />
      </div>

      {collapsed ? (
        <button
          type="button"
          className="dl-capsule"
          aria-expanded={false}
          title="展开导演台"
          data-testid="dl-expand"
          onClick={() => setCollapsed(false)}
        >
          <span className="dl-capsule-mark" aria-hidden="true" />
          <span>导演台</span>
        </button>
      ) : (
        <nav className="dl-bar" aria-label="导演台" data-testid="dl-bar">
          <div className="dl-bar-head">
            <span className="dl-eyebrow">
              <span className="dl-mark" aria-hidden="true" />
              导演台
            </span>
            <div className="dl-switch" role="group" aria-label="切换视觉方案">
              {VARIANT_ORDER.map((key) => {
                const entry = VARIANTS[key];
                const active = key === variant;
                return (
                  <button
                    key={key}
                    type="button"
                    className={`dl-switch-btn${active ? ' is-active' : ''}`}
                    aria-pressed={active}
                    data-testid={`dl-switch-${key}`}
                    onClick={() => selectVariant(key)}
                  >
                    <span className="dl-switch-badge" aria-hidden="true">
                      {entry.badge}
                    </span>
                    <span className="dl-switch-label">{entry.shortName}</span>
                    <span className="dl-switch-dot" aria-hidden="true">
                      ·
                    </span>
                    <span className="dl-switch-model">{entry.meta.model}</span>
                  </button>
                );
              })}
            </div>
            <button
              type="button"
              className="dl-collapse"
              aria-expanded={true}
              title="收起导演台"
              data-testid="dl-collapse"
              onClick={() => setCollapsed(true)}
            >
              <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
                <path
                  d="M2.5 7.4 6 3.9l3.5 3.5"
                  stroke="currentColor"
                  strokeWidth="1.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
              <span>收起</span>
            </button>
          </div>
          <div className="dl-meta" data-testid="dl-meta">
            <span className="dl-meta-name">{current.meta.name}</span>
            <span className="dl-meta-sep" aria-hidden="true" />
            <span className="dl-meta-tagline">{current.meta.tagline}</span>
          </div>
        </nav>
      )}
    </div>
  );
}

export default DirectorLab;
