import { describe, expect, it } from 'vitest';
import { tr } from '../i18n/tr';
import { en } from '../i18n/en';

function flattenKeys(obj: Record<string, any>, prefix = ''): string[] {
  const out: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    const key = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === 'object') {
      out.push(...flattenKeys(v, key));
    } else {
      out.push(key);
    }
  }
  return out.sort();
}

describe('File Studio i18n parity', () => {
  it('has 100% key parity between TR and EN with no empty strings', () => {
    const trKeys = flattenKeys(tr);
    const enKeys = flattenKeys(en);
    expect(enKeys).toEqual(trKeys);
    for (const key of trKeys) {
      const parts = key.split('.');
      let curTr: any = tr;
      let curEn: any = en;
      for (const p of parts) {
        curTr = curTr[p];
        curEn = curEn[p];
      }
      expect(typeof curTr).toBe('string');
      expect(typeof curEn).toBe('string');
      expect(curTr.trim().length).toBeGreaterThan(0);
      expect(curEn.trim().length).toBeGreaterThan(0);
    }
  });
});
