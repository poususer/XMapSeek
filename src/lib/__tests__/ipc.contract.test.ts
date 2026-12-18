import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  IPC_EVENT_NAMES,
  clearMockEventListeners,
  emitMockEvent,
  subscribeIpcEvent,
} from '../events';
import { assertIpcMajorCompatible, isAppError } from '../ipc';
import { createMockIpc } from '../ipc.mock';
import {
  ERROR_CODES,
  IPC_COMMAND_NAMES,
  IPC_VERSION,
  type AppError,
  type AppInfo,
  type Capsule,
  type CopyBranchResult,
  type Directory,
  type Exclusion,
  type IndexingStatus,
  type LocalTree,
  type LocateResult,
  type Outline,
  type SearchRequest,
  type SearchResponse,
  type SemanticConnectionTestResult,
  type SemanticStatus,
  type Settings,
} from '../types';

function loadFixture<T>(name: string): T {
  const fullPath = resolve(process.cwd(), 'src-tauri/tests/fixtures/ipc', name);
  return JSON.parse(readFileSync(fullPath, 'utf-8')) as T;
}

describe('xms.ipc 1.0.0 contract', () => {
  it('matches contract_manifest.json for commands, events, and error codes', () => {
    const manifest = loadFixture<{
      ipcVersion: string;
      commands: string[];
      events: string[];
      errorCodes: { code: string; retryable: boolean }[];
    }>('contract_manifest.json');

    expect(IPC_VERSION).toBe(manifest.ipcVersion);
    expect(IPC_COMMAND_NAMES).toHaveLength(26);
    expect([...IPC_COMMAND_NAMES]).toEqual(manifest.commands);
    expect(IPC_EVENT_NAMES).toHaveLength(5);
    expect([...IPC_EVENT_NAMES]).toEqual(manifest.events);
    expect(ERROR_CODES).toHaveLength(24);
    expect([...ERROR_CODES]).toEqual(manifest.errorCodes.map((e) => e.code));
  });

  it('validates golden dto_samples.json structure', () => {
    const samples = loadFixture<{
      appInfo: AppInfo;
      settings: Settings;
      directory: Directory;
      capsule: Capsule;
      exclusion: Exclusion;
      searchRequest: SearchRequest;
      searchResponse: SearchResponse;
      localTree: LocalTree;
      outline: Outline;
      indexingStatus: IndexingStatus;
      copyBranchResult: CopyBranchResult;
      locateResult: LocateResult;
      semanticStatus: SemanticStatus;
      semanticConnectionTestResult: SemanticConnectionTestResult;
      appError: AppError;
    }>('dto_samples.json');

    expect(samples.appInfo.ipcVersion).toBe('1.0.0');
    expect(samples.searchResponse.hits[0]?.matchedBy).toEqual(['initials', 'fullPinyin']);
    expect(samples.locateResult.clipboard).toBe('changed');
    expect(isAppError(samples.appError)).toBe(true);
    expect(() => assertIpcMajorCompatible(samples.appInfo)).not.toThrow();
    expect(() =>
      assertIpcMajorCompatible({ appVersion: '0.2.0', ipcVersion: '2.0.0' }),
    ).toThrowError();
  });

  it('covers all 26 commands and 5 events in mock IPC', async () => {
    clearMockEventListeners();
    const client = createMockIpc();

    const receivedEvents: string[] = [];
    const unlisteners = await Promise.all([
      subscribeIpcEvent('indexing-progress', () => receivedEvents.push('indexing-progress')),
      subscribeIpcEvent('files-changed', () => receivedEvents.push('files-changed')),
      subscribeIpcEvent('semantic-progress', () => receivedEvents.push('semantic-progress')),
      subscribeIpcEvent('model-download-progress', () =>
        receivedEvents.push('model-download-progress'),
      ),
      subscribeIpcEvent('app-notification', () => receivedEvents.push('app-notification')),
    ]);

    const info = await client.getAppInfo();
    expect(info.ipcVersion).toBe(IPC_VERSION);

    const settings = await client.getSettings();
    expect(settings.shortcut).toBe('Alt+Space');
    const updatedSettings = await client.updateSettings({
      shortcut: 'Ctrl+Alt+Space',
      locateEnabled: true,
    });
    expect(updatedSettings.locateEnabled).toBe(true);

    const dirs = await client.listDirectories();
    expect(dirs.length).toBeGreaterThan(0);

    const addedDir = await client.addDirectory('D:/MyMaps', 'Extra');
    expect(addedDir.path).toBe('D:/MyMaps');
    await client.toggleDirectory(addedDir.id, false);
    await client.rescanDirectory(addedDir.id);
    await client.removeDirectory(addedDir.id);

    const capsules = await client.listDirectoryCapsules();
    expect(capsules.some((c) => c.subdir === '')).toBe(true);

    const ex = await client.addExclusion(1, 'dir', '架构设计');
    const exList = await client.listExclusions(1);
    expect(exList).toHaveLength(1);
    const hiddenRes = await client.search({ query: '思维导图', mode: 'lexical' });
    expect(hiddenRes.hits).toHaveLength(0);
    await client.removeExclusion(ex.id);

    const searchRes = await client.search({ query: 'swdt', mode: 'hybrid' });
    expect(searchRes.total).toBeGreaterThan(0);
    expect(searchRes.hits[0]?.topicId).toBe('t-swdt');
    expect(searchRes.degraded?.reason).toBe('semanticOff');

    const tree = await client.getLocalTree(101, 't-swdt', 10);
    expect(tree.focus.topicId).toBe('t-swdt');
    expect(tree.parent?.topicId).toBe('t-lex');

    const outline = await client.getOutline(101);
    expect(outline.nodes.length).toBeGreaterThan(0);

    const copied = await client.copyBranchMarkdown(101, 't-lex');
    expect(copied.nodeCount).toBe(2);

    const opened = await client.openFileAndLocate(101, 't-swdt', true);
    expect(opened.opened).toBe(true);
    expect(opened.locate).toBe('sent');
    await client.revealInFileManager(101);

    const idxStatus = await client.getIndexingStatus();
    expect(idxStatus.state).toBe('idle');

    await expect(
      client.configureSemantic({ provider: 'openai', cloudConsent: false }),
    ).rejects.toMatchObject({ code: 'CONSENT_REQUIRED' });

    await client.setApiKey('secret-value');
    const semStatus = await client.configureSemantic({
      provider: 'openai',
      model: 'text-embedding-3-small',
      cloudConsent: true,
    });
    expect(semStatus.hasApiKey).toBe(true);
    expect(semStatus.ready).toBe(true);
    const revokedStatus = await client.configureSemantic({
      provider: 'openai',
      model: 'text-embedding-3-small',
      cloudConsent: false,
    });
    expect(revokedStatus.config.cloudConsent).toBe(false);
    expect(revokedStatus.ready).toBe(false);
    await client.configureSemantic({
      provider: 'openai',
      model: 'text-embedding-3-small',
      cloudConsent: true,
    });
    const testConn = await client.testSemanticConnection();
    expect(testConn.ok).toBe(true);
    await client.clearApiKey();
    const afterClear = await client.getSemanticStatus();
    expect(afterClear.hasApiKey).toBe(false);

    await client.downloadModel('fast', 'hf-mirror');
    await client.cancelModelDownload();

    emitMockEvent('semantic-progress', { vectorReady: 1, eligible: 2 });
    emitMockEvent('app-notification', {
      level: 'info',
      code: 'OK',
      message: 'Ready',
    });

    expect(receivedEvents).toContain('files-changed');
    expect(receivedEvents).toContain('indexing-progress');
    expect(receivedEvents).toContain('model-download-progress');
    expect(receivedEvents).toContain('semantic-progress');
    expect(receivedEvents).toContain('app-notification');

    for (const unlisten of unlisteners) {
      unlisten();
    }
  });
});
