import { isAppError } from '../../lib/ipc';
import type { ModelDownloadState } from '../../lib/events';
import type {
  ClipboardOutcome,
  DegradedReason,
  DirectoryState,
  ErrorCode,
  IndexingState,
  LocateOutcome,
  MatchBy,
  ModelDownloadSource,
  ModelPackageState,
  ModelTier,
  SearchMode,
  SemanticProvider,
  TopicKind,
} from '../../lib/types';

/** 命中方式 → 通俗中文标识 */
export const MATCH_BY_LABEL: Record<MatchBy, string> = {
  exact: '完全一致',
  substring: '标题包含',
  label: '标签命中',
  notes: '备注命中',
  fullPinyin: '全拼命中',
  initials: '首字母命中',
  semantic: '语义相近',
};

export const SEARCH_MODE_LABEL: Record<SearchMode, string> = {
  hybrid: '混合',
  lexical: '精确',
  semantic: '语义',
};

export const SEARCH_MODE_HINT: Record<SearchMode, string> = {
  hybrid: '关键词与语义一起找，排序更聪明',
  lexical: '只按字面与拼音匹配，结果最可控',
  semantic: '按意思找相近的节点，需要语义模型',
};

export const DEGRADED_COPY: Record<DegradedReason, string> = {
  semanticOff: '语义检索尚未开启，本次按关键词为你查找',
  modelMissing: '语义模型还没装好，本次按关键词为你查找',
  building: '语义索引还在建立，本次按关键词为你查找',
  timeout: '语义检索响应超时，已退回关键词结果',
  providerError: '语义服务暂时不可用，已退回关键词结果',
  partialCoverage: '只有部分导图完成了语义索引，覆盖还不完整',
};

export const DIRECTORY_STATE_LABEL: Record<DirectoryState, string> = {
  scanning: '扫描中',
  watching: '监听中',
  offline: '已离线',
};

export const INDEXING_STATE_LABEL: Record<IndexingState, string> = {
  idle: '索引已就绪',
  scanning: '正在扫描目录',
  indexing: '正在建立索引',
};

export const MODEL_PACKAGE_STATE_LABEL: Record<ModelPackageState, string> = {
  missing: '未安装',
  partial: '下载未完成',
  installed: '已安装',
  invalid: '校验未通过',
};

export const MODEL_TIER_LABEL: Record<ModelTier, string> = {
  fast: '快速档',
  precise: '精准档',
};

export const MODEL_TIER_HINT: Record<ModelTier, string> = {
  fast: '体积小、秒级响应，适合日常检索',
  precise: '更懂长句与近义表达，占用更大',
};

export const MODEL_SOURCE_LABEL: Record<ModelDownloadSource, string> = {
  auto: '自动选择最快来源',
  huggingface: 'Hugging Face',
  'hf-mirror': 'Hugging Face 镜像',
  modelscope: '魔搭社区',
};

export const MODEL_DOWNLOAD_STATE_LABEL: Record<ModelDownloadState, string> = {
  downloading: '下载中',
  verifying: '校验中',
  done: '已完成',
  failed: '下载失败',
};

export const PROVIDER_LABEL: Record<SemanticProvider, string> = {
  off: '关闭',
  onnx: '本地内置',
  ollama: '本机 Ollama',
  openai: '云端接口',
};

export const PROVIDER_HINT: Record<SemanticProvider, string> = {
  off: '只用关键词与拼音检索',
  onnx: '模型随应用下载到本机，全程离线',
  ollama: '连接本机已运行的 Ollama 服务',
  openai: '把节点文本发送到云端换取向量',
};

export const TOPIC_KIND_LABEL: Record<TopicKind, string> = {
  root: '中心主题',
  attached: '分支主题',
  detached: '自由主题',
};

export const LOCATE_OUTCOME_LABEL: Record<LocateOutcome, string> = {
  skipped: '已打开文件，未做定位',
  unsupported: '当前 XMind 版本不支持自动定位',
  sent: '已在 XMind 中定位到该节点',
  aborted: '定位被中断，文件已打开',
};

export const CLIPBOARD_OUTCOME_LABEL: Record<ClipboardOutcome, string> = {
  untouched: '剪贴板未改动',
  restored: '剪贴板内容已还原',
  changed: '剪贴板内容被你改动了，未还原',
  restoreFailed: '剪贴板还原失败',
};

interface ErrorCopy {
  title: string;
  hint: string;
}

/** 错误码 → 通俗中文文案，绝不向用户裸露内部枚举 */
export const ERROR_COPY: Record<ErrorCode, ErrorCopy> = {
  VERSION_MISMATCH: {
    title: '应用与后台版本不一致',
    hint: '请重启 XMapSeek，或更新到最新版本后重试。',
  },
  INVALID_ARGUMENT: {
    title: '输入的内容不太对',
    hint: '请检查关键词或路径后重新试一次。',
  },
  NOT_FOUND: {
    title: '没找到对应的内容',
    hint: '它可能已被移动、删除或被屏蔽了。',
  },
  OUT_OF_SCOPE: {
    title: '不在已添加的目录范围内',
    hint: '请先把对应文件夹加入检索范围。',
  },
  DIRECTORY_OVERLAP: {
    title: '这个文件夹和已有目录重叠',
    hint: '请选择它的上级或下级目录，避免重复索引。',
  },
  UNSUPPORTED_FORMAT: {
    title: '暂不支持这种导图格式',
    hint: '目前只认 .xmind 文件。',
  },
  ARCHIVE_LIMIT: {
    title: '导图文件过大或结构过深',
    hint: '请拆分文件后重新索引。',
  },
  PARSE_FAILED: {
    title: '这份导图读不出来',
    hint: '它可能已损坏，用 XMind 重新保存一次试试。',
  },
  STALE_FILE: {
    title: '导图在磁盘上已被改动',
    hint: '重新扫描该目录后再检索。',
  },
  CANCELLED: {
    title: '操作已取消',
    hint: '随时可以再来一次。',
  },
  BUSY: {
    title: '后台正忙',
    hint: '稍等片刻再试。',
  },
  OFFLINE: {
    title: '当前处于离线状态',
    hint: '网络恢复后再试一次。',
  },
  IO_ERROR: {
    title: '读写文件时出了点问题',
    hint: '请确认文件没有被其他程序占用。',
  },
  DISK_FULL: {
    title: '磁盘空间不足',
    hint: '清理一些空间后再试。',
  },
  TIMEOUT: {
    title: '等待太久没有回应',
    hint: '稍后重试，或换一种检索方式。',
  },
  HOTKEY_CONFLICT: {
    title: '这个快捷键已被占用',
    hint: '换一个组合试试。',
  },
  KEYCHAIN_UNAVAILABLE: {
    title: '系统密钥保险箱不可用',
    hint: '请先解锁系统凭据管理器。',
  },
  CONSENT_REQUIRED: {
    title: '需要先确认数据外发',
    hint: '勾选同意后才会把节点文本发往云端。',
  },
  MODEL_INVALID: {
    title: '语义模型文件不可用',
    hint: '请删除后重新下载。',
  },
  MODEL_DOWNLOAD_FAILED: {
    title: '语义模型下载失败',
    hint: '换个下载来源再试一次。',
  },
  PROVIDER_ERROR: {
    title: '语义服务返回了错误',
    hint: '请检查服务地址与密钥后重试。',
  },
  CLIPBOARD_ERROR: {
    title: '复制没有成功',
    hint: '请确认没有被其他程序锁住剪贴板。',
  },
  OPEN_FAILED: {
    title: '没能打开这份导图',
    hint: '请确认本机已安装 XMind，且文件仍然存在。',
  },
  INTERNAL: {
    title: '出了点意外',
    hint: '请重试一次；如果反复出现，请反馈给我们。',
  },
};

export interface FriendlyError extends ErrorCopy {
  retryable: boolean;
}

export function describeError(err: unknown): FriendlyError {
  if (isAppError(err)) {
    const copy = ERROR_COPY[err.code] ?? ERROR_COPY.INTERNAL;
    return { ...copy, retryable: err.retryable };
  }
  return { ...ERROR_COPY.INTERNAL, retryable: false };
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 MB';
  }
  const mb = bytes / 1_000_000;
  if (mb >= 1000) {
    return `${(mb / 1000).toFixed(1)} GB`;
  }
  return `${mb >= 100 ? Math.round(mb) : mb.toFixed(1)} MB`;
}

export function formatCount(n: number): string {
  return n.toLocaleString('zh-CN');
}
