import { expect, test } from '@playwright/test';
import type { Node } from '../src/lib/editor/model';
import { rootSourceBox, sourceBoxes, transformMatrix } from '../src/lib/editor/sourcebox';

function node(name: string, attributes: Record<string, string>, children: Node[] = [], text = ''): Node {
  return { name, attributes, children, path: [], text };
}

function page(...children: Node[]): Node {
  const place = (n: Node, path: number[]): Node => ({ ...n, path, children: n.children.map((c, i) => place(c, [...path, i])) });
  return place(node('svg', { 'font-size': '14' }, children), []);
}

test('req_vis_031_source_box_of_shapes: a rect, circle, ellipse, and line are their geometry attributes', () => {
  const root = page(
    node('rect', { x: '10', y: '20', width: '30', height: '40' }),
    node('circle', { cx: '50', cy: '50', r: '5' }),
    node('ellipse', { cx: '10', cy: '10', rx: '4', ry: '2' }),
    node('line', { x1: '30', y1: '5', x2: '10', y2: '25' }),
  );
  expect(sourceBoxes(root, [[0], [1], [2], [3]])).toEqual([
    { x: 10, y: 20, width: 30, height: 40 },
    { x: 45, y: 45, width: 10, height: 10 },
    { x: 6, y: 8, width: 8, height: 4 },
    { x: 10, y: 5, width: 20, height: 20 },
  ]);
});

test('req_vis_031_source_box_of_text: a text is its anchor, text-anchor, font-size, and the estimated width, never a measurement', () => {
  const start = node('text', { x: '100', y: '50' }, [], 'ABCD');
  const middle = node('text', { x: '100', y: '50', 'text-anchor': 'middle' }, [], 'ABCD');
  const end = node('text', { x: '100', y: '50', 'text-anchor': 'end', 'font-size': '20' }, [], 'ABCD');
  const bold = node('text', { x: '100', y: '50', 'font-weight': 'bold' }, [], 'ABCD');
  const root = page(start, middle, end, bold);
  expect(rootSourceBox(root, [0])).toEqual({ x: 100, y: 36, width: 32, height: 14 });
  expect(rootSourceBox(root, [1])).toEqual({ x: 84, y: 36, width: 32, height: 14 });
  expect(rootSourceBox(root, [2])).toEqual({ x: 54, y: 30, width: 46, height: 20 });
  expect(rootSourceBox(root, [3])).toEqual({ x: 100, y: 36, width: 36, height: 14 });
});

test('req_vis_031_source_box_of_text: font-size and anchor are inherited from the ancestors, and tspans add to the content', () => {
  const root = page(node('g', { 'font-size': '10', 'text-anchor': 'end' }, [node('text', { x: '50', y: '20' }, [node('tspan', {}, [], 'ab')], 'cd')]));
  expect(rootSourceBox(root, [0, 0])).toEqual({ x: 26, y: 10, width: 24, height: 10 });
  expect(rootSourceBox(page(node('text', { x: '1em', y: '2' }, [], 'a')), [0])).toBeNull();
});

test('req_vis_031_source_box_of_group: a group is the union of its children under its own transform, and the root of the path counts ancestors', () => {
  const root = page(
    node('g', { transform: 'translate(100 200)' }, [node('rect', { x: '0', y: '0', width: '10', height: '10' }), node('circle', { cx: '30', cy: '5', r: '5' }), node('title', {}, [], 'ignored')]),
    node('g', { transform: 'translate(5 5)' }, [node('g', { transform: 'translate(10 10)' }, [node('rect', { x: '1', y: '2', width: '3', height: '4' })])]),
  );
  expect(rootSourceBox(root, [0])).toEqual({ x: 100, y: 200, width: 35, height: 10 });
  expect(rootSourceBox(root, [1, 0, 0])).toEqual({ x: 16, y: 17, width: 3, height: 4 });
  expect(rootSourceBox(root, [1])).toEqual({ x: 16, y: 17, width: 3, height: 4 });
});

test('req_vis_031_source_box_of_path: a path of straight segments is its coordinates; a curve, an unreadable value, or a group holding one has no box', () => {
  const root = page(
    node('path', { d: 'M10 20 H50 V60 L10 60 Z' }),
    node('path', { d: 'M0 0 C10 10 20 20 30 30' }),
    node('polygon', { points: '1,2 5,8 3,4' }),
    node('rect', { x: '0', y: '0', width: '50%', height: '4' }),
    node('g', {}, [node('rect', { x: '0', y: '0', width: '4', height: '4' }), node('path', { d: 'M0 0 Q5 5 9 9' })]),
  );
  expect(rootSourceBox(root, [0])).toEqual({ x: 10, y: 20, width: 40, height: 40 });
  expect(rootSourceBox(root, [1])).toBeNull();
  expect(rootSourceBox(root, [2])).toEqual({ x: 1, y: 2, width: 4, height: 6 });
  expect(rootSourceBox(root, [3])).toBeNull();
  expect(rootSourceBox(root, [4])).toBeNull();
  expect(sourceBoxes(root, [[0], [1]])).toBeNull();
});

test('req_vis_031_source_box_of_transforms: translate, scale, rotate about a point, matrix, and a refused transform', () => {
  expect(transformMatrix('translate(5)')).toEqual({ a: 1, b: 0, c: 0, d: 1, e: 5, f: 0 });
  expect(transformMatrix('translate(1,2) scale(2)')).toEqual({ a: 2, b: 0, c: 0, d: 2, e: 1, f: 2 });
  expect(transformMatrix('matrix(1 0 0 1 7 8)')).toEqual({ a: 1, b: 0, c: 0, d: 1, e: 7, f: 8 });
  expect(transformMatrix('wobble(3)')).toBeNull();
  const turned = rootSourceBox(page(node('rect', { x: '10', y: '0', width: '10', height: '10', transform: 'rotate(90)' })), [0]);
  expect(turned?.x).toBeCloseTo(-10);
  expect(turned?.y).toBeCloseTo(10);
  expect(turned?.width).toBeCloseTo(10);
  expect(turned?.height).toBeCloseTo(10);
  expect(rootSourceBox(page(node('rect', { x: '0', y: '0', width: '1', height: '1', transform: 'spin(2)' })), [0])).toBeNull();
});
