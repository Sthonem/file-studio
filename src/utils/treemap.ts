import type { TreeNode } from '../types';

export interface TreemapRect {
  node: TreeNode;
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
}

const DIR_PALETTE = [
  '#0D9488',
  '#0284C7',
  '#2563EB',
  '#7C3AED',
  '#D97706',
  '#DC2626',
  '#059669',
  '#0891B2',
];

const FILE_PALETTE = [
  '#475569',
  '#64748B',
  '#334155',
  '#6366F1',
];

function worstAspectRatio(row: number[], shortSide: number): number {
  if (row.length === 0 || shortSide <= 0) return Infinity;
  let sum = 0;
  let minV = Infinity;
  let maxV = 0;
  for (const a of row) {
    sum += a;
    if (a < minV) minV = a;
    if (a > maxV) maxV = a;
  }
  if (minV <= 0) return Infinity;
  const s2 = shortSide * shortSide;
  const sum2 = sum * sum;
  return Math.max((s2 * maxV) / sum2, sum2 / (s2 * minV));
}

export function computeSquarifiedTreemap(
  children: TreeNode[],
  x: number,
  y: number,
  w: number,
  h: number
): TreemapRect[] {
  const positive = children
    .filter((c) => c.diskBytes > 0)
    .sort((a, b) => b.diskBytes - a.diskBytes);

  if (positive.length === 0 || w <= 1 || h <= 1) return [];

  const totalBytes = positive.reduce((s, c) => s + c.diskBytes, 0);
  if (totalBytes <= 0) return [];

  const totalArea = w * h;
  const scaled = positive.map((node, idx) => ({
    node,
    area: (node.diskBytes / totalBytes) * totalArea,
    color: node.isDir
      ? DIR_PALETTE[idx % DIR_PALETTE.length]
      : FILE_PALETTE[idx % FILE_PALETTE.length],
  }));

  const out: TreemapRect[] = [];
  let rx = x;
  let ry = y;
  let rw = w;
  let rh = h;
  let idx = 0;

  while (idx < scaled.length) {
    const shortSide = Math.min(rw, rh);
    if (shortSide <= 0.5) break;

    const row: typeof scaled = [scaled[idx]];
    let rowAreas: number[] = [scaled[idx].area];
    idx += 1;

    while (idx < scaled.length) {
      const cand = scaled[idx];
      const nextAreas = [...rowAreas, cand.area];
      if (worstAspectRatio(nextAreas, shortSide) <= worstAspectRatio(rowAreas, shortSide)) {
        row.push(cand);
        rowAreas = nextAreas;
        idx += 1;
      } else {
        break;
      }
    }

    const rowAreaSum = rowAreas.reduce((s, a) => s + a, 0);
    if (rw >= rh) {
      // Lay row vertically along left edge of remaining rect
      const colW = Math.min(rw, rowAreaSum / Math.max(rh, 1));
      let cy = ry;
      for (const item of row) {
        const itemH = colW > 0 ? item.area / colW : 0;
        out.push({
          node: item.node,
          x: rx,
          y: cy,
          w: colW,
          h: Math.min(itemH, ry + rh - cy),
          color: item.color,
        });
        cy += itemH;
      }
      rx += colW;
      rw = Math.max(0, rw - colW);
    } else {
      // Lay row horizontally along top edge of remaining rect
      const rowH = Math.min(rh, rowAreaSum / Math.max(rw, 1));
      let cx = rx;
      for (const item of row) {
        const itemW = rowH > 0 ? item.area / rowH : 0;
        out.push({
          node: item.node,
          x: cx,
          y: ry,
          w: Math.min(itemW, rx + rw - cx),
          h: rowH,
          color: item.color,
        });
        cx += itemW;
      }
      ry += rowH;
      rh = Math.max(0, rh - rowH);
    }
  }

  return out;
}
