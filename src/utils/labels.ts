import { isAppError } from '../lib/ipc';
import type {
  DegradedReason,
  DirectoryState,
  ErrorCode,
  LocateResult,
  MatchBy,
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
  KEYCHAIN_UNAVAILABLE: '系统钥匙串暂不可用',
  CONSENT_REQUIRED: '需要先同意相关说明才能继续',
  MODEL_INVALID: '语义模型文件无效，需要重新下载',
  MODEL_DOWNLOAD_FAILED: '模型下载失败',
  PROVIDER_ERROR: '语义服务暂时不可用',
  CLIPBOARD_ERROR: '写入剪贴板失败',
  OPEN_FAILED: '没能用 XMind 打开这份导图',
  INTERNAL: '出了点小问题，请重试',
};

export function errorText(err: unknown): string {
  if (isAppError(err)) return ERROR_TEXT[err.code] ?? ERROR_TEXT.INTERNAL;
  return ERROR_TEXT.INTERNAL;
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
