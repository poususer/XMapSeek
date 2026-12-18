import { isAppError } from '../lib/ipc';
import type { ModelDownloadState } from '../lib/events';
import type {
  DegradedReason,
  DirectoryState,
  ErrorCode,
  LocateResult,
  MatchBy,
  ModelDownloadSource,
  ModelPackageState,
  ModelTier,
  SearchMode,
  SemanticProvider,
} from '../lib/types';

/** 命中方式：仅保留对“为什么搜到它”有说明价值的标签 */
export const MATCH_LABEL: Record<MatchBy, string> = {
  exact: '完全匹配',
  substring: '标题',
  label: '标签',
  notes: '备注',
  fullPinyin: '拼音',
  initials: '首字母',
  semantic: '语义相近',
};

export function matchTags(matchedBy: MatchBy[]): string[] {
  const order: MatchBy[] = ['exact', 'fullPinyin', 'initials', 'label', 'notes', 'semantic'];
  return order.filter((m) => matchedBy.includes(m)).map((m) => MATCH_LABEL[m]);
}

const ERROR_TEXT: Record<ErrorCode, string> = {
  VERSION_MISMATCH: '界面与后台版本不一致，请重启应用',
  INVALID_ARGUMENT: '输入内容不太对，请检查后再试',
  NOT_FOUND: '这条内容已经不在了，可能被移动或排除',
  OUT_OF_SCOPE: '该文件不在已授权的目录范围内',
  DIRECTORY_OVERLAP: '这个目录和已添加的目录有重叠',
  UNSUPPORTED_FORMAT: '不支持这种文件格式',
  ARCHIVE_LIMIT: '导图文件过大，已跳过',
  PARSE_FAILED: '这份导图解析失败了',
  STALE_FILE: '导图刚被改动，索引还没跟上，稍等片刻再试',
  CANCELLED: '已取消',
  BUSY: '正在忙，请稍后再试',
  OFFLINE: '目录当前不可访问',
  IO_ERROR: '读取文件时出错了',
  DISK_FULL: '磁盘空间不足',
  TIMEOUT: '等得有点久，请重试',
  HOTKEY_CONFLICT: '这个快捷键被其它程序占用了',
  KEYCHAIN_UNAVAILABLE: '系统钥匙串暂不可用，无法安全保存密钥',
  CONSENT_REQUIRED: '需要先确认云端外发说明才能继续',
  MODEL_INVALID: '语义模型文件校验失败，请重新下载',
  MODEL_DOWNLOAD_FAILED: '模型下载失败，请检查网络或切换镜像源',
  PROVIDER_ERROR: '语义服务暂时不可用，请检查地址与模型名',
  CLIPBOARD_ERROR: '写入剪贴板失败',
  OPEN_FAILED: '没能用 XMind 打开这份导图',
  INTERNAL: '出了点小问题，请重试',
};

const FIELD_ERROR_HINT: Record<string, string> = {
  shortcut: '快捷键格式无效，请使用如 Alt+Space 或 Ctrl+Alt+K',
  path: '目录路径不存在或不可访问',
  baseUrl: '服务地址格式不正确（Ollama 仅限本机地址，OpenAI 须使用 HTTPS）',
  model: '请填写有效的模型名称',
  secret: 'API 密钥不能为空',
  relPath: '待屏蔽的路径无效',
};

export function errorText(err: unknown): string {
  if (isAppError(err)) {
    const hint = err.field ? FIELD_ERROR_HINT[err.field] : undefined;
    if (err.code === 'INVALID_ARGUMENT' && hint) {
      return hint;
    }
    return ERROR_TEXT[err.code] ?? ERROR_TEXT.INTERNAL;
  }
  return ERROR_TEXT.INTERNAL;
}

export function humanizeStatusMessage(raw: string | null | undefined): string {
  if (!raw) return '';
  const lower = raw.toLowerCase();
  if (lower.includes('api key cleared') || lower.includes('key not')) return '未配置 API 密钥';
  if (lower.includes('not installed') || lower.includes('missing')) return '模型包尚未下载安装';
  if (lower.includes('provider is off')) return '语义提供方未开启';
  if (lower.includes('failed to load')) return '模型加载失败，请尝试重新下载或切换档位';
  if (lower.includes('timeout')) return '连接超时，请检查服务是否运行';
  if (lower.includes('connection') || lower.includes('refused')) return '无法连接到语义服务';
  if (lower.includes('401') || lower.includes('403') || lower.includes('unauthorized')) {
    return '鉴权失败，请检查 API 密钥';
  }
  if (lower.includes('429') || lower.includes('rate')) return '请求过于频繁，已触发限流';
  if (lower.includes('dim')) return '返回向量维度与当前模型不匹配';
  if (/[\u4e00-\u9fa5]/.test(raw) && !raw.includes('{') && raw.length <= 80) {
    return raw;
  }
  return '服务暂不可用，请检查配置后重试';
}

export function notificationText(code: string): string {
  if (code === 'HOTKEY_CONFLICT') {
    return '全局快捷键已被其它程序占用，可通过托盘图标打开或在设置中更换';
  }
  if (code in ERROR_TEXT) {
    return ERROR_TEXT[code as ErrorCode];
  }
  switch (code) {
    case 'OK':
    case 'READY':
      return '操作已完成';
    case 'MODEL_DOWNLOADED':
      return '语义模型已就绪';
    case 'SCANNING_PAUSED':
      return '数据库异常恢复后屏蔽规则待确认，已暂停自动扫描';
    case 'DB_RECOVERED':
      return '检测到索引库异常，已自动隔离并从配置备份重建';
    case 'PRECISE_CORPUS_LARGE':
      return '导图节点较多，建议切换为「轻量极速」本地模型以获得更快体验';
    default:
      return '收到一条系统提示';
  }
}

export function scanErrorText(code: string | null | undefined): string {
  if (!code) return '目录扫描出现异常，请重试';
  if (code === 'OFFLINE') return '目录当前不可访问，请检查路径或磁盘连接';
  if (code === 'DISK_FULL') return '磁盘空间不足，扫描已暂停';
  if (code === 'IO_ERROR') return '部分目录读取或监听注册失败，已保留原有索引';
  if (code === 'FILE_IN_USE') return '部分导图文件正被占用，请稍后重试';
  if (code === 'PARSE_FAILED' || code === 'UNSUPPORTED_FORMAT' || code === 'ARCHIVE_LIMIT') {
    return '部分导图解析失败或受限，可修复文件后重试';
  }
  if (code in ERROR_TEXT) return ERROR_TEXT[code as ErrorCode];
  return '目录扫描出现异常，请重试';
}

export const DIR_STATE_TEXT: Record<DirectoryState, string> = {
  scanning: '扫描中',
  watching: '监视中',
  offline: '不可访问',
};

export const DEGRADED_TEXT: Partial<Record<DegradedReason, string>> = {
  modelMissing: '语义模型未就绪，当前为关键词检索',
  building: '语义索引构建中，结果可能不全',
  timeout: '语义检索超时，已回退为关键词检索',
  providerError: '语义服务异常，已回退为关键词检索',
  partialCoverage: '语义索引尚未覆盖全部导图',
};

export const SEARCH_MODE_LABEL: Record<SearchMode, string> = {
  hybrid: '混合',
  lexical: '精确',
  semantic: '语义',
};

export const PROVIDER_LABEL: Record<SemanticProvider, string> = {
  off: '关闭',
  onnx: '本地 ONNX',
  ollama: 'Ollama',
  openai: 'OpenAI 兼容',
};

export const TIER_LABEL: Record<ModelTier, string> = {
  fast: '轻量极速',
  precise: '高精度多语',
};

export const TIER_DESC: Record<ModelTier, string> = {
  fast: 'BGE Small ZH · 512 维 · 约 24 MB',
  precise: 'Multilingual E5 · 768 维 · 约 295 MB',
};

export const PACKAGE_STATE_LABEL: Record<ModelPackageState, string> = {
  missing: '未下载',
  partial: '有断点缓存',
  installed: '已安装',
  invalid: '校验失败',
};

export const DOWNLOAD_SOURCE_LABEL: Record<ModelDownloadSource, string> = {
  auto: '自动选源',
  'hf-mirror': '国内镜像',
  huggingface: '官方源',
  modelscope: '魔搭社区',
};

export const DOWNLOAD_STATE_LABEL: Record<ModelDownloadState, string> = {
  downloading: '下载中',
  verifying: '校验完整性中',
  done: '下载完成',
  failed: '下载失败',
};

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(0)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

export interface Feedback {
  tone: 'ok' | 'warn';
  text: string;
}

export function describeLocate(r: LocateResult): Feedback {
  if (!r.opened) return { tone: 'warn', text: '没能打开这份导图' };
  let text: string;
  let tone: Feedback['tone'] = 'ok';
  switch (r.locate) {
    case 'sent':
      text = '已在 XMind 中打开，并定位到该枝杈';
      break;
    case 'unsupported':
      text = '已在 XMind 中打开（当前系统暂不支持自动定位）';
      tone = 'warn';
      break;
    case 'aborted':
      text = '已打开，但自动定位被中止了';
      tone = 'warn';
      break;
    default:
      text = '已在 XMind 中打开';
  }
  if (r.clipboard === 'restoreFailed') {
    text += '；剪贴板未能还原';
    tone = 'warn';
  } else if (r.clipboard === 'changed') {
    text += '；期间剪贴板被其它程序改动';
    tone = 'warn';
  }
  return { tone, text };
}
