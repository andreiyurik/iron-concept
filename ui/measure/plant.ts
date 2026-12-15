import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const NUMBERS = 40;
export const SWITCHES = 10;
export const PAGE = [1600, 900] as const;
export const DRAGGED = 'dragged';

function tags(scanRate: string): string {
  const numbers = Array.from({ length: NUMBERS }, (_, i) => `  v${i}:\n    source: "sim://sine:0:100:${4 + (i % 7)}s"\n    type: float32\n    unit: "%"\n    range: [0, 100]\n    scan_rate: ${scanRate}\n`);
  const switches = Array.from({ length: SWITCHES }, (_, i) => `  s${i}:\n    source: "sim://cycle:${500 + i * 100}ms:false:true"\n    type: bool\n    scan_rate: ${scanRate}\n`);
  return `plant:\n${[...numbers, ...switches].join('\n')}`;
}

interface Grid {
  columns: number;
  width: number;
  height: number;
}

function gridOf(elements: number): Grid {
  const columns = Math.ceil(Math.sqrt((elements * PAGE[0]) / PAGE[1]));
  const rows = Math.ceil(elements / columns);
  return { columns, width: PAGE[0] / columns, height: PAGE[1] / rows };
}

function round(value: number): number {
  return Math.round(value * 10) / 10;
}

function element(i: number, grid: Grid): string {
  const x = round((i % grid.columns) * grid.width + grid.width * 0.15);
  const y = round(Math.floor(i / grid.columns) * grid.height + grid.height * 0.2);
  const number = `plant.v${i % NUMBERS}`;
  if (i % 3 === 0) {
    const size = round(Math.min(12, grid.height * 0.5));
    return `  <text data-iron-tag="${number}" data-iron-format="%.0f" x="${x}" y="${round(y + size)}" font-size="${size}">--</text>`;
  }
  if (i % 3 === 1) {
    return `  <rect data-iron-tag="${number}" data-iron-color-map="0:#2563eb 50:#16a34a 100:#dc2626" x="${x}" y="${y}" width="${round(grid.width * 0.7)}" height="${round(grid.height * 0.6)}"/>`;
  }
  const r = round(Math.min(grid.width, grid.height) * 0.3);
  return `  <circle data-iron-tag="plant.s${i % SWITCHES}" data-iron-class-true="fill-green-500" data-iron-class-false="fill-gray-400" cx="${round(x + r)}" cy="${round(y + r)}" r="${r}" fill="#9ca3af"/>`;
}

export function mimic(elements: number): string {
  const grid = gridOf(elements);
  const body = Array.from({ length: elements - 1 }, (_, i) => element(i, grid));
  const dragged = `  <circle id="${DRAGGED}" data-iron-tag="plant.s0" data-iron-class-true="fill-green-500" data-iron-class-false="fill-gray-400" cx="800" cy="450" r="24" fill="#9ca3af" stroke="#374151"/>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${PAGE[0]} ${PAGE[1]}" font-family="sans-serif">\n  <title>Plant of ${elements}</title>\n${[...body, dragged].join('\n')}\n</svg>\n`;
}

export function plantProject(elements: number, scanRate: string): string {
  const project = join(mkdtempSync(join(tmpdir(), `iron-measure-${elements}-`)), 'plant');
  mkdirSync(join(project, 'config/tags'), { recursive: true });
  mkdirSync(join(project, 'config/mimics'), { recursive: true });
  writeFileSync(join(project, 'config/tags/plant.yaml'), tags(scanRate));
  writeFileSync(join(project, 'config/mimics/plant.svg'), mimic(elements));
  return project;
}
