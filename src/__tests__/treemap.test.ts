import { describe, expect, it } from 'vitest';
import { computeSquarifiedTreemap } from '../utils/treemap';
import { formatDuration } from '../utils/format';
import type { TreeNode } from '../types';

function makeNode(name: string, bytes: number, isDir = true): TreeNode {
  return {
    name,
    path: `C:\\demo\\${name}`,
    isDir,
    diskBytes: bytes,
    logicalBytes: bytes,
    fileCount: 1,
    cloudCount: 0,
    children: [],
  };
}

describe('Squarified Treemap layout', () => {
  it('handles empty or zero-byte children cleanly', () => {
    expect(computeSquarifiedTreemap([], 0, 0, 800, 400)).toEqual([]);
    expect(computeSquarifiedTreemap([makeNode('zero', 0)], 0, 0, 800, 400)).toEqual([]);
  });

  it('conserves bounding box area proportionally', () => {
    const nodes = [
      makeNode('huge', 600),
      makeNode('medium', 250),
      makeNode('small', 100),
      makeNode('tiny', 50, false),
    ];
    const rects = computeSquarifiedTreemap(nodes, 0, 0, 1000, 500);
    expect(rects).toHaveLength(4);
    const areaSum = rects.reduce((s, r) => s + r.w * r.h, 0);
    expect(areaSum).toBeCloseTo(500_000, 1);
    for (const r of rects) {
      expect(r.x).toBeGreaterThanOrEqual(0);
      expect(r.y).toBeGreaterThanOrEqual(0);
      expect(r.x + r.w).toBeLessThanOrEqual(1000.01);
      expect(r.y + r.h).toBeLessThanOrEqual(500.01);
    }
  });

  it('formats durations into ms, seconds, and minutes cleanly', () => {
    expect(formatDuration(450, 'tr')).toBe('450 ms');
    expect(formatDuration(2450, 'tr')).toBe('2.5 sn');
    expect(formatDuration(201583, 'tr')).toBe('3 dk 22 sn');
    expect(formatDuration(201583, 'en')).toBe('3 m 22 s');
  });
});
