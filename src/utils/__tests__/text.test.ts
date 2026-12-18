import { describe, expect, it } from 'vitest';
import { collapseTrail, displayFileName, findRanges, splitByRanges } from '../text';

describe('splitByRanges', () => {
  it('合并重叠区间并切出高亮片段', () => {
    const segs = splitByRanges('中文检索与拼音索引', [
      [0, 2],
      [1, 4],
      [6, 8],
    ]);
    expect(segs).toEqual([
      { text: '中文检索', hit: true },
      { text: '与拼', hit: false },
      { text: '音索', hit: true },
      { text: '引', hit: false },
    ]);
  });

  it('越界与空区间被安全忽略', () => {
    expect(splitByRanges('abc', [[5, 9], [1, 1]])).toEqual([{ text: 'abc', hit: false }]);
  });
});

describe('findRanges', () => {
  it('忽略大小写并找出全部出现位置', () => {
    expect(findRanges('FastAPI 与 fastapi', 'FASTAPI')).toEqual([
      [0, 7],
      [10, 17],
    ]);
  });
  it('空查询无区间', () => {
    expect(findRanges('abc', '  ')).toEqual([]);
  });
});

describe('其它文本工具', () => {
  it('去掉 .xmind 后缀', () => {
    expect(displayFileName('读书笔记.XMind')).toBe('读书笔记');
  });
  it('折叠过长祖先链，保留首项与末两项', () => {
    expect(collapseTrail(['a', 'b', 'c', 'd', 'e'])).toEqual(['a', '…', 'd', 'e']);
    expect(collapseTrail(['a', 'b'])).toEqual(['a', 'b']);
  });
});

