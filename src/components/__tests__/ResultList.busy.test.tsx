import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { runExclusiveAction } from '../../App';
import type { Hit } from '../../lib/types';
import { ResultList } from '../ResultList';

const hit: Hit = {
  fileId: 1,
  dirId: 1,
  fileName: 'demo.xmind',
  relPath: 'demo.xmind',
  fileStale: false,
  topicId: 'topic-1',
  title: '节点 A',
  titleRanges: [],
  snippet: '',
  labels: [],
  sheetTitle: '画布',
  breadcrumb: ['节点 A'],
  depth: 0,
  matchedBy: ['exact'],
  score: 1,
  rank: 1,
};

describe('ResultList busy state', () => {
  it('disables row quick actions while busy and keeps them enabled when idle', () => {
    const render = (busy: 'copy' | null) =>
      renderToStaticMarkup(
        <ResultList
          hits={[hit]}
          query="节点"
          selected={0}
          stale={false}
          busy={busy}
          locateOn={false}
          directories={[]}
          capsules={[]}
          onSelect={() => undefined}
          onOpen={() => undefined}
          onCopyBranch={() => undefined}
          onRevealFile={() => undefined}
          onCopyText={() => undefined}
          onFilterCapsule={() => undefined}
        />,
      );

    const busyMarkup = render('copy');
    const busyButtons = busyMarkup.match(/<button[^>]*ui-iconbtn--mini[^>]*>/g) ?? [];
    expect(busyButtons).toHaveLength(2);
    expect(busyButtons.every((button) => button.includes('disabled=""'))).toBe(true);

    const idleMarkup = render(null);
    const idleButtons = idleMarkup.match(/<button[^>]*ui-iconbtn--mini[^>]*>/g) ?? [];
    expect(idleButtons).toHaveLength(2);
    expect(idleButtons.every((button) => !button.includes('disabled=""'))).toBe(true);
  });

  it('rejects concurrent actions until the active action settles', async () => {
    const lock = { current: false };
    let release!: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    let executions = 0;

    const first = runExclusiveAction(lock, async () => {
      executions += 1;
      await pending;
    });
    const duplicate = await runExclusiveAction(lock, async () => {
      executions += 1;
    });

    expect(duplicate).toBe(false);
    expect(executions).toBe(1);
    expect(lock.current).toBe(true);

    release();
    expect(await first).toBe(true);
    expect(lock.current).toBe(false);
    expect(
      await runExclusiveAction(lock, async () => {
        executions += 1;
      }),
    ).toBe(true);
    expect(executions).toBe(2);
  });
});
