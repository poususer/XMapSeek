import type {
  AppError,
  CopyBranchResult,
  DegradedReason,
  DirectoryState,
  ErrorCode,
  IndexingState,
  LocateResult,
  MatchBy,
  ModelDownloadSource,
  ModelPackageState,
  ModelTier,
  SearchMode,
  SemanticProvider,
} from '../../lib/types';
import { isAppError } from '../../lib/ipc';

export const SEARCH_MODE_META: Record<
  SearchMode,
  { label: string; shortDesc: string }
> = {
  hybrid: {
    label: '混合',
    shortDesc: '兼顾字面精确与语义联想',
  },
  lexical: {
    label: '精确',
    shortDesc: '按标题、拼音、备注与标签瞬时匹配',
  },
  semantic: {
    label: '语义',
    shortDesc: '按含义与主题意图联想相关分支',
  },
};

export const MATCH_BY_LABELS: Record<MatchBy, string> = {
  exact: '标题全中',
  substring: '标题命中',
  label: '标签匹配',
  notes: '备注提及',
  fullPinyin: '全拼匹配',
  initials: '首字母',
  semantic: '语义相关',
};

export const DEGRADED_REASON_TEXT: Record<DegradedReason, string> = {
  semanticOff: '当前以关键词瞬时检索呈现；如需语义联想，可在右上角工坊开启语义引擎。',
  modelMissing: '本地语义模型尚未下载，已自动切换为关键词检索。',
  building: '正在为导图构建语义向量，当前先展示关键词检索结果。',
  timeout: '语义服务响应稍慢，已优先展示关键词检索结果。',
  providerError: '语义服务暂时不可用，已自动回退至关键词检索。',
  partialCoverage: '部分新文件仍在生成语义索引，结果将随索引完成逐步丰富。',
};

export const DIRECTORY_STATE_LABELS: Record<DirectoryState, string> = {
  watching: '实时守护',
  scanning: '扫描中',
  offline: '目录离线',
};

export const INDEXING_STATE_LABELS: Record<IndexingState, string> = {
  idle: '索引就绪',
  scanning: '正在扫描目录',
  indexing: '正在更新索引',
};

export const MODEL_PACKAGE_STATE_LABELS: Record<ModelPackageState, string> = {
  missing: '未下载',
  partial: '已暂停',
  installed: '已安装就绪',
  invalid: '文件校验异常',
};

export const MODEL_TIER_META: Record<
  ModelTier,
  { name: string; subtitle: string; badge: string }
> = {
  fast: {
    name: '轻快中文档',
    subtitle: '体积小巧、启动飞快，适合日常笔记与高频检索',
    badge: '约 95 MB',
  },
  precise: {
    name: '多语精研档',
    subtitle: '更深的跨语种与长句理解，适合复杂架构与文献导图',
    badge: '约 420 MB',
  },
};

export const MODEL_SOURCE_LABELS: Record<ModelDownloadSource, string> = {
  auto: '智能优选线路',
  'hf-mirror': '国内镜像加速',
  modelscope: '魔搭社区镜像',
  huggingface: '官方源站',
};

export const PROVIDER_META: Record<
  SemanticProvider,
  { label: string; desc: string }
> = {
  off: {
    label: '关闭语义',
    desc: '仅保留极速关键词与拼音检索，零额外内存占用',
  },
  onnx: {
    label: '本地离线模型',
    desc: '完全在本机运算，笔记内容绝不离开您的设备',
  },
  ollama: {
    label: '本地 Ollama',
    desc: '连接您本机运行的 Ollama 向量模型服务',
  },
  openai: {
    label: '云端兼容接口',
    desc: '接入兼容接口计算向量，需开启数据发送确认并配置密钥',
  },
};

export const ERROR_CODE_MESSAGES: Record<ErrorCode, string> = {
  VERSION_MISMATCH: '客户端与内核协议版本不一致，请重新启动应用。',
  INVALID_ARGUMENT: '输入内容格式有误，请检查后重试。',
  NOT_FOUND: '未找到对应导图或节点，它可能已被移动或屏蔽。',
  OUT_OF_SCOPE: '目标路径不在已授权的导图目录范围内。',
  DIRECTORY_OVERLAP: '该目录与已有导图目录存在包含或重叠关系，无需重复添加。',
  UNSUPPORTED_FORMAT: '暂不支持此文件格式，请选择标准 XMind 文件。',
  ARCHIVE_LIMIT: '导图文件过大或嵌套过深，超出安全解析上限。',
  PARSE_FAILED: '读取导图内容失败，请确认文件未损坏。',
  STALE_FILE: '导图文件刚刚发生变化，正在为您刷新最新内容。',
  CANCELLED: '操作已取消。',
  BUSY: '索引任务正在进行中，请稍候片刻再试。',
  OFFLINE: '当前网络离线，无法完成在线请求。',
  IO_ERROR: '读取或写入本地文件时遇到权限或磁盘异常。',
  DISK_FULL: '本地磁盘空间不足，请清理空间后重试。',
  TIMEOUT: '服务响应超时，请稍后再试。',
  HOTKEY_CONFLICT: '该全局快捷键已被系统或其他软件占用，请换一个组合。',
  KEYCHAIN_UNAVAILABLE: '系统凭据保管库暂不可用，无法保存密钥。',
  CONSENT_REQUIRED: '启用云端语义接口前，请先勾选隐私发送确认。',
  MODEL_INVALID: '本地模型文件校验未通过，建议重新下载。',
  MODEL_DOWNLOAD_FAILED: '模型下载中断，可切换下载线路后重试。',
  PROVIDER_ERROR: '语义模型服务返回异常，请检查地址、模型名或密钥。',
  CLIPBOARD_ERROR: '写入系统剪贴板失败，请稍后重试。',
  OPEN_FAILED: '未能唤起 XMind 打开文件，请确认本机已关联 .xmind 文件。',
  INTERNAL: '发生了未预期的内部状态，请稍后重试。',
};

export function formatFriendlyError(err: unknown): string {
  if (isAppError(err)) {
    return ERROR_CODE_MESSAGES[err.code] ?? '操作未能完成，请稍后重试。';
  }
  return '操作未能完成，请稍后重试。';
}

export function formatAppNotification(code: string): string {
  if (code in ERROR_CODE_MESSAGES) {
    return ERROR_CODE_MESSAGES[code as ErrorCode];
  }
  return '导图工作区状态已更新。';
}

export function formatModelDisplayName(modelId: string | null): string {
  if (!modelId) {
    return '未启用语义模型';
  }
  if (modelId.includes('bge-small-zh')) {
    return '本地轻快中文模型';
  }
  if (modelId.includes('bge-m3')) {
    return '本地多语精研模型';
  }
  if (modelId.startsWith('ollama:')) {
    const clean = modelId.replace(/^ollama:/, '').replace(/#.*$/, '');
    return `Ollama · ${clean}`;
  }
  if (modelId.startsWith('openai:')) {
    const clean = modelId.replace(/^openai:/, '').replace(/#.*$/, '');
    return `云端模型 · ${clean}`;
  }
  return '已配置语义模型';
}

export function formatBytes(bytes: number): string {
  if (bytes <= 0) return '0 B';
  if (bytes < 1024) return `${bytes} 字节`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatCopySuccess(result: CopyBranchResult): string {
  return `已复制分支大纲（共 ${result.nodeCount} 个节点，${formatBytes(result.bytes)}）`;
}

export function formatLocateFeedback(result: LocateResult): {
  tone: 'success' | 'info' | 'warn';
  text: string;
} {
  if (!result.opened) {
    return {
      tone: 'warn',
      text: '未能打开该导图文件，请确认文件存在且已关联 XMind。',
    };
  }
  if (result.locate === 'sent') {
    const clipNote =
      result.clipboard === 'restored'
        ? '，已自动保护原有剪贴板'
        : result.clipboard === 'changed'
          ? '，定位关键词已放入剪贴板'
          : '';
    return {
      tone: 'success',
      text: `已在 XMind 中打开并尝试定位节点${clipNote}`,
    };
  }
  if (result.locate === 'unsupported') {
    return {
      tone: 'info',
      text: '已打开原导图文件（当前环境暂不支持自动节点定位）',
    };
  }
  if (result.locate === 'aborted') {
    return {
      tone: 'info',
      text: '已打开原导图文件，自动定位已中止',
    };
  }
  return {
    tone: 'success',
    text: '已在 XMind 中打开原导图文件',
  };
}

export interface TextSegment {
  text: string;
  highlighted: boolean;
}

export function splitHighlightSegments(
  text: string,
  ranges: [number, number][],
): TextSegment[] {
  if (!text) return [];
  if (!ranges || ranges.length === 0) {
    return [{ text, highlighted: false }];
  }

  const len = text.length;
  const normalized = ranges
    .map(([s, e]) => [Math.max(0, Math.min(len, s)), Math.max(0, Math.min(len, e))] as [number, number])
    .filter(([s, e]) => e > s)
    .sort((a, b) => a[0] - b[0]);

  if (normalized.length === 0) {
    return [{ text, highlighted: false }];
  }

  const merged: [number, number][] = [];
  for (const range of normalized) {
    const prev = merged[merged.length - 1];
    if (prev && range[0] <= prev[1]) {
      prev[1] = Math.max(prev[1], range[1]);
    } else {
      merged.push([range[0], range[1]]);
    }
  }

  const segments: TextSegment[] = [];
  let cursor = 0;
  for (const [start, end] of merged) {
    if (start > cursor) {
      segments.push({ text: text.slice(cursor, start), highlighted: false });
    }
    segments.push({ text: text.slice(start, end), highlighted: true });
    cursor = end;
  }
  if (cursor < len) {
    segments.push({ text: text.slice(cursor), highlighted: false });
  }
  return segments;
}

export type FriendlyAppError = AppError;
