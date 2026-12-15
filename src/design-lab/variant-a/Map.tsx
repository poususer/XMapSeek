import { useEffect, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  ArrowUpRight, Check, ChevronLeft, ChevronRight, Copy, Crosshair, Focus, ListTree, Minus, Network, Plus,
} from 'lucide-react';
import type { Hit, LocalTree, Outline, TreeNode } from '../../lib/types';
import { Button, IconButton, Segments, reveal, spring } from './Controls';
import { client, describe, type Actions, type Library } from './library';

type Point = { left: number; top: number };
type Branch = Point & { node: TreeNode; focus?: boolean };

function Diagram({ tree, visit }: { tree: LocalTree; visit: (id: string) => void }) {
  const viewport = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 680, height: 280 });
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ left: 0, top: 0 });
  const drag = useRef<Point | null>(null);
  useEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(viewport.current!);
    return () => observer.disconnect();
  }, []);

  const gap = 82;
  const siblings = [...tree.siblings, tree.focus].sort((first, second) => first.ordinal - second.ordinal);
  const height = Math.max(236, Math.max(siblings.length, tree.children.length) * gap + 54);
  const middle = height / 2;
  const horizontal = (Number(!!tree.parent) - Number(tree.children.length > 0)) * 112;
  const center = 340 + horizontal;
  const parent = tree.parent && { node: tree.parent, left: center - 224, top: middle };
  const peers = siblings.map((node, index) => ({
    node, left: center, top: middle + (index - (siblings.length - 1) / 2) * gap, focus: node === tree.focus,
  }));
  const target = peers.find(peer => peer.focus)!;
  const offset = Math.max(0, Math.min((height - tree.children.length * gap) / 2, Math.abs(target.top - middle)));
  const children = tree.children.map((node, index) => ({
    node, left: center + 224, top: middle + Math.sign(target.top - middle) * offset +
      (index - (tree.children.length - 1) / 2) * gap,
  }));
  const branches: Branch[] = [...(parent ? [parent] : []), ...peers, ...children];
  const width = parent && children.length ? 660 : parent || children.length ? 444 : 218;
  const scale = Math.min(1.15, size.width / width, size.height / Math.min(height, 310)) * zoom;
  const origin = height > 310 ? target.top : middle;
  function wire(from: Point, to: Point, active: boolean, key: string) {
    const bend = (from.left + to.left) / 2;
    const curve = `M${from.left},${from.top} C${bend + 42},${from.top} ${bend - 42},${to.top} ${to.left},${to.top}`;
    return <motion.path key={key} d={curve} initial={{ pathLength: 0 }}
      animate={{ pathLength: 1 }} transition={{ duration: 0.58, ease: 'easeOut' }}
      stroke={active ? 'var(--red)' : '#97aaa2'} strokeWidth={active ? 2.2 : 1.6} />;
  }

  return <div className="diagram" ref={viewport}
    onPointerDown={event => {
      if ((event.target as HTMLElement).closest('button') || event.button !== 0) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      drag.current = { left: event.clientX - pan.left, top: event.clientY - pan.top };
    }}
    onPointerMove={event => {
      if (drag.current) setPan({ left: event.clientX - drag.current.left, top: event.clientY - drag.current.top });
    }}
    onLostPointerCapture={() => { drag.current = null; }}>
    <motion.div className="paper" style={{ x: pan.left, y: pan.top, top: '50%', left: '50%' }}
      animate={{ scale }} transition={spring}>
      <div style={{ position: 'absolute', left: -340, top: -origin }}>
        <svg width="680" height={height} fill="none" aria-hidden>
          {parent && peers.map(peer => wire(parent, peer, peer.focus, peer.node.topicId))}
          {children.map(child => wire(target, child, true, child.node.topicId))}
        </svg>
        {branches.map(({ node, left, top, focus }, index) =>
          <motion.div className="branch" key={node.topicId} style={{ left, top }}
            initial={{ opacity: 0, scale: 0.85 }} animate={{ opacity: 1, scale: 1 }}
            transition={{ ...spring, delay: focus ? 0 : Math.min(index + 1, 6) * 0.04 }}>
            <Button className={focus ? 'current' : ''} title={node.title} aria-current={!!focus}
              onClick={() => !focus && visit(node.topicId)}>
              <span>{node.title}</span>
            </Button>
          </motion.div>)}
      </div>
    </motion.div>
    <div className="map-tools">
      <IconButton title="缩小" disabled={zoom <= 0.6} onClick={() => setZoom(Math.max(0.6, zoom - 0.2))}><Minus /></IconButton>
      <IconButton title="居中显示" onClick={() => { setZoom(1); setPan({ left: 0, top: 0 }); }}><Focus /></IconButton>
      <IconButton title="放大" disabled={zoom >= 2} onClick={() => setZoom(Math.min(2, zoom + 0.2))}><Plus /></IconButton>
    </div>
  </div>;
}

function FullOutline({ outline, topicId, visit }: {
  outline: Outline; topicId: string; visit: (id: string) => void;
}) {
  const active = useRef<HTMLButtonElement>(null);
  useEffect(() => { active.current?.scrollIntoView({ block: 'nearest' }); }, [topicId]);
  return <div className="outline">
    {outline.sheets.map(sheet => <section key={sheet.sheetId}>
      <h3>{sheet.title}</h3>
      {outline.nodes.filter(node => node.sheetId === sheet.sheetId).map(node =>
        <Button key={node.topicId} ref={topicId === node.topicId ? active : undefined}
          style={{ paddingLeft: 14 + Math.min(12, node.depth) * 18 }}
          aria-current={node.topicId === topicId} onClick={() => visit(node.topicId)}>
          <span />{node.title}
        </Button>)}
    </section>)}
  </div>;
}

export function MapPane({ hit, library, notify, perform, back }: Actions & {
  hit: Hit; library: Library; back: () => void;
}) {
  const [topic, visit] = useState(hit.topicId);
  const [tree, setTree] = useState<LocalTree>();
  const [outline, setOutline] = useState<Outline>();
  const [view, setView] = useState<'map' | 'outline'>('map');
  const [error, setError] = useState('');
  const [retry, setRetry] = useState(0);
  const [copied, setCopied] = useState(false);
  const { settings, setSettings, revision } = library;
  const locate = settings?.locateEnabled ?? false;

  useEffect(() => {
    let current = true;
    setError('');
    setCopied(false);
    client.getLocalTree(hit.fileId, topic).then(value => {
      if (current) setTree(value);
    }).catch(failure => { if (current) setError(describe(failure)); });
    return () => { current = false; };
  }, [hit.fileId, topic, retry, revision]);

  useEffect(() => {
    if (view !== 'outline') return;
    let current = true;
    client.getOutline(hit.fileId).then(value => {
      if (current) setOutline(value);
    }).catch(failure => {
      if (current) {
        notify(describe(failure));
        setView('map');
      }
    });
    return () => { current = false; };
  }, [view, hit.fileId, revision, notify]);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);

  async function copy() {
    const result = await client.copyBranchMarkdown(hit.fileId, topic);
    setCopied(true);
    notify(`已复制 ${result.nodeCount} 个节点的 Markdown`);
  }

  async function open() {
    const result = await client.openFileAndLocate(hit.fileId, topic, locate);
    const message = { sent: '已打开并发送定位请求', skipped: '已打开原文件',
      unsupported: '已打开，当前版本不支持定位', aborted: '已打开，定位中止' }[result.locate];
    const warning = { untouched: '', restored: '', changed: '，剪贴板已变化', restoreFailed: '，剪贴板未能恢复' }[result.clipboard];
    notify((result.opened ? message : '未能打开文件，请检查 XMind') + warning);
  }

  return <section className="preview" aria-label="导图预览">
    <div className="pane-head">
      <IconButton className="back" title="返回结果" onClick={back}><ChevronLeft /></IconButton>
      <Segments label="导图视图" value={view} onChange={setView} options={[
        ['map', '局部导图', <><Network />局部导图</>], ['outline', '整图大纲', <><ListTree />整图大纲</>],
      ]} />
      {topic !== hit.topicId && <Button className="return-hit" onClick={() => visit(hit.topicId)}><Crosshair />回到命中</Button>}
    </div>
    {error ? <div className="empty">{error}<Button onClick={() => setRetry(retry + 1)}>重试</Button></div> :
      tree && <>
        <div className="scene">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div className="scene-content" key={view === 'map' ? 'map' + tree.focus.topicId : 'outline'} {...reveal}>
              {view === 'map' ? <Diagram tree={tree} visit={visit} /> :
                outline ? <FullOutline outline={outline} topicId={topic} visit={visit} /> : <div className="empty">正在读取整图…</div>}
            </motion.div>
          </AnimatePresence>
        </div>
        <motion.div className="details" key={tree.focus.topicId} {...reveal}>
          <div className="crumbs">
            {tree.path.slice(0, -1).map((part, index) =>
              <span key={index}><Button disabled={!part.topicId} onClick={() => part.topicId && visit(part.topicId)}>{part.title}</Button>
                <ChevronRight /></span>)}
          </div>
          <div className="node-title"><h2>{tree.focus.title}</h2>
            {tree.focus.labels.map((label, index) => <small key={index}>{label}</small>)}
          </div>
          {tree.focus.notes && <p>{tree.focus.notes}</p>}
        </motion.div>
        <div className="actions">
          <Button className="soft" title="复制分支 Markdown" disabled={tree.focus.topicId !== topic}
            onClick={() => perform(copy)}>{copied ? <Check /> : <Copy />}{copied ? '已复制' : '复制分支'}</Button>
          <div className="open-file">
            <Button disabled={tree.focus.topicId !== topic} onClick={() => perform(open)}>打开 XMind <ArrowUpRight /></Button>
            <IconButton title={locate ? '已开启定位，点击关闭' : '打开时定位到此节点'} aria-pressed={locate}
              disabled={!settings} onClick={() => perform(async () => {
                if (!settings) return;
                const saved = await client.updateSettings({ ...settings, locateEnabled: !locate });
                setSettings(saved);
                notify(saved.locateEnabled ? '打开时将尝试定位到此节点' : '已关闭节点定位');
              })}><Crosshair /></IconButton>
          </div>
        </div>
      </>}
  </section>;
}
