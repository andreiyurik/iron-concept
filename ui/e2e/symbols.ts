import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { freeId, instantiate, type Placement, type SlotBinding } from '../src/lib/symbols/instantiate';
import { CATEGORIES, SYMBOLS, symbolById, type SymbolSpec, type TagKind } from '../src/lib/symbols/manifest';

export const SYMBOL_DIR = resolve('src/lib/symbols');
export const PLACED_FIXTURE = resolve('e2e/fixtures/symbols-placed.svg');
export const SINGLE_FIXTURE = resolve('e2e/fixtures/symbols-single-slot.svg');
export const DEMO_FIXTURE = resolve('e2e/fixtures/symbols-demo.svg');

export function sourceOf(spec: SymbolSpec): string {
  return readFileSync(resolve(SYMBOL_DIR, spec.category, `${spec.id}.svg`), 'utf8');
}

function spec(id: string): SymbolSpec {
  const found = symbolById(id);
  if (!found) throw new Error(`no symbol ${id}`);
  return found;
}

function escapeText(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;');
}

export function mimic(title: string, width: number, height: number, fragments: string[]): string {
  const body = fragments.map((f) => `  ${f.replace(/\n/g, '\n  ')}`).join('\n');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">\n  <title>${escapeText(title)}</title>\n${body}\n</svg>\n`;
}

export type Bindings = Record<string, string>;

function bindAll(s: SymbolSpec, byName: Bindings, byKind: Record<TagKind, string>): Record<string, SlotBinding> {
  return Object.fromEntries(s.slots.map((slot) => [slot.name, slotBinding(slot.kind, byName[slot.name] ?? byKind[slot.kind])]));
}

const STATION_TAGS: Record<TagKind, string> = { bool: 'pump_1.running', numeric: 'station.tank_level', command: 'pump_1.run' };
const COMMAND_VALUE = { 'data-iron-command-value': 'true' };

export function slotBinding(kind: TagKind, tag: string): SlotBinding {
  return kind === 'command' ? { tag, attributes: COMMAND_VALUE } : { tag };
}

export function placedEverySymbol(): string {
  const columns = 8;
  const pitch = 140;
  const taken = new Set<string>();
  const fragments = SYMBOLS.map((s, i) => {
    const placement: Placement = {
      id: `placed-${s.id}`,
      x: 20 + (i % columns) * pitch,
      y: 20 + Math.floor(i / columns) * pitch,
      bind: bindAll(s, { fault: 'pump_1.fault', active: 'pump_1.fault' }, STATION_TAGS),
    };
    const placed = instantiate(s, sourceOf(s), placement, taken);
    for (const used of placed.ids) taken.add(used);
    return placed.fragment;
  });
  const rows = Math.ceil(SYMBOLS.length / columns);
  return mimic('Every library symbol, placed with its slots bound', columns * pitch + 20, rows * pitch + 20, fragments);
}

interface Part {
  symbol: string;
  at: [number, number];
  size?: [number, number];
  rotate?: Placement['rotate'];
  bind?: Record<string, string | SlotBinding>;
  texts?: Record<string, string>;
}

function placeAll(parts: Part[]): string[] {
  const taken = new Set<string>();
  return parts.map((p) => {
    const s = spec(p.symbol);
    const source = sourceOf(s);
    const id = freeId(s, source, taken);
    const bind = Object.fromEntries(Object.entries(p.bind ?? {}).map(([slot, b]) => [slot, typeof b === 'string' ? { tag: b } : b]));
    const placed = instantiate(s, source, { id, x: p.at[0], y: p.at[1], width: p.size?.[0], height: p.size?.[1], rotate: p.rotate, bind, texts: p.texts }, taken);
    for (const used of placed.ids) taken.add(used);
    return placed.fragment;
  });
}

function pipe(from: [number, number], to: [number, number]): Part {
  const [x1, y1] = from;
  const [x2, y2] = to;
  if (y1 === y2) return { symbol: 'pipe-straight', at: [Math.min(x1, x2), y1 - 10], size: [Math.abs(x2 - x1), 20] };
  return { symbol: 'pipe-straight', at: [x1 - 10, Math.min(y1, y2)], size: [20, Math.abs(y2 - y1)], rotate: 90 };
}

const running = 'pump_1.running';

export const DEMO_PARTS: Part[] = [
  { symbol: 'label', at: [20, 112], texts: { text: 'FROM INTAKE' } },
  { symbol: 'flow-arrow', at: [20, 90] },
  pipe([60, 100], [80, 100]),
  { symbol: 'valve-motorized', at: [80, 70] },
  { symbol: 'label', at: [84, 46], texts: { text: 'XV-100' } },
  pipe([140, 100], [150, 100]),
  { symbol: 'pipe-elbow', at: [150, 80] },
  pipe([170, 120], [170, 140]),
  { symbol: 'tank-vertical', at: [130, 140], bind: { level: 'station.tank_level' } },
  { symbol: 'label', at: [30, 156], texts: { text: 'T-101' } },
  { symbol: 'value-box', at: [30, 180], bind: { value: { tag: 'station.tank_level', attributes: { 'data-iron-format': '%.0f' } } }, texts: { label: 'LT-101 level', unit: '%' } },
  { symbol: 'level-bar', at: [220, 150], bind: { level: 'station.tank_level' } },
  pipe([170, 260], [170, 280]),
  { symbol: 'pipe-elbow', at: [150, 280], rotate: 180 },
  pipe([190, 300], [210, 300]),
  { symbol: 'valve-gate', at: [210, 270] },
  { symbol: 'label', at: [214, 324], texts: { text: 'HV-101' } },
  pipe([270, 300], [290, 300]),
  { symbol: 'pump-centrifugal', at: [290, 270], bind: { state: running, fault: 'pump_1.fault' } },
  { symbol: 'label', at: [296, 332], texts: { text: 'P-101' } },
  { symbol: 'alarm-p1', at: [356, 300], bind: { active: 'pump_1.fault' } },
  { symbol: 'value-box', at: [290, 360], bind: { value: 'pump_1.motor_current' }, texts: { label: 'IT-101 motor', unit: 'A' } },
  pipe([350, 280], [390, 280]),
  { symbol: 'valve-check', at: [390, 250] },
  pipe([450, 280], [470, 280]),
  { symbol: 'valve-gate', at: [470, 250] },
  { symbol: 'label', at: [474, 324], texts: { text: 'HV-102' } },
  pipe([530, 280], [570, 280]),
  { symbol: 'flow-arrow', at: [570, 270] },
  pipe([610, 280], [680, 280]),
  { symbol: 'off-page-connector', at: [680, 270], texts: { label: 'TO NETWORK' } },
  { symbol: 'instrument-shared', at: [560, 160], texts: { code: 'PI', loop: '101' } },
  { symbol: 'value-box', at: [630, 170], bind: { value: 'station.discharge_pressure' }, texts: { label: 'PT-101 discharge', unit: 'bar' } },
  { symbol: 'instrument-shared', at: [560, 80], texts: { code: 'FI', loop: '101' } },
  { symbol: 'value-box', at: [630, 90], bind: { value: { tag: 'station.flow', attributes: { 'data-iron-format': '%.0f' } } }, texts: { label: 'FT-101 flow', unit: 'm³/h' } },
  { symbol: 'status-lamp', at: [300, 40], bind: { state: running } },
  { symbol: 'label', at: [346, 50], texts: { text: 'P-101 running' } },
  { symbol: 'command-button', at: [300, 100], bind: { command: { tag: 'pump_1.run', attributes: COMMAND_VALUE } }, texts: { label: 'RUN' } },
  { symbol: 'command-button', at: [390, 100], bind: { command: { tag: 'pump_1.run', attributes: { 'data-iron-command-value': 'false' } } }, texts: { label: 'STOP' } },
];

export function demoStation(): string {
  return mimic('Pump station, drawn from the symbol library', 800, 440, placeAll(DEMO_PARTS));
}

export const SHEET_TAGS = `sheet:
  flag_false: { source: "sim://step:false:false:0s", type: bool }
  flag_true: { source: "sim://step:true:true:0s", type: bool }
  level: { source: "sim://step:62:62:0s", type: float64, unit: "%", range: [0, 100] }
  value: { source: "sim://step:4.2:4.2:0s", type: float64, unit: "%", range: [0, 100] }
  bad: { derived: "sheet.value / 0", type: float64, unit: "%", range: [0, 100] }
  bad_flag: { derived: "sheet.value / 0 > 1", type: bool }
`;

export const SHEET_STATES = ['off', 'on', 'fault', 'no value'] as const;
type SheetState = (typeof SHEET_STATES)[number];

function sheetBindings(s: SymbolSpec, state: SheetState): Record<string, SlotBinding> {
  const flag = (on: boolean) => (state === 'no value' ? 'sheet.bad_flag' : on ? 'sheet.flag_true' : 'sheet.flag_false');
  const byName: Record<string, string> = {
    state: flag(state === 'on'),
    fault: flag(state === 'fault'),
    active: flag(state !== 'off'),
    mode: flag(state === 'on'),
    flow: flag(state === 'on'),
  };
  const numeric = state === 'no value' ? 'sheet.bad' : state === 'off' ? 'sheet.value' : 'sheet.level';
  const tag = (kind: TagKind, name: string) => (kind === 'command' ? 'pump_1.run' : kind === 'numeric' ? numeric : byName[name]);
  return Object.fromEntries(s.slots.map((slot) => [slot.name, slotBinding(slot.kind, tag(slot.kind, slot.name))]));
}

export function contactSheet(width: number): string {
  const scales = [0.8, 1.6];
  const gap = 12;
  const fragments: string[] = [];
  const taken = new Set<string>();
  const text = (tx: number, ty: number, size: number, weight: number, value: string) =>
    `<text x="${tx}" y="${ty}" font-size="${size}" font-weight="${weight}" fill="currentColor">${escapeText(value)}</text>`;
  let x = 0;
  let y = 0;
  let row = 0;
  let category = '';
  const newline = () => {
    y += row;
    x = 0;
    row = 0;
  };
  for (const s of SYMBOLS) {
    const source = sourceOf(s);
    if (s.category !== category) {
      newline();
      category = s.category;
      fragments.push(text(0, y + 30, 18, 700, CATEGORIES[s.category]));
      y += 44;
    }
    const tallest = s.size.height * scales[scales.length - 1];
    const cardWidth = scales.reduce((sum, k) => sum + SHEET_STATES.length * (s.size.width * k + gap), 0) + gap;
    if (x > 0 && x + cardWidth > width) newline();
    fragments.push(text(x, y + 12, 12, 700, s.name));
    const bottom = y + 22 + tallest;
    let left = x;
    for (const k of scales) {
      SHEET_STATES.forEach((state) => {
        const id = freeId(s, source, taken, `${s.id}-${k * 10}-${state.replace(' ', '-')}`);
        const placed = instantiate(s, source, {
          id,
          x: left,
          y: bottom - s.size.height * k,
          width: s.size.width * k,
          height: s.size.height * k,
          bind: sheetBindings(s, state),
        }, taken);
        for (const used of placed.ids) taken.add(used);
        fragments.push(placed.fragment);
        if (k === scales[scales.length - 1]) fragments.push(text(left, bottom + 13, 10, 400, state));
        left += s.size.width * k + gap;
      });
      left += gap;
    }
    row = Math.max(row, tallest + 52);
    x += cardWidth + 28;
  }
  newline();
  return mimic('The symbol library: off, on, fault, and no value, at 48 and 96 per 60 units', width, y, fragments);
}

export interface SlotCase {
  name: string;
  bind: Record<string, SlotBinding>;
}

export function slotCases(s: SymbolSpec): SlotCase[] {
  const binding = (kind: TagKind) => slotBinding(kind, STATION_TAGS[kind]);
  const bound = (names: string[]) => Object.fromEntries(s.slots.filter((slot) => names.includes(slot.name)).map((slot) => [slot.name, binding(slot.kind)]));
  const all = s.slots.map((slot) => slot.name);
  return [
    ...s.slots.map((slot) => ({ name: `${s.id} ${slot.name} alone`, bind: bound([slot.name]) })),
    ...s.slots.filter((slot) => slot.optional).map((slot) => ({ name: `${s.id} without ${slot.name}`, bind: bound(all.filter((n) => n !== slot.name)) })),
  ];
}

const SINGLE_SLOT_SYMBOLS = ['pump-centrifugal', 'tank-horizontal', 'value-box', 'command-button', 'alarm-p1'];

export function singleSlotSheet(): string {
  const taken = new Set<string>();
  const fragments = SINGLE_SLOT_SYMBOLS.flatMap((id) => {
    const s = spec(id);
    return slotCases(s).map((c) => {
      const placed = instantiate(s, sourceOf(s), { id: freeId(s, sourceOf(s), taken), x: 0, y: 0, bind: c.bind }, taken);
      for (const used of placed.ids) taken.add(used);
      return placed.fragment;
    });
  });
  return mimic('Single-slot instances', 160, 160, fragments);
}
