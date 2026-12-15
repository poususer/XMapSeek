import { useCallback, useEffect, useRef, useState } from 'react';
import { assertIpcMajorCompatible, getIpcClient, isAppError } from '../../lib/ipc';
import { subscribeIpcEvent, type ModelDownloadProgressEvent } from '../../lib/events';
import type {
  Capsule, DegradedReason, Directory, ErrorCode, Exclusion, Hit, IndexingStatus,
  MatchBy, PathFilter, SemanticStatus, Settings,
} from '../../lib/types';

export const client = getIpcClient();

const errors: Record<ErrorCode, string> = {
  VERSION_MISMATCH: '版本不兼容，请更新应用',
  INVALID_ARGUMENT: '请检查输入的内容',
  NOT_FOUND: '找不到文件或节点，请重新扫描目录',
  OUT_OF_SCOPE: '文件不在搜索范围内',
  DIRECTORY_OVERLAP: '这个路径和已有目录重叠了',
  UNSUPPORTED_FORMAT: '暂不支持这种导图格式',
  ARCHIVE_LIMIT: '文件过大，无法安全读取',
  PARSE_FAILED: '无法读取这份导图',
  STALE_FILE: '文件已变化，请重新扫描目录',
  CANCELLED: '操作已取消',
  BUSY: '正在处理其他任务，请稍后重试',
  OFFLINE: '连接已断开，请稍后重试',
  IO_ERROR: '无法读写，请检查路径和权限',
  DISK_FULL: '磁盘空间不足',
  TIMEOUT: '等待时间过长，请重试',
  HOTKEY_CONFLICT: '快捷键已被占用',
  KEYCHAIN_UNAVAILABLE: '系统无法安全保存密钥',
  CONSENT_REQUIRED: '请先同意将文本发送到云端',
  MODEL_INVALID: '模型校验失败，请重新下载',
  MODEL_DOWNLOAD_FAILED: '下载失败，请检查网络或更换下载源',
  PROVIDER_ERROR: '无法使用语义服务，请检查连接',
  CLIPBOARD_ERROR: '剪贴板不可用，请重试',
  OPEN_FAILED: '打开失败，请检查是否安装了 XMind',
  INTERNAL: '操作未完成，请稍后重试',
};

export function describe(error: unknown) {
  return isAppError(error) ? errors[error.code] ?? errors.INTERNAL : errors.INTERNAL;
}

export const reasons: Record<DegradedReason, string> = {
  semanticOff: '语义未启用', modelMissing: '还未安装模型', building: '正在建立语义索引',
  timeout: '语义搜索超时', providerError: '语义服务暂不可用', partialCoverage: '部分内容还未建立语义索引',
};

export const matches: Record<MatchBy, string> = {
  exact: '完全一致', substring: '标题', label: '标签', notes: '备注',
  fullPinyin: '全拼', initials: '首字母', semantic: '语义相近',
};

export function directoryName(directory: Directory) {
  return directory.alias || directory.path.split(/[\\/]/).filter(Boolean).at(-1) || directory.path;
}

export const hitKey = (hit: Pick<Hit, 'fileId' | 'topicId'>) => JSON.stringify([hit.fileId, hit.topicId]);

export function useNotice() {
  const [notice, setNotice] = useState<{ text: string; id: number }>();
  const notify = useCallback((text: string) => setNotice({ text, id: performance.now() }), []);
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(undefined), 3200);
    return () => clearTimeout(timer);
  }, [notice]);
  const perform = useCallback(async (operation: () => Promise<void>) => {
    try {
      await operation();
    } catch (error) {
      notify(describe(error));
    }
  }, [notify]);
  return { notice, notify, perform };
}

export function useLibrary(notify: (message: string) => void) {
  const [directories, setDirectories] = useState<Directory[]>([]);
  const [capsules, setCapsules] = useState<Capsule[]>([]);
  const [exclusions, setExclusions] = useState<Exclusion[]>([]);
  const [indexing, setIndexing] = useState<IndexingStatus>();
  const [semantic, setSemantic] = useState<SemanticStatus>();
  const [settings, setSettings] = useState<Settings>();
  const [download, setDownload] = useState<ModelDownloadProgressEvent>();
  const [scope, setScope] = useState<PathFilter>();
  const [revision, setRevision] = useState(0);
  const [startupError, setStartupError] = useState('');
  const sequence = useRef(0);

  const refresh = useCallback(async () => {
    const current = ++sequence.current;
    try {
      const [roots, folders, hidden] = await Promise.all([
        client.listDirectories(), client.listDirectoryCapsules(), client.listExclusions(),
      ]);
      if (current !== sequence.current) return;
      setStartupError('');
      setDirectories(roots);
      setCapsules(folders);
      setExclusions(hidden);
      setScope(previous => {
        if (!previous || !roots.some(root => root.id === previous.dirId && root.enabled)) return;
        if (previous.subdir != null && !folders.some(folder => folder.dirId === previous.dirId &&
          folder.subdir === previous.subdir && !folder.excluded)) return;
        return previous;
      });
      setRevision(value => value + 1);
      const [progress, status] = await Promise.all([client.getIndexingStatus(), client.getSemanticStatus()]);
      if (current !== sequence.current) return;
      setIndexing(progress);
      setSemantic(status);
    } catch (error) {
      if (current !== sequence.current) return;
      setStartupError(describe(error));
      notify(describe(error));
    }
  }, [notify]);

  const initialize = useCallback(() => {
    setStartupError('');
    client.getAppInfo().then(assertIpcMajorCompatible).then(refresh)
      .catch(error => setStartupError(describe(error)));
  }, [refresh]);

  useEffect(() => {
    const report = (error: unknown) => notify(describe(error));
    initialize();
    client.getSettings().then(setSettings).catch(report);
    const listeners = [
      subscribeIpcEvent('files-changed', refresh),
      subscribeIpcEvent('indexing-progress', progress => {
        setIndexing(old => old && { ...old, ...progress });
        if (progress.state === 'idle') void refresh();
      }),
      subscribeIpcEvent('semantic-progress', progress => {
        setSemantic(old => old && { ...old, ...progress });
        if (progress.vectorReady === progress.eligible) setRevision(value => value + 1);
      }),
      subscribeIpcEvent('model-download-progress', progress => {
        setDownload(progress);
        if (progress.state === 'failed') notify(errors.MODEL_DOWNLOAD_FAILED);
        if (progress.state === 'done' || progress.state === 'failed') void refresh();
      }),
      subscribeIpcEvent('app-notification', event => {
        notify(Object.hasOwn(errors, event.code) ? errors[event.code as ErrorCode] :
          event.level === 'info' ? '导图库状态已更新' : '请在设置中检查索引和语义服务');
      }),
    ].map(listener => listener.catch(report));
    return () => {
      sequence.current++;
      listeners.forEach(listener => void listener.then(stop => stop?.()));
    };
  }, [initialize, notify, refresh]);
  return { directories, capsules, exclusions, indexing, settings, setSettings, semantic, download,
    setDownload, scope, setScope, revision, refresh, startupError, initialize };
}

export type Library = ReturnType<typeof useLibrary>;
export type Actions = Pick<ReturnType<typeof useNotice>, 'perform' | 'notify'>;
