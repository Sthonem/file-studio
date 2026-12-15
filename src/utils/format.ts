export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return idx === 0 ? `${Math.round(val)} B` : `${val.toFixed(val >= 100 ? 0 : val >= 10 ? 1 : 2)} ${units[idx]}`;
}

export function formatDateMs(ms: number): string {
  if (!ms || !Number.isFinite(ms)) return '-';
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatDuration(ms: number, lang: 'tr' | 'en' = 'tr'): string {
  if (!Number.isFinite(ms) || ms < 0) return '0 ms';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const totalSec = ms / 1000;
  if (totalSec < 60) {
    return `${totalSec.toFixed(1)} ${lang === 'tr' ? 'sn' : 's'}`;
  }
  const mins = Math.floor(totalSec / 60);
  const secs = Math.round(totalSec % 60);
  if (secs === 60) {
    return `${mins + 1} ${lang === 'tr' ? 'dk' : 'm'} 0 ${lang === 'tr' ? 'sn' : 's'}`;
  }
  return `${mins} ${lang === 'tr' ? 'dk' : 'm'} ${secs} ${lang === 'tr' ? 'sn' : 's'}`;
}

export function getParentPath(p: string): string {
  const clean = p.replace(/[\\/]+$/, '');
  const idx = Math.max(clean.lastIndexOf('\\'), clean.lastIndexOf('/'));
  if (idx < 0) return clean;
  if (idx === 2 && clean[1] === ':') return `${clean.slice(0, 3)}`;
  return clean.slice(0, idx) || clean;
}

export function splitBreadcrumbs(p: string): Array<{ label: string; path: string }> {
  if (!p) return [];
  const winDrive = /^([a-zA-Z]:)[\\/]?(.*)$/.exec(p.trim());
  if (winDrive) {
    const driveRoot = `${winDrive[1]}\\`;
    const rest = winDrive[2].split(/[\\/]+/).filter(Boolean);
    const out: Array<{ label: string; path: string }> = [{ label: driveRoot, path: driveRoot }];
    let acc = driveRoot;
    for (const part of rest) {
      acc = acc.endsWith('\\') ? `${acc}${part}` : `${acc}\\${part}`;
      out.push({ label: part, path: acc });
    }
    return out;
  }
  const parts = p.split('/').filter(Boolean);
  const out: Array<{ label: string; path: string }> = [{ label: '/', path: '/' }];
  let acc = '';
  for (const part of parts) {
    acc += `/${part}`;
    out.push({ label: part, path: acc });
  }
  return out;
}
