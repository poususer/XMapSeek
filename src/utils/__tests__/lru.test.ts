import { describe, expect, it } from 'vitest';
import { LruCache } from '../lru';

describe('LruCache', () => {
  it('evicts the least-recently-used key when capacity is exceeded', () => {
    const cache = new LruCache<string, number>(2);
    cache.set('a', 1);
    cache.set('b', 2);
    // Touch 'a' so 'b' becomes LRU
    expect(cache.get('a')).toBe(1);
    cache.set('c', 3);

    expect(cache.size).toBe(2);
    expect(cache.get('b')).toBeUndefined();
    expect(cache.get('a')).toBe(1);
    expect(cache.get('c')).toBe(3);

    cache.clear();
    expect(cache.size).toBe(0);
  });
});
