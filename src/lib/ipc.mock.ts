import { emitMockEvent } from './events';
import {
  IPC_VERSION,
  type AppError,
  type AppInfo,
  type Capsule,
  type CopyBranchResult,
  type Crumb,
  type Directory,
  type Exclusion,
  type ExclusionKind,
  type FileGroup,
  type Hit,
  type Id,
  type IndexingStatus,
  type IpcClient,
  type LocalTree,
  type LocateResult,
  type MatchBy,
  type ModelDownloadSource,
  type ModelPackageStatus,
  type ModelTier,
  type Outline,
  type OutlineNode,
  type SearchRequest,
  type SearchResponse,
  type SemanticConfig,
  type SemanticConnectionTestResult,
  type SemanticStatus,
  type Settings,
  type TopicKind,
  type TreeNode,
} from './types';

interface MockTopicRecord {
  topicId: string;
  parentTopicId: string | null;
  sheetId: string;
  sheetTitle: string;
  sheetOrdinal: number;
  kind: TopicKind;
  title: string;
  notes: string;
  labels: string[];
  depth: number;
  ordinal: number;
  pinyinFull: string;
  pinyinInit: string;
}

interface MockFileRecord {
  id: Id;
  dirId: Id;
  subdir: string;
  fileName: string;
  relPath: string;
  fileStale: boolean;
  fileRev: number;
  sheets: { sheetId: string; title: string }[];
  topics: MockTopicRecord[];
}

function makeError(
  code: AppError['code'],
  message: string,
  retryable = false,
  field?: string,
): AppError {
  return field !== undefined ? { code, message, retryable, field } : { code, message, retryable };
}

function normalizePath(p: string): string {
  return p.trim().replace(/\\/g, '/').replace(/\/+$/, '');
}

function isSegmentPrefix(prefix: string, target: string): boolean {
  if (prefix === target) {
    return true;
  }
  return target.startsWith(`${prefix}/`);
}

function createSeedData(): {
  directories: Directory[];
  exclusions: Exclusion[];
  files: MockFileRecord[];
} {
  const directories: Directory[] = [
    {
      id: 1,
      path: 'C:/Users/Demo/Documents/MindMaps',
      alias: '工作导图',
      enabled: true,
      state: 'watching',
      fileCount: 2,
    },
  ];

  const files: MockFileRecord[] = [
    {
      id: 101,
      dirId: 1,
      subdir: '架构设计',
      fileName: 'XMapSeek架构.xmind',
      relPath: '架构设计/XMapSeek架构.xmind',
      fileStale: false,
      fileRev: 1,
      sheets: [{ sheetId: 'sheet-1', title: '系统总览' }],
      topics: [
        {
          topicId: 'root-1',
          parentTopicId: null,
          sheetId: 'sheet-1',
          sheetTitle: '系统总览',
          sheetOrdinal: 0,
          kind: 'root',
          title: 'XMapSeek 桌面检索',
          notes: '本地优先的思维导图检索工具',
          labels: ['核心', 'v1'],
          depth: 0,
          ordinal: 0,
          pinyinFull: 'xmapseekzhuomianjiansuo',
          pinyinInit: 'xmszmjs',
        },
        {
          topicId: 't-lex',
          parentTopicId: 'root-1',
          sheetId: 'sheet-1',
          sheetTitle: '系统总览',
          sheetOrdinal: 0,
          kind: 'attached',
          title: '中文检索与拼音索引',
          notes: '支持单字、双字与首字母检索',
          labels: ['FTS5', 'Rust'],
          depth: 1,
          ordinal: 0,
          pinyinFull: 'zhongwenjiansuoyupinyinsuoyin',
          pinyinInit: 'zwjsypysy',
        },
        {
          topicId: 't-swdt',
          parentTopicId: 't-lex',
          sheetId: 'sheet-1',
          sheetTitle: '系统总览',
          sheetOrdinal: 0,
          kind: 'attached',
          title: '思维导图节点展平',
          notes: '包含 FastAPI 接口梳理与重庆节点示例',
          labels: ['parser'],
          depth: 2,
          ordinal: 0,
          pinyinFull: 'siweidaotujiedianzhanping',
          pinyinInit: 'swdtjdzp',
        },
        {
          topicId: 't-sem',
          parentTopicId: 'root-1',
          sheetId: 'sheet-1',
          sheetTitle: '系统总览',
          sheetOrdinal: 0,
          kind: 'attached',
          title: '语义向量召回',
          notes: '支持 ONNX 本地推理、Ollama 与 OpenAI 兼容接口',
          labels: ['ONNX'],
          depth: 1,
          ordinal: 1,
          pinyinFull: 'yuyixiangliangzhaohui',
          pinyinInit: 'yyxlzh',
        },
      ],
    },
    {
      id: 102,
      dirId: 1,
      subdir: '',
      fileName: '读书笔记.xmind',
      relPath: '读书笔记.xmind',
      fileStale: false,
      fileRev: 1,
      sheets: [{ sheetId: 'sheet-2', title: '阅读清单' }],
      topics: [
        {
          topicId: 'book-root',
          parentTopicId: null,
          sheetId: 'sheet-2',
          sheetTitle: '阅读清单',
          sheetOrdinal: 0,
          kind: 'root',
          title: '数据密集型应用系统设计',
          notes: '存储引擎与索引结构笔记',
          labels: ['DDIA'],
          depth: 0,
          ordinal: 0,
          pinyinFull: 'shujumijixingyingyongxitongsheji',
          pinyinInit: 'sjmjxyyxtsj',
        },
      ],
    },
  ];

  return { directories, exclusions: [], files };
}

export function createMockIpc(): IpcClient {
  const seed = createSeedData();
  let directories = seed.directories;
  let exclusions = seed.exclusions;
  const files = seed.files;
  let nextDirId = 2;
  let nextExclusionId = 1;
  let settings: Settings = { shortcut: 'Alt+Space', locateEnabled: false };
  let semanticConfig: SemanticConfig = { provider: 'off' };
  let hasApiKey = false;
  let downloadCancelled = false;
  const packages: ModelPackageStatus[] = [
    { tier: 'fast', state: 'missing', bytes: 0, total: 95_000_000 },
    { tier: 'precise', state: 'missing', bytes: 0, total: 420_000_000 },
  ];

  function isFileExcluded(file: MockFileRecord): boolean {
    const dir = directories.find((d) => d.id === file.dirId);
    if (!dir || !dir.enabled) {
      return true;
    }
    const relKey = file.relPath.toLowerCase();
    return exclusions.some((ex) => {
      if (ex.dirId !== file.dirId) {
        return false;
      }
      const exKey = ex.relPath.toLowerCase();
      if (ex.kind === 'file') {
        return relKey === exKey;
      }
      return isSegmentPrefix(exKey, relKey);
    });
  }

  function requireVisibleFile(fileId: Id): MockFileRecord {
    const file = files.find((f) => f.id === fileId);
    if (!file || isFileExcluded(file)) {
      throw makeError('NOT_FOUND', 'File not found or excluded');
    }
    return file;
  }

  function findUtf16Ranges(text: string, queryLower: string): [number, number][] {
    const lower = text.toLowerCase();
    const ranges: [number, number][] = [];
    let idx = lower.indexOf(queryLower);
    while (idx !== -1) {
      ranges.push([idx, idx + queryLower.length]);
      idx = lower.indexOf(queryLower, idx + queryLower.length);
    }
    return ranges;
  }

  function buildBreadcrumb(file: MockFileRecord, topic: MockTopicRecord): string[] {
    const byId = new Map(file.topics.map((t) => [t.topicId, t]));
    const chain: string[] = [];
    let cursor: MockTopicRecord | undefined = topic;
    while (cursor) {
      chain.unshift(cursor.title);
      cursor = cursor.parentTopicId ? byId.get(cursor.parentTopicId) : undefined;
    }
    return [topic.sheetTitle, ...chain];
  }

  function toTreeNode(file: MockFileRecord, topic: MockTopicRecord): TreeNode {
    const hasChildren = file.topics.some((t) => t.parentTopicId === topic.topicId);
    return {
      topicId: topic.topicId,
      parentTopicId: topic.parentTopicId,
      title: topic.title,
      notes: topic.notes,
      labels: [...topic.labels],
      depth: topic.depth,
      hasChildren,
      ordinal: topic.ordinal,
      kind: topic.kind,
    };
  }

  function computeModelId(config: SemanticConfig): string | null {
    if (config.provider === 'off') {
      return null;
    }
    if (config.provider === 'onnx') {
      const tier = config.onnxTier ?? 'fast';
      return tier === 'precise' ? 'onnx:bge-m3@v1#s1' : 'onnx:bge-small-zh-v1.5@v1#s1';
    }
    return `${config.provider}:${config.model ?? 'default'}#s1`;
  }

  function buildSemanticStatus(): SemanticStatus {
    const eligible = files
      .filter((f) => !isFileExcluded(f))
      .reduce((acc, f) => acc + f.topics.length, 0);
    const ready =
      semanticConfig.provider === 'off'
        ? false
        : semanticConfig.provider === 'onnx'
          ? packages.some(
              (p) => p.tier === (semanticConfig.onnxTier ?? 'fast') && p.state === 'installed',
            )
          : semanticConfig.provider === 'openai'
            ? Boolean(semanticConfig.cloudConsent) && hasApiKey
            : true;
    return {
      config: { ...semanticConfig },
      modelId: computeModelId(semanticConfig),
      ready,
      packages: packages.map((p) => ({ ...p })),
      hasApiKey,
      lastError: null,
      vectorReady: ready ? eligible : 0,
      eligible,
    };
  }

  return {
    async getAppInfo(): Promise<AppInfo> {
      return { appVersion: '0.1.0', ipcVersion: IPC_VERSION };
    },

    async getSettings(): Promise<Settings> {
      return { ...settings };
    },

    async updateSettings(next: Settings): Promise<Settings> {
      if (!next.shortcut.trim()) {
        throw makeError('INVALID_ARGUMENT', 'Shortcut must not be empty', false, 'shortcut');
      }
      settings = { ...next };
      return { ...settings };
    },

    async listDirectories(): Promise<Directory[]> {
      return directories.map((d) => ({ ...d }));
    },

    async addDirectory(path: string, alias?: string | null): Promise<Directory> {
      const norm = normalizePath(path);
      if (!norm) {
        throw makeError('INVALID_ARGUMENT', 'Directory path is required', false, 'path');
      }
      const existing = directories.find((d) => d.path.toLowerCase() === norm.toLowerCase());
      if (existing) {
        return { ...existing };
      }
      for (const dir of directories) {
        const a = dir.path.toLowerCase();
        const b = norm.toLowerCase();
        if (isSegmentPrefix(a, b) || isSegmentPrefix(b, a)) {
          throw makeError('DIRECTORY_OVERLAP', 'Directory overlaps with an existing directory');
        }
      }
      const created: Directory = {
        id: nextDirId++,
        path: norm,
        alias: alias ?? null,
        enabled: true,
        state: 'watching',
        fileCount: 0,
      };
      directories = [...directories, created];
      emitMockEvent('files-changed', { dirId: created.id, added: 0, removed: 0, modified: 0 });
      return { ...created };
    },

    async removeDirectory(dirId: Id): Promise<void> {
      directories = directories.filter((d) => d.id !== dirId);
      exclusions = exclusions.filter((e) => e.dirId !== dirId);
    },

    async toggleDirectory(dirId: Id, enabled: boolean): Promise<void> {
      const target = directories.find((d) => d.id === dirId);
      if (!target) {
        throw makeError('NOT_FOUND', 'Directory not found');
      }
      target.enabled = enabled;
    },

    async rescanDirectory(dirId: Id): Promise<void> {
      if (dirId === 0) {
        const enabledDirs = directories.filter((d) => d.enabled);
        const total = enabledDirs.reduce((acc, d) => acc + d.fileCount, 0);
        emitMockEvent('indexing-progress', {
          state: 'scanning',
          current: 0,
          total,
          currentFile: null,
        });
        emitMockEvent('indexing-progress', {
          state: 'idle',
          current: total,
          total,
          currentFile: null,
        });
        if (enabledDirs.some((d) => d.state === 'offline')) {
          emitMockEvent('app-notification', {
            level: 'warn',
            code: 'OFFLINE',
            message: 'Managed directory is offline or unreachable',
          });
        }
        return;
      }
      const target = directories.find((d) => d.id === dirId);
      if (!target) {
        throw makeError('NOT_FOUND', 'Directory not found');
      }
      emitMockEvent('indexing-progress', {
        state: 'scanning',
        current: 0,
        total: target.fileCount,
        currentFile: null,
      });
      if (target.state === 'offline') {
        emitMockEvent('indexing-progress', {
          state: 'idle',
          current: 0,
          total: 0,
          currentFile: null,
        });
        emitMockEvent('app-notification', {
          level: 'warn',
          code: 'OFFLINE',
          message: 'Managed directory is offline or unreachable',
        });
        return;
      }
      emitMockEvent('indexing-progress', {
        state: 'idle',
        current: target.fileCount,
        total: target.fileCount,
        currentFile: null,
      });
    },

    async listDirectoryCapsules(dirId?: Id): Promise<Capsule[]> {
      const targetDirs =
        dirId !== undefined
          ? directories.filter((d) => d.id === dirId)
          : directories.filter((d) => d.enabled);
      const capsules: Capsule[] = [];
      for (const dir of targetDirs) {
        const dirFiles = files.filter((f) => f.dirId === dir.id);
        const bySubdir = new Map<string, number>();
        for (const f of dirFiles) {
          bySubdir.set(f.subdir, (bySubdir.get(f.subdir) ?? 0) + 1);
        }
        if (dirFiles.length === 0) {
          continue;
        }
        for (const [subdir, count] of bySubdir.entries()) {
          const excluded =
            subdir !== '' &&
            exclusions.some(
              (ex) =>
                ex.dirId === dir.id &&
                ex.kind === 'dir' &&
                ex.relPath.toLowerCase() === subdir.toLowerCase(),
            );
          capsules.push({
            dirId: dir.id,
            subdir,
            displayName: subdir === '' ? '根目录文件' : subdir,
            fileCount: count,
            excluded,
          });
        }
      }
      return capsules;
    },

    async listExclusions(dirId?: Id): Promise<Exclusion[]> {
      return exclusions
        .filter((e) => dirId === undefined || e.dirId === dirId)
        .map((e) => ({ ...e }));
    },

    async addExclusion(dirId: Id, kind: ExclusionKind, relPath: string): Promise<Exclusion> {
      const dir = directories.find((d) => d.id === dirId);
      if (!dir) {
        throw makeError('NOT_FOUND', 'Directory not found');
      }
      const norm = normalizePath(relPath).replace(/^\/+/, '');
      if (!norm) {
        throw makeError('INVALID_ARGUMENT', 'Root files cannot be excluded as a whole', false, 'relPath');
      }
      const existing = exclusions.find(
        (e) => e.dirId === dirId && e.kind === kind && e.relPath.toLowerCase() === norm.toLowerCase(),
      );
      if (existing) {
        return { ...existing };
      }
      const created: Exclusion = { id: nextExclusionId++, dirId, kind, relPath: norm };
      exclusions = [...exclusions, created];
      emitMockEvent('files-changed', { dirId, added: 0, removed: 1, modified: 0 });
      return { ...created };
    },

    async removeExclusion(exclusionId: Id): Promise<void> {
      const existing = exclusions.find((e) => e.id === exclusionId);
      exclusions = exclusions.filter((e) => e.id !== exclusionId);
      if (existing) {
        emitMockEvent('files-changed', {
          dirId: existing.dirId,
          added: 1,
          removed: 0,
          modified: 0,
        });
      }
    },

    async search(req: SearchRequest): Promise<SearchResponse> {
      const trimmed = req.query.trim();
      if (!trimmed || [...trimmed].length > 256) {
        throw makeError('INVALID_ARGUMENT', 'Query length must be 1..256 characters', false, 'query');
      }
      const qLower = trimmed.toLowerCase();
      const limit = Math.min(Math.max(req.limit ?? 50, 1), 200);
      const offset = Math.max(req.offset ?? 0, 0);

      const visibleFiles = files.filter((file) => {
        if (isFileExcluded(file)) {
          return false;
        }
        if (req.fileId !== undefined && file.id !== req.fileId) {
          return false;
        }
        if (req.pathFilters && req.pathFilters.length > 0) {
          return req.pathFilters.some((pf) => {
            if (pf.dirId !== file.dirId) {
              return false;
            }
            if (pf.subdir === undefined || pf.subdir === null) {
              return true;
            }
            return file.subdir.toLowerCase() === pf.subdir.toLowerCase();
          });
        }
        return true;
      });

      const allHits: Hit[] = [];
      let eligible = 0;

      for (const file of visibleFiles) {
        for (const topic of file.topics) {
          eligible += 1;
          const matchedBy: MatchBy[] = [];
          const titleLower = topic.title.toLowerCase();
          const titleRanges = findUtf16Ranges(topic.title, qLower);
          if (titleLower === qLower) {
            matchedBy.push('exact');
          } else if (titleRanges.length > 0) {
            matchedBy.push('substring');
          }
          if (topic.labels.some((l) => l.toLowerCase().includes(qLower))) {
            matchedBy.push('label');
          }
          if (topic.notes.toLowerCase().includes(qLower)) {
            matchedBy.push('notes');
          }
          if (topic.pinyinFull.includes(qLower)) {
            matchedBy.push('fullPinyin');
          }
          if (topic.pinyinInit.includes(qLower)) {
            matchedBy.push('initials');
          }
          if (matchedBy.length === 0) {
            continue;
          }
          const score = matchedBy.includes('exact')
            ? 100
            : matchedBy.includes('substring')
              ? 80
              : matchedBy.includes('label')
                ? 60
                : matchedBy.includes('notes')
                  ? 40
                  : 25;
          allHits.push({
            fileId: file.id,
            dirId: file.dirId,
            fileName: file.fileName,
            relPath: file.relPath,
            fileStale: file.fileStale,
            topicId: topic.topicId,
            title: topic.title,
            titleRanges,
            snippet: topic.notes.slice(0, 120),
            labels: [...topic.labels],
            sheetTitle: topic.sheetTitle,
            breadcrumb: buildBreadcrumb(file, topic),
            depth: topic.depth,
            matchedBy,
            score,
            rank: 0,
          });
        }
      }

      allHits.sort((a, b) => b.score - a.score || a.depth - b.depth);
      const rankedHits = allHits.map((hit, idx) => ({ ...hit, rank: idx + 1 }));
      const pagedHits = rankedHits.slice(offset, offset + limit);

      const groupMap = new Map<Id, FileGroup>();
      for (const hit of pagedHits) {
        const existing = groupMap.get(hit.fileId);
        if (existing) {
          existing.hits.push(hit);
          existing.count += 1;
        } else {
          groupMap.set(hit.fileId, {
            fileId: hit.fileId,
            fileName: hit.fileName,
            relPath: hit.relPath,
            count: 1,
            bestRank: hit.rank,
            hits: [hit],
          });
        }
      }
      const groups = [...groupMap.values()].sort((a, b) => a.bestRank - b.bestRank);

      return {
        total: rankedHits.length,
        truncated: false,
        hits: pagedHits,
        groups,
        coverage: {
          mode: 'lexical',
          vectorReady: 0,
          eligible,
        },
        ...(req.mode !== 'lexical' ? { degraded: { reason: 'semanticOff' as const } } : {}),
        tookMs: 3,
      };
    },

    async getLocalTree(fileId: Id, topicId: string, siblingLimit?: number): Promise<LocalTree> {
      const file = requireVisibleFile(fileId);
      const focusRecord = file.topics.find((t) => t.topicId === topicId);
      if (!focusRecord) {
        throw makeError('NOT_FOUND', 'Topic not found');
      }
      const byId = new Map(file.topics.map((t) => [t.topicId, t]));
      const pathCrumbs: Crumb[] = [];
      let cursor: MockTopicRecord | undefined = focusRecord;
      while (cursor) {
        pathCrumbs.unshift({ topicId: cursor.topicId, title: cursor.title });
        cursor = cursor.parentTopicId ? byId.get(cursor.parentTopicId) : undefined;
      }
      pathCrumbs.unshift({ topicId: null, title: focusRecord.sheetTitle });

      const parentRecord = focusRecord.parentTopicId ? byId.get(focusRecord.parentTopicId) : undefined;
      const siblingsAll = file.topics
        .filter(
          (t) =>
            t.sheetId === focusRecord.sheetId &&
            t.parentTopicId === focusRecord.parentTopicId &&
            t.topicId !== focusRecord.topicId,
        )
        .sort((a, b) => a.ordinal - b.ordinal);
      const siblings =
        siblingLimit !== undefined ? siblingsAll.slice(0, Math.max(0, siblingLimit)) : siblingsAll;
      const children = file.topics
        .filter((t) => t.parentTopicId === focusRecord.topicId)
        .sort((a, b) => a.ordinal - b.ordinal);

      return {
        path: pathCrumbs,
        parent: parentRecord ? toTreeNode(file, parentRecord) : null,
        focus: toTreeNode(file, focusRecord),
        siblings: siblings.map((s) => toTreeNode(file, s)),
        children: children.map((c) => toTreeNode(file, c)),
        fileRev: file.fileRev,
      };
    },

    async getOutline(fileId: Id): Promise<Outline> {
      const file = requireVisibleFile(fileId);
      const nodes: OutlineNode[] = file.topics.map((t) => ({
        topicId: t.topicId,
        parentTopicId: t.parentTopicId,
        sheetId: t.sheetId,
        depth: t.depth,
        title: t.title,
        notes: t.notes,
        labels: [...t.labels],
      }));
      return {
        fileId: file.id,
        fileRev: file.fileRev,
        sheets: file.sheets.map((s) => ({ ...s })),
        nodes,
      };
    },

    async copyBranchMarkdown(fileId: Id, topicId: string): Promise<CopyBranchResult> {
      const file = requireVisibleFile(fileId);
      const root = file.topics.find((t) => t.topicId === topicId);
      if (!root) {
        throw makeError('NOT_FOUND', 'Topic not found');
      }
      const lines: string[] = [];
      const visit = (node: MockTopicRecord, indent: number) => {
        lines.push(`${'  '.repeat(indent)}- ${node.title}`);
        const children = file.topics
          .filter((t) => t.parentTopicId === node.topicId)
          .sort((a, b) => a.ordinal - b.ordinal);
        for (const child of children) {
          visit(child, indent + 1);
        }
      };
      visit(root, 0);
      const md = lines.join('\n');
      return { nodeCount: lines.length, bytes: new TextEncoder().encode(md).length };
    },

    async openFileAndLocate(fileId: Id, _topicId: string, locate: boolean): Promise<LocateResult> {
      requireVisibleFile(fileId);
      return {
        opened: true,
        locate: locate ? 'sent' : 'skipped',
        clipboard: locate ? 'restored' : 'untouched',
      };
    },

    async revealInFileManager(fileId: Id): Promise<void> {
      requireVisibleFile(fileId);
    },

    async getIndexingStatus(): Promise<IndexingStatus> {
      const embedPending = files
        .filter((f) => !isFileExcluded(f))
        .reduce((acc, f) => acc + f.topics.length, 0);
      return {
        state: 'idle',
        current: files.length,
        total: files.length,
        currentFile: null,
        failedFiles: 0,
        embedPending: semanticConfig.provider === 'off' ? 0 : embedPending,
      };
    },

    async getSemanticStatus(): Promise<SemanticStatus> {
      return buildSemanticStatus();
    },

    async configureSemantic(config: SemanticConfig): Promise<SemanticStatus> {
      if (config.provider === 'openai' && config.cloudConsent !== true) {
        if (semanticConfig.provider === 'openai') {
          semanticConfig = {
            provider: 'openai',
            baseUrl: config.baseUrl?.trim() || semanticConfig.baseUrl,
            model: config.model?.trim() || semanticConfig.model,
            cloudConsent: false,
          };
          return buildSemanticStatus();
        }
        throw makeError('CONSENT_REQUIRED', 'Cloud consent is required for OpenAI provider');
      }
      semanticConfig = { ...config };
      return buildSemanticStatus();
    },

    async setApiKey(secret: string): Promise<void> {
      if (!secret.trim()) {
        throw makeError('INVALID_ARGUMENT', 'API key must not be empty', false, 'secret');
      }
      hasApiKey = true;
    },

    async clearApiKey(): Promise<void> {
      hasApiKey = false;
    },

    async downloadModel(tier: ModelTier, source: ModelDownloadSource): Promise<void> {
      downloadCancelled = false;
      const pkg = packages.find((p) => p.tier === tier);
      if (!pkg) {
        throw makeError('INVALID_ARGUMENT', 'Unknown model tier', false, 'tier');
      }
      emitMockEvent('model-download-progress', {
        tier,
        downloaded: pkg.total / 2,
        total: pkg.total,
        source,
        state: 'downloading',
      });
      if (downloadCancelled) {
        pkg.state = 'partial';
        return;
      }
      pkg.bytes = pkg.total;
      pkg.state = 'installed';
      emitMockEvent('model-download-progress', {
        tier,
        downloaded: pkg.total,
        total: pkg.total,
        source,
        state: 'done',
      });
    },

    async cancelModelDownload(): Promise<void> {
      downloadCancelled = true;
    },

    async testSemanticConnection(): Promise<SemanticConnectionTestResult> {
      if (semanticConfig.provider === 'off') {
        return { ok: false, error: 'Semantic provider is off' };
      }
      if (semanticConfig.provider === 'openai' && (!semanticConfig.cloudConsent || !hasApiKey)) {
        return { ok: false, error: 'Consent or API key missing' };
      }
      const dim =
        semanticConfig.provider === 'onnx' && semanticConfig.onnxTier === 'precise' ? 1024 : 512;
      return { ok: true, dim, latencyMs: 12 };
    },
  };
}

export const mockIpc: IpcClient = createMockIpc();
