import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { IPC_EVENT_NAMES } from '../../lib/events';
import { IPC_COMMAND_NAMES } from '../../lib/types';
import {
  describeLocate,
  errorText,
  formatBytes,
  humanizeStatusMessage,
  notificationText,
} from '../labels';

function collectSourceFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (entry === '__tests__' || entry === 'lib') continue;
    const st = statSync(full);
    if (st.isDirectory()) out.push(...collectSourceFiles(full));
    else if (full.endsWith('.ts') || full.endsWith('.tsx')) out.push(full);
  }
  return out;
}

describe('labels & error mapping', () => {
  it('maps AppError and field hints to sanitized Chinese', () => {
    expect(
      errorText({ code: 'INVALID_ARGUMENT', message: 'raw internal', retryable: false, field: 'shortcut' }),
    ).toContain('快捷键格式无效');
    expect(errorText({ code: 'HOTKEY_CONFLICT', message: 'conflict', retryable: false })).toContain(
      '占用',
    );
    expect(errorText(new Error('raw stack'))).toBe('出了点小问题，请重试');
  });

  it('sanitizes remote/backend status messages and notifications', () => {
    expect(humanizeStatusMessage('API key cleared')).toBe('未配置 API 密钥');
    expect(humanizeStatusMessage('ONNX model package is not installed')).toBe('模型包尚未下载安装');
    expect(humanizeStatusMessage('{"raw":"json"}')).toBe('服务暂不可用，请检查配置后重试');
    expect(notificationText('OK')).toBe('操作已完成');
    expect(notificationText('DISK_FULL')).toBe('磁盘空间不足');
  });

  it('formats byte sizes and locate results cleanly', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1024 * 1024 * 24)).toBe('24.0 MB');
    expect(describeLocate({ opened: true, locate: 'sent', clipboard: 'restored' })).toEqual({
      tone: 'ok',
      text: '已在 XMind 中打开，并定位到该枝杈',
    });
  });

  it('wires all 25 IPC methods and 5 events into UI/hooks (no dead IPC)', () => {
    const srcRoot = resolve(process.cwd(), 'src');
    const uiCode = collectSourceFiles(srcRoot)
      .map((p) => readFileSync(p, 'utf-8'))
      .join('\n');

    const snakeToCamel = (s: string) => s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());

    for (const cmd of IPC_COMMAND_NAMES) {
      const method = snakeToCamel(cmd);
      const called = new RegExp(`\\bipc\\s*\\.\\s*${method}\\b`).test(uiCode);
      expect(called, `IPC method ipc.${method} not called in UI/hooks`).toBe(true);
    }

    for (const ev of IPC_EVENT_NAMES) {
      expect(uiCode.includes(`'${ev}'`), `IPC event '${ev}' not subscribed in UI/hooks`).toBe(true);
    }
  });
});
