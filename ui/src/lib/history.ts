import { getInBackground } from './session';
import type { Bucket, HistoryItem, Point } from './types';

export type Width = 'raw' | '1m';

export function itemPoints(items: HistoryItem[]): Point[] {
  return items.map((item) => {
    if (item.kind === 'value') return { ts: item.ts, value: item.quality === 'BAD' ? null : item.value, quality: item.quality };
    return { ts: item.kind === 'gap' ? item.from : item.ts, value: null };
  });
}

export function bucketPoints(buckets: Bucket[]): Point[] {
  return buckets.map((b) => ({ ts: b.start, value: b.quality === 'BAD' ? null : b.avg, quality: b.quality }));
}

export async function fetchPoints(tag: string, from: number, to: number, width: Width): Promise<Point[] | null> {
  const query = `tag=${encodeURIComponent(tag)}&from=${from}&to=${to}&width=${width}`;
  try {
    const answer = await getInBackground(`/api/v1/history?${query}`);
    if (!answer.ok) return null;
    const body = (await answer.json()) as { items?: HistoryItem[]; buckets?: Bucket[] };
    return body.buckets ? bucketPoints(body.buckets) : itemPoints(body.items ?? []);
  } catch {
    return null;
  }
}
