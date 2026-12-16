import { expect, test } from '@playwright/test';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { freeId, idsOf, instantiate } from '../src/lib/symbols/instantiate';
import { CATEGORIES, DESIGN_MODULE, searchSymbols, SYMBOLS, symbolById, type SymbolSpec } from '../src/lib/symbols/manifest';
import { DEMO_FIXTURE, demoStation, PLACED_FIXTURE, placedEverySymbol, SYMBOL_DIR, sourceOf } from './symbols';

function symbol(id: string): SymbolSpec {
  const found = symbolById(id);
  if (!found) throw new Error(id);
  return found;
}

const pump = symbol('pump-centrifugal');
const pumpSource = sourceOf(pump);

function filesOnDisk(): string[] {
  return readdirSync(SYMBOL_DIR, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .flatMap((d) => readdirSync(join(SYMBOL_DIR, d.name)).map((f) => `${d.name}/${f}`))
    .sort();
}

function openingTagOf(source: string, id: string): string {
  return new RegExp(`<[a-z]+[^>]*\\sid="${id}"[^>]*>`, 'i').exec(source)?.[0] ?? '';
}

function attributesOf(tag: string): Record<string, string> {
  return Object.fromEntries([...tag.matchAll(/\s([\w:-]+)="([^"]*)"/g)].map((m) => [m[1], m[2]]));
}

test('REQ-VIS-032: the manifest and the files agree: every symbol has its file, every file its symbol, and every part, text, and id is there', () => {
  const listed = SYMBOLS.map((s) => `${s.category}/${s.id}.svg`).sort();
  expect(filesOnDisk()).toEqual(listed);
  expect(new Set(SYMBOLS.map((s) => s.id)).size).toBe(SYMBOLS.length);
  for (const s of SYMBOLS) {
    const source = sourceOf(s);
    expect(Object.keys(CATEGORIES)).toContain(s.category);
    expect(source.trimStart().startsWith(`<g id="${s.id}" `), s.id).toBe(true);
    for (const id of idsOf(source)) expect(id === s.id || id.startsWith(`${s.id}-`), `${s.id}: ${id}`).toBe(true);
    for (const slot of s.slots) for (const part of slot.parts) expect(openingTagOf(source, `${s.id}-${part.part}`), `${s.id} ${part.part}`).not.toBe('');
    for (const text of s.texts) expect(openingTagOf(source, `${s.id}-${text}`), `${s.id} ${text}`).toMatch(/^<text /);
    expect(s.keywords.length, s.id).toBeGreaterThan(1);
  }
});

test('REQ-VIS-032: every symbol keeps the design rules: a cell on the 10-unit grid, ports on its edge and the grid, ink outlines, no bindings, no hue but the alarm marks', () => {
  const alarmFills = new Set(['#d32f2f', '#ef7d00', '#f2c200', '#7c55d0', '#ffffff', '#1c2127']);
  for (const s of SYMBOLS) {
    const source = sourceOf(s);
    const root = attributesOf(openingTagOf(source, s.id));
    expect(root, s.id).toMatchObject({ fill: 'none', stroke: 'currentColor', 'stroke-linejoin': 'round', 'stroke-linecap': 'round' });
    expect(root.transform, s.id).toBeUndefined();
    expect(s.size.width % DESIGN_MODULE + (s.size.height % DESIGN_MODULE), s.id).toBe(0);
    for (const p of s.ports) {
      expect(p.x % DESIGN_MODULE + (p.y % DESIGN_MODULE), `${s.id} ${p.name}`).toBe(0);
      const edge = { west: p.x === 0, east: p.x === s.size.width, north: p.y === 0, south: p.y === s.size.height }[p.direction];
      expect(edge, `${s.id} ${p.name} lies on its ${p.direction} edge`).toBe(true);
    }
    expect(source, s.id).not.toMatch(/data-iron-|gradient|<use|href=|class=/i);
    const colours = [...source.matchAll(/#[0-9a-f]{3,6}\b/gi)].map((m) => m[0].toLowerCase());
    for (const colour of colours) expect(s.id.startsWith('alarm-') && alarmFills.has(colour), `${s.id} paints ${colour}`).toBe(true);
    for (const url of source.matchAll(/url\(#([^)]+)\)/g)) expect(idsOf(source), s.id).toContain(url[1]);
  }
});

test('REQ-VIS-032: the alarm marks are the shell\'s: the shapes of PriorityMark at three times its size, in the priority tones of app.css', () => {
  const css = readFileSync(resolve('src/app.css'), 'utf8');
  const mark = readFileSync(resolve('src/lib/PriorityMark.svelte'), 'utf8');
  const token = (name: string) => new RegExp(`--${name}:\\s*(#[0-9a-f]+)`, 'i').exec(css)?.[1].toLowerCase();
  const shapes = [...mark.matchAll(/<(polygon points="[^"]+"|rect [^/]+|circle [^/]+)\s*\/>/g)].map((m) => m[1]);
  const tripled = (shape: string) => shape.replace(/\d+(\.\d+)?/g, (n) => String(Math.round(Number(n) * 30) / 10)).trim();
  for (const priority of [1, 2, 3, 4]) {
    const source = sourceOf(symbol(`alarm-p${priority}`));
    expect(attributesOf(openingTagOf(source, `alarm-p${priority}-mark`)).fill).toBe(token(`p${priority}`));
    expect(source).toContain(`fill="${token(`on-p${priority}`)}">${priority}</text>`);
    expect(source.replace(/\s+/g, ' ')).toContain(`<${tripled(shapes[priority - 1])}/>`);
  }
});

test('REQ-VIS-028: an instance renames every id under its own prefix, keeps its url references, and is placed by one transform', () => {
  const tank = symbol('tank-horizontal');
  const placed = instantiate(tank, sourceOf(tank), { id: 'T101', x: 200, y: 100, bind: { level: { tag: 'station.tank_level' } } });
  expect(placed.ids.sort()).toEqual(['T101', 'T101-clip', 'T101-level']);
  expect(placed.fragment).toContain('clip-path="url(#T101-clip)"');
  expect(placed.fragment).not.toContain('tank-horizontal');
  expect(attributesOf(openingTagOf(placed.fragment, 'T101')).transform).toBe('translate(200 100)');
  expect(placed.fragment.split('\n')[0]).toMatch(/^<g id="T101" /);
  const taken = new Set(placed.ids);
  expect(freeId(tank, sourceOf(tank), taken, 'T101')).toBe('T101-2');
  expect(freeId(tank, sourceOf(tank), new Set(['T101-level']), 'T101')).toBe('T101-2');
  expect(freeId(tank, sourceOf(tank), new Set(['T101-levelx']), 'T101')).toBe('T101');
  expect(() => instantiate(tank, sourceOf(tank), { id: '1bad', x: 0, y: 0 })).toThrow(/cannot be an id/);
});

test('REQ-VIS-032: an instance writes exactly the attributes its manifest promises, per slot, with the tag, and drops an optional part left unbound', () => {
  const bound = instantiate(pump, pumpSource, { id: 'P101', x: 0, y: 0, bind: { state: { tag: 'pump_1.running' }, fault: { tag: 'pump_1.fault' } } });
  const body = attributesOf(openingTagOf(bound.fragment, 'P101-body'));
  const fault = attributesOf(openingTagOf(bound.fragment, 'P101-fault'));
  const promised = (slot: string) => Object.assign({}, ...(pump.slots.find((s) => s.name === slot)?.parts.map((p) => p.attributes) ?? []));
  expect(body).toMatchObject({ 'data-iron-tag': 'pump_1.running', ...promised('state') });
  expect(fault).toMatchObject({ 'data-iron-tag': 'pump_1.fault', ...promised('fault') });
  const written = (attributes: Record<string, string>) => Object.keys(attributes).filter((k) => k.startsWith('data-iron-')).sort();
  expect(written(body)).toEqual(['data-iron-class-false', 'data-iron-class-true', 'data-iron-tag']);
  expect(written(fault)).toEqual(['data-iron-class-true', 'data-iron-tag', 'data-iron-visible-true']);
  const bare = instantiate(pump, pumpSource, { id: 'P102', x: 0, y: 0 });
  expect(bare.ids.sort()).toEqual(['P102', 'P102-body']);
  expect(bare.fragment).not.toContain('data-iron-');
  expect(bare.fragment).not.toMatch(/\n\s*\n/);
  const button = symbol('command-button');
  const stop = instantiate(button, sourceOf(button), {
    id: 'stop',
    x: 0,
    y: 0,
    bind: { command: { tag: 'pump_1.run', attributes: { 'data-iron-command-value': 'false' } } },
    texts: { label: 'STOP & <hold>' },
  });
  expect(attributesOf(openingTagOf(stop.fragment, 'stop-command'))).toMatchObject({ 'data-iron-command': 'pump_1.run', 'data-iron-command-value': 'false' });
  expect(stop.fragment).toContain('>STOP &amp; &lt;hold&gt;</text>');
  expect(stop.fragment).not.toContain('data-iron-tag');
});

test('REQ-VIS-032: an instance refuses a slot, an attribute, or a text its manifest does not offer', () => {
  expect(() => instantiate(pump, pumpSource, { id: 'p', x: 0, y: 0, bind: { level: { tag: 'a.b' } } })).toThrow(/no slot 'level'/);
  expect(() => instantiate(pump, pumpSource, { id: 'p', x: 0, y: 0, bind: { state: { tag: 'a.b', attributes: { 'data-iron-format': '%d' } } } })).toThrow(/does not write data-iron-format/);
  expect(() => instantiate(pump, pumpSource, { id: 'p', x: 0, y: 0, texts: { label: 'x' } })).toThrow(/no text 'label'/);
  expect(() => instantiate(pump, pumpSource, { id: 'p', x: 0, y: 0, width: 0 })).toThrow(/positive/);
});

test('a placed symbol is scaled to its size and turned in quarter turns, and its ports follow on the page grid', () => {
  const valve = symbol('valve-three-way');
  const source = sourceOf(valve);
  const big = instantiate(valve, source, { id: 'v', x: 100, y: 40, width: 120, height: 120 });
  expect(attributesOf(openingTagOf(big.fragment, 'v')).transform).toBe('translate(100 40) scale(2)');
  expect(big.ports).toEqual([
    { name: 'inlet', x: 100, y: 100, direction: 'west' },
    { name: 'outlet', x: 220, y: 100, direction: 'east' },
    { name: 'branch', x: 160, y: 160, direction: 'south' },
  ]);
  const turned = instantiate(valve, source, { id: 'v', x: 100, y: 40, rotate: 90 });
  expect(attributesOf(openingTagOf(turned.fragment, 'v')).transform).toBe('translate(160 40) rotate(90)');
  expect(turned.ports).toEqual([
    { name: 'inlet', x: 130, y: 40, direction: 'north' },
    { name: 'outlet', x: 130, y: 100, direction: 'south' },
    { name: 'branch', x: 100, y: 70, direction: 'west' },
  ]);
  const pipe = symbol('pipe-straight');
  const run = instantiate(pipe, sourceOf(pipe), { id: 'run', x: 0, y: 100, width: 20, height: 150, rotate: 270 });
  expect(attributesOf(openingTagOf(run.fragment, 'run')).transform).toBe('translate(0 250) rotate(270) scale(2.5 1)');
  expect(run.ports.map((p) => [p.x, p.y, p.direction])).toEqual([
    [10, 250, 'south'],
    [10, 100, 'north'],
  ]);
});

test('the library is found by the words an automation engineer types', () => {
  const ids = (q: string) => searchSymbols(q).map((s) => s.id);
  expect(ids('pump')).toEqual(['pump-centrifugal', 'pump-positive-displacement']);
  expect(ids('MOV')).toEqual(['valve-motorized']);
  expect(ids('vfd')).toEqual(['vfd']);
  expect(ids('valve control')).toEqual(['valve-control']);
  expect(ids('pump valve')).toEqual([]);
  expect(ids('PI')).toContain('instrument-field');
});

test('REQ-VIS-032: the checked-in placed fixtures are what the library places today', () => {
  for (const [file, text] of [
    [PLACED_FIXTURE, placedEverySymbol()],
    [DEMO_FIXTURE, demoStation()],
  ]) {
    if (process.env.IRON_WRITE_SYMBOL_FIXTURES) writeFileSync(file, text);
    expect(readFileSync(file, 'utf8'), `${file} is stale: run with IRON_WRITE_SYMBOL_FIXTURES=1`).toBe(text);
  }
});
