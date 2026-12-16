export interface PagePreset {
  label: string;
  width: number;
  height: number;
}

export const PRESETS: PagePreset[] = [
  { label: 'HD screen', width: 1280, height: 720 },
  { label: 'Full HD screen', width: 1920, height: 1080 },
  { label: '4:3 panel', width: 1024, height: 768 },
  { label: 'Wide strip', width: 640, height: 320 },
];

export const DEFAULT_PRESET = PRESETS[0];

const NAME = /^[a-z][a-z0-9_]*$/;
const MOST_SIDE = 100_000;

export function nameProblem(name: string, taken: string[]): string | null {
  if (name === '') return 'Give the mimic a name: it is the screen’s address, #/mimics/<name>.';
  if (!NAME.test(name)) return 'A name starts with a lowercase letter and holds only lowercase letters, digits, and _ (as pump_station).';
  if (taken.includes(name)) return `config/mimics/${name}.svg already exists: open it, or choose another name.`;
  return null;
}

export function suggestedName(areas: string[], taken: string[]): string {
  const base = areas.find((a) => NAME.test(a)) ?? 'overview';
  if (!taken.includes(base)) return base;
  let n = 2;
  while (taken.includes(`${base}_${n}`)) n++;
  return `${base}_${n}`;
}

export function sideProblem(text: string): string | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return `a whole number of user units from 1 to ${MOST_SIDE}`;
  const value = Number(trimmed);
  return value >= 1 && value <= MOST_SIDE ? null : `a whole number of user units from 1 to ${MOST_SIDE}`;
}
