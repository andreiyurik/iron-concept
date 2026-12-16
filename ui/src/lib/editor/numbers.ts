const N = String.raw`[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?`;
const SEPARATOR = String.raw`(?:\s*,\s*|\s+)`;

export const NUMBER_PATTERN = new RegExp(N, 'g');
export const PLAIN_NUMBER = new RegExp(String.raw`^\s*${N}\s*$`);
export const NUMBER_LIST = new RegExp(String.raw`^\s*${N}(?:${SEPARATOR}${N})*\s*$`);
export const LEADING_TRANSLATE = new RegExp(String.raw`^\s*translate\(\s*(${N})${SEPARATOR}?(${N})?\s*\)`);
export const ONLY_TRANSLATE = new RegExp(String.raw`^\s*translate\(\s*(${N})${SEPARATOR}?(${N})?\s*\)\s*$`);
const URL_REFERENCE = /(url\(\s*#)([^)\s]+)/g;
const HREF_REFERENCE = /^(#)(\S+)$/g;

export function referencePattern(attribute: string): RegExp {
  return attribute === 'href' || attribute === 'xlink:href' ? HREF_REFERENCE : URL_REFERENCE;
}

const PLAIN = new Intl.NumberFormat('en-US', { useGrouping: false, maximumFractionDigits: 3 });

export function number(value: number): string {
  const text = PLAIN.format(value);
  return text === '-0' ? '0' : text;
}

export function plainNumber(text: string | undefined): number | null {
  return text !== undefined && PLAIN_NUMBER.test(text) ? Number(text) : null;
}
