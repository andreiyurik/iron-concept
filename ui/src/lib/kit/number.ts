const PLAIN_NUMBER = /^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i;

export function parseNumber(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  return PLAIN_NUMBER.test(trimmed) ? Number(trimmed) : null;
}

export function decimals(value: number): number {
  const [, fraction = ''] = String(value).split('.');
  return fraction.length;
}

export function clamp(value: number, min?: number, max?: number): number {
  return Math.min(max ?? Infinity, Math.max(min ?? -Infinity, value));
}
