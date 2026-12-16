import { expect, test } from '@playwright/test';
import type { Edit } from '../src/lib/editor/model';
import type { DevSite } from './devsite';
import { doc, operations, SHAPES } from './shapes';
import { arrange, centre, changedLines, choose, drawn, FILE, openEditor, PUMP, PUMP_GROUP, pagePoint, pumpStation, record, RUN_BUTTON, row, settled, undoAll, address } from './editor';

let site: DevSite;
let original: string;

test.beforeEach(async () => {
  site = await pumpStation();
  original = site.read(FILE);
});

test.afterEach(async () => {
  await site.stop();
});

const STOP_BUTTON = [14];

test('REQ-VIS-023: a marquee selects several elements, one drag moves them all in one request touching only their opening tags, and one undo restores every byte', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const from = await pagePoint(page, 340, 45);
  const to = await pagePoint(page, 575, 115);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 6 });
  await expect(page.getByTestId('marquee')).toBeVisible();
  await page.mouse.up();
  await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '2');
  await expect(page.getByTestId('selection-frame')).toBeVisible();
  const grip = await centre(drawn(page, RUN_BUTTON).locator('text'));
  await page.mouse.move(grip.x, grip.y);
  await page.mouse.down();
  await page.mouse.move(grip.x + 50, grip.y + 30, { steps: 8 });
  expect(traffic.writes()).toEqual([]);
  await page.mouse.up();
  await settled(page);
  expect(traffic.writes()).toHaveLength(1);
  expect(traffic.writes()[0].edits.map((e) => [e.element, e.attribute])).toEqual([
    [[13], 'transform'],
    [[14], 'transform'],
  ]);
  expect(changedLines(original, site.read(FILE)).map((c) => c.line)).toEqual([25, 29]);
  await page.getByTestId('undo').click();
  await settled(page);
  expect(site.read(FILE)).toBe(original);
  expect(traffic.writes()).toHaveLength(2);
});

test('REQ-VIS-023: align and distribute are one request each, to the selection for several and to the page for one, undone in one step', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP, [11], [12]);
  await expect(page.getByTestId('align-menu')).toHaveText('Align to selection');
  await arrange(page, 'align', 'Align top edges');
  await settled(page);
  expect(traffic.writes()).toHaveLength(1);
  const aligned = site.read(FILE);
  expect(changedLines(original, aligned).map((c) => c.line)).toEqual([14]);
  expect(changedLines(original, aligned)[0].after).toContain('cy="');
  await arrange(page, 'align', 'Distribute horizontally');
  await settled(page);
  expect(traffic.writes()).toHaveLength(2);
  expect(changedLines(aligned, site.read(FILE)).every((c) => [14, 22, 23].includes(c.line))).toBe(true);
  await page.getByTestId('undo').click();
  await settled(page);
  expect(site.read(FILE)).toBe(aligned);
  await choose(page, PUMP);
  await expect(page.getByTestId('align-menu')).toHaveText('Align to page');
  await arrange(page, 'align', 'Align left edges');
  await settled(page);
  expect(site.read(FILE)).toContain('cx="30" cy="');
  await undoAll(page, site, original);
});

test('REQ-VIS-023: a handle resizes by the element’s own size attributes: a rect’s width and height, a filled rect’s file geometry, a circle’s r', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const drag = async (handle: string, dx: number, dy: number, modifiers: ('Shift' | 'Alt')[] = []) => {
    const at = await centre(page.getByTestId(`handle-${handle}`));
    for (const m of modifiers) await page.keyboard.down(m);
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    await page.mouse.move(at.x + dx, at.y + dy, { steps: 6 });
    await page.mouse.up();
    for (const m of modifiers) await page.keyboard.up(m);
    await settled(page);
  };

  await choose(page, [1]);
  await drag('se', 36, 24);
  let now = site.read(FILE);
  expect(changedLines(original, now).map((c) => c.line)).toEqual([4]);
  expect(changedLines(original, now)[0].after).toMatch(/^ {2}<rect x="40" y="40" width="(?!120")\d+" height="(?!200")\d+" fill="none"/);

  let before = now;
  await choose(page, [2]);
  await drag('n', 0, -36);
  now = site.read(FILE);
  const filled = changedLines(before, now);
  expect(filled.map((c) => c.line)).toEqual([6]);
  const [, y, height] = /y="([\d.]+)" width="114" height="([\d.]+)"/.exec(filled[0].after) ?? [];
  expect(Number(y) + Number(height), 'the bottom edge stays, the file’s geometry grows, not the live one').toBe(237);
  expect(Number(height)).toBeGreaterThan(194);

  before = now;
  await choose(page, PUMP);
  await drag('e', 36, 0);
  now = site.read(FILE);
  expect(changedLines(before, now).map((c) => c.line)).toEqual([14]);
  expect(changedLines(before, now)[0].after).toMatch(/cx="(?!260")[\d.]+" cy="220" r="(?!30")[\d.]+"/);

  before = now;
  await choose(page, [1]);
  await drag('e', 48, 0, ['Shift']);
  now = site.read(FILE);
  const [, w, h] = /width="([\d.]+)" height="([\d.]+)" fill="none"/.exec(changedLines(before, now)[0].after) ?? [];
  const [, w0, h0] = /width="([\d.]+)" height="([\d.]+)" fill="none"/.exec(changedLines(before, now)[0].before) ?? [];
  expect(Number(w) / Number(h)).toBeCloseTo(Number(w0) / Number(h0), 1);
  expect(traffic.writes()).toHaveLength(4);
  await undoAll(page, site, original);
});

test('REQ-VIS-024: a path and a group have no handles and the inspector says why; resizing them by key writes nothing', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, [6]);
  await expect(page.locator('[data-grip]')).toHaveCount(0);
  await expect(page.getByTestId('resize-note')).toContainText('points of its d');
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('Alt+ArrowRight');
  await expect(page.getByTestId('editor-notice')).toContainText('points of its d');
  await choose(page, RUN_BUTTON);
  await expect(page.locator('[data-grip]')).toHaveCount(0);
  await expect(page.getByTestId('resize-note')).toContainText('scale()');
  await choose(page, [3]);
  await expect(page.getByTestId('resize-note')).toContainText('font-size');
  await choose(page, PUMP);
  await expect(page.locator('[data-grip]')).toHaveCount(8);
  expect(traffic.writes()).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});

test('REQ-VIS-023, REQ-VIS-028: F2 names, Ctrl+D duplicates with a unique id and the binding kept, Del deletes, copy and paste add; one request each, undo restores every byte', async ({
  page,
}) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  await page.keyboard.press('F2');
  await page.getByTestId('rename-input').fill('pump');
  await page.keyboard.press('Enter');
  await settled(page);
  const named = site.read(FILE);
  expect(changedLines(original, named)).toEqual([{ line: 14, before: expect.any(String), after: expect.stringMatching(/stroke-width="3" id="pump"\/>$/) }]);

  await page.keyboard.press('ControlOrMeta+d');
  await settled(page);
  const duplicated = site.read(FILE);
  expect(duplicated).toContain(
    '            cx="260" cy="220" r="30" fill="#f4f5f7" stroke="currentColor" stroke-width="3" id="pump"/>\n    <circle data-iron-tag="pump_1.running" data-iron-class-true="state-on" data-iron-class-false="state-off"\n            cx="270" cy="230" r="30" fill="#f4f5f7" stroke="currentColor" stroke-width="3" id="pump-2"/>\n',
  );
  await expect((await address(page))).toHaveText('#pump-2');

  await page.keyboard.press('Delete');
  await settled(page);
  expect(site.read(FILE)).toBe(named);

  await choose(page, [8]);
  await page.keyboard.press('F2');
  await page.getByTestId('rename-input').fill('pump');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('rename-problem')).toContainText('already used');
  await page.keyboard.press('Escape');
  expect(site.read(FILE)).toBe(named);

  await choose(page, PUMP);
  await page.keyboard.press('ControlOrMeta+c');
  await page.keyboard.press('ControlOrMeta+v');
  await settled(page);
  const pasted = site.read(FILE);
  expect(pasted, 'a paste goes into the selection’s group').toContain('    <path d="M260 190 L285 220 L260 250" fill="none" stroke="currentColor" stroke-width="3"/>\n    <circle data-iron-tag="pump_1.running" data-iron-class-true="state-on" data-iron-class-false="state-off"\n            cx="270" cy="230" r="30" fill="#f4f5f7" stroke="currentColor" stroke-width="3" id="pump-2"/>\n  </g>\n');
  expect(traffic.writes()).toHaveLength(4);
  await undoAll(page, site, original);
});

test('REQ-VIS-023: z-order is the place among siblings, written as a remove and an add in one request; undo restores every byte', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP_GROUP);
  await arrange(page, 'order', 'Bring to front');
  await settled(page);
  const start = original.indexOf('<g id="pump_1">');
  const circle = original.slice(start, original.indexOf('</g>', start) + 4);
  expect(site.read(FILE)).toBe(original.replace(`  ${circle}\n`, '').replace('</svg>\n', `  ${circle}\n</svg>\n`));
  expect(traffic.writes()[0].edits.map((e) => e.op)).toEqual(['remove', 'add']);
  await expect(page.getByTestId('order-note')).toContainText('Drawn 14 of 14');
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('PageDown');
  await settled(page);
  expect(site.read(FILE).indexOf(circle)).toBeLessThan(site.read(FILE).indexOf('data-iron-command-value="false"'));
  await page.keyboard.press('Home');
  await page.keyboard.press('End');
  await settled(page);
  expect(traffic.writes()).toHaveLength(4);
  await undoAll(page, site, original);
});

test('REQ-VIS-023: group wraps the selection in a g and ungroup gives the children back byte for byte; a bound group refuses to ungroup', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, RUN_BUTTON, STOP_BUTTON);
  await page.keyboard.press('ControlOrMeta+g');
  await settled(page);
  const grouped = site.read(FILE);
  expect(grouped).toContain('text-anchor="middle">--</text>\n\n  <g>\n    <g data-iron-command="pump_1.run" data-iron-command-value="true">\n      <rect x="360"');
  expect(grouped).toContain('>STOP</text>\n    </g>\n  </g>\n</svg>\n');
  await expect((await address(page))).toHaveText('/13');
  await page.keyboard.press('ControlOrMeta+Shift+g');
  await settled(page);
  expect(site.read(FILE)).toBe(original);
  await choose(page, RUN_BUTTON);
  await page.keyboard.press('ControlOrMeta+Shift+g');
  await expect(page.getByTestId('editor-notice')).toContainText('data-iron-command');
  expect(traffic.writes()).toHaveLength(2);
  await page.getByTestId('undo').click();
  await settled(page);
  expect(site.read(FILE)).toBe(grouped);
  await undoAll(page, site, original);
});

test('the inspector writes a typed value on Enter, steps by the grid with the arrows, restores on Esc, and refuses what is not a number', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  const r = page.getByTestId('field-r');
  await r.fill('abc');
  await r.press('Enter');
  await expect(page.getByTestId('field-problem')).toContainText('plain number');
  await r.fill('-5');
  await r.press('Enter');
  await expect(page.getByTestId('field-problem')).toContainText('above 0');
  await r.press('Escape');
  await expect(r).toHaveValue('30');
  expect(traffic.writes()).toEqual([]);
  await r.fill('40');
  await r.press('Enter');
  await settled(page);
  expect(changedLines(original, site.read(FILE))[0].after).toContain('r="40"');
  await page.getByTestId('field-cx').press('ArrowUp');
  await settled(page);
  expect(site.read(FILE)).toContain('cx="270"');
  await choose(page, [11], [12]);
  await expect(page.getByTestId('field-y')).toHaveValue('200');
  await expect(page.getByTestId('field-x')).toHaveAttribute('placeholder', 'mixed');
  await page.getByTestId('field-x').fill('300');
  await page.getByTestId('field-x').press('Enter');
  await settled(page);
  expect(traffic.writes().at(-1)?.edits).toHaveLength(2);
  expect(traffic.writes()).toHaveLength(3);
  await undoAll(page, site, original);
});

test('zoom by control, key and Ctrl+wheel keeps the overlay on the element; Space-drag and the middle button pan; a hidden grid nudges by one unit', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const stage = page.getByTestId('editor-page');
  const fitted = Number(await stage.getAttribute('data-zoom'));
  await choose(page, [1]);
  await page.getByTestId('action-zoom-in').click();
  await stage.focus();
  await page.keyboard.press('+');
  expect(Number(await stage.getAttribute('data-zoom'))).toBeGreaterThan(fitted);
  const outline = await page.getByTestId('selection').boundingBox();
  const shape = await drawn(page, [1]).boundingBox();
  expect(Math.abs((outline?.x ?? 0) - (shape?.x ?? 99)), 'outline and shape agree at every zoom').toBeLessThanOrEqual(2.5);
  expect(Math.abs((outline?.width ?? 0) - (shape?.width ?? 99))).toBeLessThanOrEqual(4);

  const anchor = await pagePoint(page, 300, 150);
  await page.mouse.move(anchor.x, anchor.y);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -200);
  await page.keyboard.up('Control');
  const still = await pagePoint(page, 300, 150);
  expect(Math.abs(still.x - anchor.x)).toBeLessThanOrEqual(2);
  expect(Math.abs(still.y - anchor.y)).toBeLessThanOrEqual(2);

  const sheet = async () => (await page.getByTestId('editor-sheet').boundingBox())?.x ?? 0;
  const x0 = await sheet();
  await stage.focus();
  await page.keyboard.down(' ');
  await page.mouse.down();
  await page.mouse.move(anchor.x + 60, anchor.y, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up(' ');
  expect(Math.round((await sheet()) - x0)).toBe(60);
  await page.mouse.move(anchor.x, anchor.y);
  await page.mouse.down({ button: 'middle' });
  await page.mouse.move(anchor.x - 30, anchor.y, { steps: 3 });
  await page.mouse.up({ button: 'middle' });
  expect(Math.round((await sheet()) - x0)).toBe(30);

  await page.keyboard.press('Shift+Digit0');
  await expect(page.getByTestId('zoom-readout')).toHaveText('100 %');
  await page.keyboard.press('Shift+Digit1');
  await expect(page.getByTestId('action-zoom-fit')).toHaveAttribute('aria-pressed', 'true');
  expect(traffic.writes()).toEqual([]);

  await page.keyboard.press('#');
  await expect(page.getByTestId('editor-grid')).toHaveCount(0);
  await choose(page, PUMP);
  await stage.focus();
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="261"');
  await settled(page);
  await page.keyboard.press('#');
  await expect(page.getByTestId('editor-grid')).toHaveCount(1);
});

test('the element tree hides and locks for the session only, marks what lies outside the page, and the page agrees with the tree', async ({ page }) => {
  const traffic = record(page);
  site.write(FILE, original.replace('<text x="100" y="30"', '<text x="900" y="30"'));
  await openEditor(page, site);
  await expect(row(page, [3])).toContainText('outside');
  await expect(row(page, [4])).not.toContainText('outside');
  await row(page, PUMP).hover();
  await row(page, PUMP).getByTestId('hide-toggle').click();
  await expect(drawn(page, PUMP)).toHaveClass(/iron-editor-hidden/);
  await row(page, [1]).hover();
  await row(page, [1]).getByTestId('lock-toggle').click();
  const edge = await pagePoint(page, 40, 140);
  await page.mouse.click(edge.x, edge.y);
  await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '0');
  const run = await centre(drawn(page, RUN_BUTTON).locator('text'));
  await page.mouse.click(run.x, run.y);
  await expect(row(page, RUN_BUTTON)).toHaveAttribute('aria-selected', 'true');
  await page.mouse.click(run.x, run.y);
  await expect(row(page, [13, 1]), 'a second click goes one level into the group').toHaveAttribute('aria-selected', 'true');
  await expect((await address(page))).toHaveText('/13/1');
  expect(traffic.edits).toEqual([]);
});

test('right-click and a long touch open the same keyboard-operable menu; its actions write like their keys', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const at = await centre(drawn(page, PUMP));
  await page.mouse.click(at.x, at.y, { button: 'right' });
  await expect(page.getByTestId('context-menu')).toBeVisible();
  await expect((await address(page)), 'a right-click selects the outermost group under it').toHaveText('#pump_1');
  await expect(page.getByTestId('menu-cut')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(page.getByTestId('menu-duplicate')).toBeFocused();
  await page.keyboard.press('Enter');
  await settled(page);
  await expect(page.getByTestId('context-menu')).toHaveCount(0);
  expect(traffic.writes()).toHaveLength(1);
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('Shift+F10');
  await expect(page.getByTestId('context-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('context-menu')).toHaveCount(0);
  await page.evaluate(({ x, y }) => {
    const stage = document.querySelector('[data-testid="editor-page"]') as HTMLElement;
    stage.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, clientX: x, clientY: y, pointerId: 9, pointerType: 'touch', button: 0, isPrimary: true }));
  }, at);
  await expect(page.getByTestId('context-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  expect(traffic.writes()).toHaveLength(1);
  await undoAll(page, site, original);
});

test('REQ-VIS-023: what is copied in one mimic pastes into another of the session, bindings kept, in one request; undo restores every byte', async ({ page }) => {
  const traffic = record(page);
  const shapes = 'config/mimics/shapes.svg';
  const blank = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 200">\n  <title>Shapes</title>\n  <rect id="frame" x="10" y="10" width="380" height="180" fill="none" stroke="currentColor"/>\n</svg>\n';
  site.write(shapes, blank);
  await openEditor(page, site);
  await expect.poll(async () => (await page.request.get(`${site.base}/api/v1/dev/mimics/shapes`)).status(), { timeout: 15_000 }).toBe(200);
  await choose(page, PUMP);
  await page.keyboard.press('ControlOrMeta+c');
  await page.goto(`${site.base}/#/edit/shapes`);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await page.getByTestId('element-tree').focus();
  await page.keyboard.press('ControlOrMeta+v');
  await settled(page);
  expect(site.read(shapes)).toBe(
    blank.replace(
      '</svg>',
      '  <circle data-iron-tag="pump_1.running" data-iron-class-true="state-on" data-iron-class-false="state-off"\n          cx="260" cy="220" r="30" fill="#f4f5f7" stroke="currentColor" stroke-width="3"/>\n</svg>',
    ),
  );
  expect(traffic.writes()).toHaveLength(1);
  expect(traffic.writes()[0].edits[0]).toMatchObject({ op: 'add', file: shapes, parent: [], index: 2 });
  await page.getByTestId('undo').click();
  await settled(page);
  expect(site.read(shapes)).toBe(blank);
  expect(site.read(FILE)).toBe(original);
});

test('smart guides show the edge they snap to while dragging; Ctrl releases the snap; nothing is sent before release', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  const from = await centre(drawn(page, PUMP));
  const scale = Number(await page.getByTestId('editor-page').getAttribute('data-zoom'));
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 128 * scale, from.y - 20 * scale, { steps: 10 });
  await expect(page.getByTestId('guide').first()).toBeVisible();
  await expect(page.getByTestId('selection-layer')).toContainText(/(left|centre|right) · “RUN”/);
  await expect(drawn(page, PUMP)).toHaveAttribute('transform', 'translate(129 -20)');
  await page.keyboard.down('Control');
  await page.mouse.move(from.x + 127 * scale, from.y - 23 * scale, { steps: 2 });
  await expect(page.getByTestId('guide')).toHaveCount(0);
  await expect(drawn(page, PUMP)).toHaveAttribute('transform', 'translate(127 -23)');
  await page.keyboard.up('Control');
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
  expect(traffic.edits).toEqual([]);
});

test('on a coarse pointer the handles and the tree’s toggles take a 44 px target while drawn small', async ({ browser }) => {
  const context = await browser.newContext({ hasTouch: true, isMobile: true, viewport: { width: 1400, height: 1000 } });
  const page = await context.newPage();
  await openEditor(page, site);
  expect(await page.evaluate(() => matchMedia('(pointer: coarse)').matches)).toBe(true);
  await choose(page, [1]);
  const handle = page.getByTestId('handle-se');
  const box = await handle.boundingBox();
  expect(box?.width).toBeLessThanOrEqual(12);
  const reach = await page.evaluate(({ x, y }) => [document.elementFromPoint(x + 20, y + 20)?.getAttribute('data-grip'), document.elementFromPoint(x - 20, y - 20)?.getAttribute('data-grip')], {
    x: (box?.x ?? 0) + (box?.width ?? 0) / 2,
    y: (box?.y ?? 0) + (box?.height ?? 0) / 2,
  });
  expect(reach).toEqual(['se', 'se']);
  const toggle = await row(page, [1]).getByTestId('lock-toggle').boundingBox();
  expect(toggle?.width).toBeGreaterThanOrEqual(44);
  await context.close();
});

test('REQ-CFG-020, REQ-VIS-023: the server writes exactly what each structural plan predicts, and every undo gives the file back byte for byte', async ({ page }) => {
  test.setTimeout(240_000);
  await openEditor(page, site);
  const api = page.request;
  const read = async () => (await (await api.get(`${site.base}/api/v1/dev/mimics/pump_station`)).json()) as { text: string; hash: string };
  const post = async (base: string, edits: Edit[]) => {
    const answer = await api.post(`${site.base}/api/v1/dev/edits`, { data: { file: FILE, base, dry_run: false, edits: edits.map((e) => ({ ...e, file: FILE })) } });
    expect(answer.status(), await answer.text()).toBe(200);
    return (await answer.json()) as { text: string; hash: string };
  };
  let checked = 0;
  for (const [shape, text] of SHAPES) {
    site.write(FILE, text);
    await expect.poll(async () => (await read()).text, { timeout: 15_000 }).toBe(text);
    let base = (await read()).hash;
    for (const [name, planned] of operations(doc(text))) {
      if ('refused' in planned) continue;
      const done = await post(base, planned.edits);
      expect(done.text, `${shape}: ${name}`).toBe(planned.expect);
      const back = await post(done.hash, planned.undo);
      expect(back.text, `${shape}: undo of ${name}`).toBe(text);
      base = back.hash;
      checked++;
    }
  }
  expect(checked).toBeGreaterThan(200);
});

test('a locked element takes part in no operation: each family is refused with the reason, the inspector shows it locked, and a mixed selection acts on the rest', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  await page.keyboard.press('l');
  await expect(page.getByTestId('inspector-locked')).toBeVisible();
  await expect(page.getByTestId('field-r')).toBeDisabled();
  await expect(page.getByTestId('bind-control')).toBeDisabled();
  await expect(page.locator('[data-grip]')).toHaveCount(0);
  const stage = page.getByTestId('editor-page');
  for (const key of ['Delete', 'ControlOrMeta+x', 'ControlOrMeta+d', 'ControlOrMeta+g', 'Home', 'PageUp', 'ArrowRight', 'Alt+ArrowRight', 'ControlOrMeta+c']) {
    await stage.focus();
    await page.keyboard.press(key);
    await expect(page.getByTestId('editor-notice'), key).toContainText('locked');
    await page.getByTestId('editor-notice').getByRole('button', { name: 'Dismiss' }).click();
  }
  await page.getByTestId('align-menu').click();
  await expect(page.getByRole('menuitem', { name: 'Align left edges' })).toHaveAttribute('aria-disabled', 'true');
  await expect(page.getByRole('menuitem', { name: 'Align left edges' })).toHaveAttribute('title', /circle \/7\/0 is locked/);
  await page.getByRole('menuitem', { name: 'Align left edges' }).click({ force: true });
  await expect(page.getByTestId('editor-notice')).toContainText('locked');
  await stage.focus();
  await page.keyboard.press('F2');
  await page.getByTestId('rename-input').fill('pump');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('rename-problem')).toContainText('locked');
  await page.keyboard.press('Escape');
  await settled(page);
  expect(traffic.writes()).toEqual([]);
  expect(site.read(FILE)).toBe(original);

  await choose(page, PUMP, [3]);
  await stage.focus();
  await page.keyboard.press('Delete');
  await settled(page);
  await expect(page.getByTestId('editor-notice')).toContainText('1 element was left out for a lock (circle /7/0 is locked)');
  expect(site.read(FILE)).not.toContain('>Tank</text>');
  expect(site.read(FILE)).toContain('data-iron-tag="pump_1.running" data-iron-class-true');
  await choose(page, [6, 0]);
  await expect(page.getByTestId('inspector-locked'), 'the lock followed the pump to its new place').toBeVisible();
  await page.getByTestId('inspector-unlock').click();
  await expect(page.getByTestId('inspector-locked')).toHaveCount(0);
  await stage.focus();
  await page.keyboard.press('Delete');
  await settled(page);
  expect(traffic.writes()).toHaveLength(2);
  await undoAll(page, site, original);
});

test('a handle dragged past the opposite edge stops at one grid step, never a negative or zero size', async ({ page }) => {
  await openEditor(page, site);
  await choose(page, [1]);
  const at = await centre(page.getByTestId('handle-e'));
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  await page.mouse.move(at.x - 400, at.y, { steps: 8 });
  await page.mouse.up();
  await settled(page);
  expect(changedLines(original, site.read(FILE))[0].after).toContain('x="40" y="40" width="10" height="200"');
  await undoAll(page, site, original);
});

test('the context menu fits a 600 px tall window: it opens upward near the bottom, scrolls inside, and keyboard focus stays in view', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 600 });
  await openEditor(page, site);
  const at = await centre(drawn(page, PUMP));
  await page.mouse.click(at.x, at.y, { button: 'right' });
  const menu = page.getByTestId('context-menu');
  await expect(menu).toBeVisible();
  const box = await menu.boundingBox();
  expect(box?.y ?? -1).toBeGreaterThanOrEqual(0);
  expect((box?.y ?? 0) + (box?.height ?? 999)).toBeLessThanOrEqual(600);
  expect((box?.x ?? 0) + (box?.width ?? 9999)).toBeLessThanOrEqual(1400);
  await page.keyboard.press('End');
  const last = page.getByTestId('menu-select-all');
  await expect(last).toBeFocused();
  const item = await last.boundingBox();
  expect((item?.y ?? 0) + (item?.height ?? 999)).toBeLessThanOrEqual((box?.y ?? 0) + (box?.height ?? 0) + 1);
  await page.keyboard.press('Escape');
});

test('the guard names an answer that differs from the plan, so an inexact undo is never silent', async ({ page }) => {
  await openEditor(page, site);
  await page.route('**/api/v1/dev/edits', async (route) => {
    const answer = await route.fetch();
    const body = (await answer.json()) as { text?: string };
    if (typeof body.text === 'string') body.text = body.text.replace('</svg>', ' </svg>');
    await route.fulfill({ response: answer, json: body });
  });
  await choose(page, RUN_BUTTON, STOP_BUTTON);
  await page.keyboard.press('ControlOrMeta+g');
  await expect(page.getByTestId('editor-notice')).toContainText('not as the editor planned it');
});

test('a lock anywhere inside a group blocks every change to the group, and the notice names the locked element', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, [13, 1]).hover();
  await row(page, [13, 1]).getByTestId('lock-toggle').click();
  await choose(page, RUN_BUTTON);
  const stage = page.getByTestId('editor-page');
  for (const key of ['Delete', 'ControlOrMeta+x', 'ControlOrMeta+g', 'Home', 'ArrowRight']) {
    await stage.focus();
    await page.keyboard.press(key);
    await expect(page.getByTestId('editor-notice'), key).toContainText('text /13/1 is locked');
    await page.getByTestId('editor-notice').getByRole('button', { name: 'Dismiss' }).click();
  }
  await settled(page);
  expect(traffic.writes()).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});

test('an undo the server refuses clears the whole history with its diagnostic named, so no step is replayed on a file it was not made for', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, [10]);
  await page.keyboard.press('ControlOrMeta+d');
  await settled(page);
  await choose(page, [2]);
  await page.keyboard.press('Delete');
  await settled(page);
  await page.route('**/api/v1/dev/edits', (route) =>
    route.fulfill({
      status: 422,
      json: { error: { code: 'invalid_edit', message: 'the edits were refused; nothing was written' }, diagnostics: [{ code: 'IRON-E075', message: 'skip lands inside a reference', severity: 'error', location: { file: FILE, line: 1, col: 1 } }] },
    }),
  );
  await page.getByTestId('undo').click();
  await expect(page.getByTestId('editor-notice')).toContainText('IRON-E075');
  await expect(page.getByTestId('editor-notice')).toContainText('discarded');
  await page.unroute('**/api/v1/dev/edits');
  const after = site.read(FILE);
  const sent = traffic.edits.length;
  await expect(page.getByTestId('undo')).toBeDisabled();
  await expect(page.getByTestId('redo')).toBeDisabled();
  await page.getByTestId('element-tree').focus();
  await page.keyboard.press('ControlOrMeta+z');
  await settled(page);
  expect(traffic.edits.length, 'nothing is sent after the refusal').toBe(sent);
  expect(site.read(FILE)).toBe(after);
});

test('an undo whose step expects another file than the one open sends nothing and clears the history', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  await settled(page);
  await page.keyboard.press('ArrowUp');
  await settled(page);
  await page.route('**/api/v1/dev/edits', async (route) => {
    const answer = await route.fetch();
    const body = (await answer.json()) as { hash?: string };
    body.hash = '0000000000000000';
    await route.fulfill({ response: answer, json: body });
  });
  await page.getByTestId('undo').click();
  await settled(page);
  await page.unroute('**/api/v1/dev/edits');
  const sent = traffic.edits.length;
  const now = site.read(FILE);
  await page.getByTestId('undo').click();
  await expect(page.getByTestId('editor-notice')).toContainText('no longer the one that step was made for');
  await settled(page);
  expect(traffic.edits.length).toBe(sent);
  expect(site.read(FILE)).toBe(now);
  await expect(page.getByTestId('undo')).toBeDisabled();
});

test('an answer that differs from the plan gets an undo built from the text as written, which still restores every byte', async ({ page }) => {
  await openEditor(page, site);
  let once = true;
  await page.route('**/api/v1/dev/edits', async (route) => {
    const answer = await route.fetch();
    const body = (await answer.json()) as { text?: string };
    if (once && typeof body.text === 'string') body.text = body.text.replace('cx="270"', 'cx="270" data-extra=""');
    once = false;
    await route.fulfill({ response: answer, json: body });
  });
  await choose(page, PUMP);
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByTestId('editor-notice')).toContainText('its undo was built from the file as written');
  await page.getByTestId('undo').click();
  await settled(page);
  expect(site.read(FILE)).toBe(original);
});

test('a size already negative in the file is not resized into another: no handles, keys refuse, fields accept only a size above 0', async ({ page }) => {
  const traffic = record(page);
  const flat = original.replace('<rect x="40" y="40" width="120"', '<rect x="40" y="40" width="-5"');
  site.write(FILE, flat);
  await openEditor(page, site);
  await choose(page, [1]);
  await expect(page.locator('[data-grip]')).toHaveCount(0);
  await expect(page.getByTestId('resize-note')).toContainText('-5');
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('Alt+ArrowRight');
  await expect(page.getByTestId('editor-notice')).toContainText('-5');
  const width = page.getByTestId('field-width');
  await width.press('ArrowDown');
  await width.fill('-1');
  await width.press('Enter');
  await expect(page.getByTestId('field-problem')).toContainText('above 0');
  await settled(page);
  expect(traffic.writes()).toEqual([]);
  await width.fill('30');
  await width.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('width="30" height="200" fill="none"');
});

const ALIGN_ITEMS = ['Align left edges', 'Align centres', 'Align right edges', 'Align top edges', 'Align middles', 'Align bottom edges', 'Distribute horizontally', 'Distribute vertically'];
const ORDER_ITEMS = ['Bring to front', 'Bring forward', 'Send backward', 'Send to back'];

test('REQ-VIS-023: every Align and Order action is reachable by the keyboard alone, the menu opening on Enter and an arrow walk reaching the item', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP, [11], [12]);
  const counts: number[] = [];
  for (const [menu, items] of [['align', ALIGN_ITEMS], ['order', ORDER_ITEMS]] as const) {
    for (const item of items) {
      await arrange(page, menu, item, true);
      await settled(page);
      await expect(page.getByRole('menu')).toHaveCount(0);
      await expect(page.getByTestId(`${menu}-menu`), item).toBeFocused();
      counts.push(traffic.writes().length);
    }
  }
  expect(counts.slice(0, 6), 'each of the six alignments, entered by Enter, wrote once').toEqual([1, 2, 3, 4, 5, 6]);
  expect(counts[counts.length - 1], 'the order actions wrote too').toBeGreaterThan(6);
  await undoAll(page, site, original);
});
