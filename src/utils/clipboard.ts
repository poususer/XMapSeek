import type { Hit } from '../lib/types';
import { displayFileName } from './text';

export interface ClipboardTextWriter {
  writeText(text: string): Promise<void>;
}

/** 拼接目录根路径与相对路径为本地规范路径 */
export function joinLocalPath(dirPath: string, relPath: string): string {
  const isWindows = /^(?:[A-Za-z]:|\\\\)/.test(dirPath) || dirPath.includes('\\');
  const sep = isWindows ? '\\' : '/';
  const rawBase = dirPath.replace(/[\\/]+$/, '');
  const base = isWindows ? rawBase.replace(/\//g, '\\') : rawBase;
  const rel = relPath.replace(/^[\\/]+/, '').replace(/[\\/]+/g, sep);
  if (!base) return rel;
  if (!rel) return base;
  return `${base}${sep}${rel}`;
}

/** 格式化节点面包屑路径（文件名 › 画布/祖先 › 节点） */
export function formatBreadcrumbPath(hit: Pick<Hit, 'fileName' | 'title' | 'breadcrumb'>): string {
  const fileLabel = displayFileName(hit.fileName);
  const trail = hit.breadcrumb.length > 0 ? hit.breadcrumb : [hit.title];
  return [fileLabel, ...trail].filter(Boolean).join(' › ');
}

/** 写入纯文本到剪贴板，失败时返回 false 由调用方给出中文降级提示 */
export async function copyPlainText(
  text: string,
  writer?: ClipboardTextWriter,
): Promise<boolean> {
  if (writer) {
    try {
      await writer.writeText(text);
      return true;
    } catch {
      return false;
    }
  }

  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      /* 尝试 execCommand 兜底，仍失败则返回 false */
    }
  }

  if (typeof document !== 'undefined' && typeof document.execCommand === 'function') {
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.left = '-9999px';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      const copied = document.execCommand('copy');
      document.body.removeChild(ta);
      return Boolean(copied);
    } catch {
      return false;
    }
  }

  return false;
}
