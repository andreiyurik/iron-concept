export interface ColorStop {
  at: number;
  color: string;
}

const HEX = /^#[0-9a-fA-F]{6}$/;
const NUMBER = /^[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?$/;

export function parseStops(text: string): ColorStop[] | null {
  const stops = text
    .split(/\s+/)
    .filter(Boolean)
    .map((stop) => {
      const [at, color, ...rest] = stop.split(':');
      return rest.length === 0 && NUMBER.test(at ?? '') && HEX.test(color ?? '') ? { at: Number(at), color: color.toLowerCase() } : null;
    });
  return stops.length > 0 && stops.every((s): s is ColorStop => s !== null) ? stops : null;
}

function plain(n: number): string {
  return String(Number(n.toFixed(6)));
}

export function stopsText(stops: ColorStop[]): string {
  return stops.map((s) => `${plain(s.at)}:${s.color.toLowerCase()}`).join(' ');
}

export function stopProblem(stops: ColorStop[]): string | null {
  if (stops.length < 2) return 'a colour map needs at least two stops';
  const bad = stops.find((s) => !Number.isFinite(s.at));
  if (bad) return 'every stop needs a value, a plain number';
  const colour = stops.find((s) => !HEX.test(s.color));
  if (colour) return `${colour.color || 'an empty colour'} is not a colour of the form #rrggbb`;
  const index = stops.findIndex((s, i) => i > 0 && s.at <= stops[i - 1].at);
  if (index > 0) return `stop ${index + 1} (${plain(stops[index].at)}) must be above stop ${index} (${plain(stops[index - 1].at)}): values ascend`;
  return null;
}

export const NORMAL_COLOUR = '#6b7280';
export const ABNORMAL_COLOUR = '#dc2626';

export function defaultStops(range: [number, number] | null): ColorStop[] {
  const [low, high] = range ?? [0, 100];
  return [
    { at: low, color: NORMAL_COLOUR },
    { at: high, color: ABNORMAL_COLOUR },
  ];
}

export function withStop(stops: ColorStop[]): ColorStop[] {
  if (stops.length === 0) return defaultStops(null);
  const last = stops[stops.length - 1];
  const before = stops[stops.length - 2];
  if (!before) return [...stops, { at: last.at + 1, color: last.color }];
  return [...stops.slice(0, -1), { at: (before.at + last.at) / 2, color: last.color }, last];
}

export function placeOf(stops: ColorStop[], value: number): number {
  const low = stops[0].at;
  const high = stops[stops.length - 1].at;
  if (high === low) return 0;
  return Math.min(1, Math.max(0, (value - low) / (high - low)));
}

export function gradient(stops: ColorStop[]): string {
  if (stopProblem(stops)) return 'none';
  return `linear-gradient(to right, ${stops.map((s) => `${s.color} ${(placeOf(stops, s.at) * 100).toFixed(2)}%`).join(', ')})`;
}
