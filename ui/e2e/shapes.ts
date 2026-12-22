import { readFileSync } from 'node:fs';
import type { Node } from '../src/lib/editor/model';
import { sourceTree, type SourceElement } from '../src/lib/editor/source';
import { IDENTITY } from '../src/lib/editor/geometry';
import { definitions, inheritedAt, pastePlan } from '../src/lib/editor/paste';
import { deletePlan, docOf, duplicatePlan, groupPlan, orderPlan, ungroupPlan, type Doc, type Planned } from '../src/lib/editor/structure';
import { additionChanges, changeEdits, COMMAND, COMMAND_VALUE, removalChanges, TAG, unbindChanges, type Change } from '../src/lib/editor/bindings';
import { commandButton, layoutOf, shapeElement, tagElement } from '../src/lib/editor/create';
import { exactPlan } from '../src/lib/editor/exactplan';
import type { CommandDefinition, TagInfo } from '../src/lib/types';

export const PUMP_STATION = readFileSync('../examples/pump_station/config/mimics/pump_station.svg', 'utf8');

export function tree(text: string): Node {
  const source = sourceTree(text);
  if (!source) throw new Error('no element');
  const read = (at: SourceElement, path: number[]): Node => ({
    name: at.name,
    attributes: Object.fromEntries(at.attributes.map((a) => [a.name, text.slice(a.value.start, a.value.end)])),
    children: at.children.map((c, i) => read(c, [...path, i])),
    path,
    text: '',
  });
  return read(source, []);
}

export function doc(text: string): Doc {
  return docOf(tree(text), text) as Doc;
}

const TRICKY = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <title>T</title>
  <!-- lead comment -->
  <rect id="a" x="1" y="1" width="4" height="4"/>

  <g id="only">
    <circle cx="5" cy="5" r="1"/>
  </g>
  <g id="pair"><rect x="2" y="2" width="1" height="1"/> <rect x="3" y="3" width="1" height="1"/></g>
\t<g id="tabbed" transform="translate(4 5)" fill="#123456">
\t\t<rect x="0" y="0" width="2" height="2"/>
\t\t<!-- inside -->
\t\t<text x="1" y="1">t &amp; u</text>
\t</g>
  <g id="empty"/>

  <rect id="z" x="9" y="9" width="1" height="1"/>
  <!-- trailing comment -->
</svg>
`;

const MIXED = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <text id="label" x="1" y="9">Tank <tspan id="ts">A</tspan> end, Grüße 🔧 <tspan>B</tspan>&amp; <!-- c --> tail</text>
  <text x="2" y="20"><tspan>only</tspan></text>
  <g><text x="3" y="30">x<tspan>y</tspan>z</text></g>
</svg>
`;

export const SHAPES: [string, string][] = [
  ['text with tspans and character data around them', MIXED],
  ['the pump station', PUMP_STATION],
  ['comments, blank lines, shared lines, tabs', TRICKY],
  ['the same with CRLF line breaks', TRICKY.replace(/\n/g, '\r\n')],
  ['one line', TRICKY.replace(/\n\s*/g, '')],
];

function paths(node: Node): number[][] {
  return node.children.flatMap((c) => [c.path, ...paths(c)]);
}

export function operations(d: Doc): [string, Planned][] {
  const all = paths(d.root).filter((p) => d.root.children[p[0]]?.name !== 'title');
  const groups = all.filter((p) => {
    let n: Node | undefined = d.root;
    for (const i of p) n = n?.children[i];
    return n?.name === 'g';
  });
  const childrenOf = (p: number[]) => {
    let n: Node | undefined = d.root;
    for (const i of p) n = n?.children[i];
    return (n?.children ?? []).map((c) => c.path);
  };
  const step = () => ({ dx: 10, dy: 10 });
  const out: [string, Planned][] = [];
  for (const p of all) {
    const at = `/${p.join('/')}`;
    out.push([`delete ${at}`, deletePlan(d, [p])]);
    out.push([`duplicate ${at}`, duplicatePlan(d, [p], step)]);
    for (const how of ['front', 'forward', 'backward', 'back'] as const) out.push([`${how} ${at}`, orderPlan(d, [p], how)]);
    out.push([`group ${at}`, groupPlan(d, [p])]);
    const n = tree(d.text);
    let node: Node | undefined = n;
    for (const i of p) node = node?.children[i];
    const fragment = d.text.slice(...span(d, p));
    const clip = { mimic: 'm', pastes: 0, items: [{ fragment, node: node as Node, box: { x: 0, y: 0, width: 1, height: 1 }, parent: IDENTITY, inherited: inheritedAt(d.root, p.slice(0, -1)) }], ...definitions(d, [fragment]) };
    if (node) out.push([`paste ${at} at the top`, pastePlan(d, clip, [{ dx: 3, dy: 4 }], [])]);
    if (node && p.length > 1) out.push([`paste ${at} into its group`, pastePlan(d, clip, [{ dx: 3, dy: 4 }], p.slice(0, -1))]);
  }
  for (const g of groups) {
    out.push([`ungroup /${g.join('/')}`, ungroupPlan(d, g)]);
    out.push([`delete every child of /${g.join('/')}`, deletePlan(d, childrenOf(g))]);
    out.push([`group every child of /${g.join('/')}`, groupPlan(d, childrenOf(g))]);
  }
  out.push(['delete everything', deletePlan(d, all.filter((p) => p.length === 1))]);
  out.push(['group everything', groupPlan(d, all.filter((p) => p.length === 1))]);
  return out;
}

function span(d: Doc, p: number[]): [number, number] {
  let at: SourceElement | undefined = d.source;
  for (const i of p) at = at?.children[i];
  return at ? [at.span.start, at.span.end] : [0, 0];
}

export const TAGS: TagInfo[] = [
  { path: 'pump_1.running', area: 'pump_1', type: 'bool', unit: null, description: null, range: null, decimals: null, origin: 'source', alarms: [] },
  { path: 'station.discharge_pressure', area: 'station', type: 'float32', unit: 'bar', description: null, range: [0, 10], decimals: 2, origin: 'source', alarms: [] },
  { path: 'station.flow', area: 'station', type: 'uint16', unit: 'm³/h', description: null, range: [0, 120], decimals: 0, origin: 'source', alarms: [] },
];

export const RUN: CommandDefinition = {
  command: 'pump_1.run',
  type: 'bool',
  unit: null,
  description: null,
  requires_role: 'operator',
  allowed: true,
  requires_confirm: true,
  cooldown_ms: null,
  limits: null,
  max_step: null,
  feedback_tag: null,
  feedback_timeout_ms: null,
  feedback_tolerance: null,
  ttl_ms: 10_000,
  protection: null,
  rules: [],
};

export function bindingOperations(d: Doc): [string, Planned][] {
  const out: [string, Planned][] = [];
  const all = paths(d.root).filter((p) => d.root.children[p[0]]?.name !== 'title' && d.root.children[p[0]]?.name !== 'defs');
  const at = (p: number[]) => {
    let n: Node | undefined = d.root;
    for (const i of p) n = n?.children[i];
    return n as Node;
  };
  const plan = (name: string, p: number[], changes: Change[]) => out.push([`${name} /${p.join('/')}`, exactPlan(d, name, changeEdits([at(p)], changes), [p])]);
  for (const p of all) {
    const node = at(p);
    plan('bind', p, [[TAG, 'pump_1.running']]);
    plan('unbind', p, unbindChanges(node));
    for (const effect of ['class', 'animate', 'visible', 'format', 'fill', 'color-map', 'command'] as const) {
      plan(`remove ${effect}`, p, removalChanges(effect));
      plan(`add ${effect}`, p, [[TAG, 'station.flow'], ...additionChanges(effect, TAGS[2], 'station.flow')]);
    }
    plan('command', p, [
      [COMMAND, 'pump_1.run'],
      [COMMAND_VALUE, 'false'],
    ]);
    plan('style', p, [
      ['fill', 'currentColor'],
      ['stroke', null],
      ['stroke-width', '2'],
    ]);
    plan('restyle every paint', p, Object.keys(node.attributes).filter((a) => a !== 'id').map((a): Change => [a, null]));
    if ((node.name === 'text' || node.name === 'tspan') && node.children.length === 0)
      out.push([`text /${p.join('/')}`, exactPlan(d, 'text', [{ op: 'set', element: p, text: 'A & <B>' }], [p])]);
  }
  const layout = layoutOf(d, 10);
  const top = d.root.children.length;
  const add = (name: string, fragment: string) => out.push([name, exactPlan(d, name, [{ op: 'add', parent: [], index: top, fragment }], [[top]])]);
  for (const tag of TAGS) add(`create from ${tag.path}`, tagElement(tag, { x: 40, y: 40 }, layout).fragment);
  add('create a button', commandButton(RUN, 'true', { x: 10, y: 10 }, layout).fragment);
  for (const shape of ['text', 'rect', 'ellipse', 'line'] as const) add(`insert ${shape}`, shapeElement(shape, { x: 10, y: 20, width: 30, height: 40 }, layout).fragment);
  return out;
}
