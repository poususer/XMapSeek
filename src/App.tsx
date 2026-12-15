/// <reference types="vite/client" />
import { DirectorLab } from './design-lab/DirectorLab';

function normalizePathname(pathname: string): string {
  const trimmed = pathname.replace(/\/+$/, '');
  return trimmed || '/';
}

export function App() {
  const pathname = normalizePathname(window.location.pathname);
  const isDesignLab =
    pathname === '/__design-lab' || (import.meta.env.DEV && pathname === '/');

  if (isDesignLab) {
    return <DirectorLab />;
  }

  return <main data-testid="xmapseek-shell">XMapSeek</main>;
}

export default App;
