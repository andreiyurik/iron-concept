import { expect, test } from '@playwright/test';
import { EDITOR_NEEDS } from '../src/lib/editor/gate';
import type { DevSite } from './devsite';
import { centre, changedLines, connectionTexts, drawn, FILE, openEditor, PUMP, pumpStation, record, row, RUN_BUTTON, showTags, watchConnection, written, address } from './editor';
import type { ServerMessage } from '../src/lib/types';
import { injectMessages } from './inject';

let site: DevSite;
let original: string;

test.beforeEach(async () => {
  site = await pumpStation();
  original = site.read(FILE);
});

test.afterEach(async () => {
  await site.stop();
});

test('REQ-VIS-022: under iron dev the Mimics screen opens the editor, which draws the file with live simulated values', async ({ page }) => {
  const traffic = record(page);
  await page.goto(`${site.base}/#/mimics`);
  await page.getByTestId('mimic-edit').click();
  await expect(page).toHaveURL(/#\/edit\/pump_station$/);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await expect(page.getByTestId('simulated')).toHaveText('Simulated');
  const pressure = drawn(page, [11]);
  await expect(pressure).toHaveText(/^\d+\.\d{2} bar$/, { timeout: 20_000 });
  await expect(pressure).toHaveAttribute('data-quality', 'GOOD');
  await showTags(page);
  await expect(page.getByTestId('tags-list').locator('[data-tag="station.discharge_pressure"]')).toContainText('bar');
  expect(traffic.edits).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});

test('REQ-VIS-022: iron server serves no editor: no Edit link, and the route says it needs iron dev', async ({ page }) => {
  await page.goto('/#/mimics');
  await expect(page.getByTestId('mimic')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('mimic-edit')).toHaveCount(0);
  await page.goto('/#/edit/overview');
  await expect(page.getByTestId('editor-refused')).toHaveText(EDITOR_NEEDS);
  await expect(page.getByTestId('editor')).toHaveCount(0);
});

test('REQ-VIS-023, REQ-VIS-024: the picker dry-runs each candidate; a refused tag writes nothing and is shown at the element; a fitting one changes one line; undo restores every byte', async ({
  page,
}) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  await expect((await address(page))).toHaveText('/7/0');

  await test.step('the highlighted candidate is dry-run before anything is chosen', async () => {
    await page.getByTestId('bind-control').click();
    await page.getByTestId('picker-search').fill('motor');
    await expect(page.getByTestId('picker-check')).toContainText('IRON-E114');
    expect(traffic.edits.length).toBeGreaterThan(0);
    expect(traffic.writes()).toEqual([]);
  });

  await test.step('choosing it anyway marks the element and the strip, and writes nothing', async () => {
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('refused-mark')).toContainText('IRON-E114');
    await expect(page.getByTestId('refused-mark')).toHaveAttribute('data-path', '7/0');
    await expect(page.getByTestId('inspector-refusal')).toContainText('is not a bool tag');
    const strip = page.getByTestId('strip-IRON-E114');
    await expect(strip).toContainText(`${FILE}:13:5`);
    await expect(strip).toContainText('hint:');
    await expect(row(page, PUMP)).toContainText('IRON-E114');
    await expect(page.getByTestId('undo')).toBeDisabled();
    expect(traffic.writes()).toEqual([]);
    expect(site.read(FILE)).toBe(original);
  });

  await test.step('Esc clears the mark; the strip keeps the entry until that element is written', async () => {
    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('refused-mark')).toHaveCount(0);
    await expect(page.getByTestId('strip-IRON-E114')).toBeVisible();
  });

  await test.step('a fitting tag is one written request that changes exactly its one line', async () => {
    await row(page, PUMP).click();
    await page.getByTestId('bind-control').click();
    await page.getByTestId('picker-search').fill('pump_1.fault');
    await expect(page.getByTestId('picker-check')).toContainText('fits');
    await page.keyboard.press('Enter');
    const after = await written(page, site, original);
    expect(changedLines(original, after)).toEqual([
      { line: 13, before: original.split('\n')[12], after: original.split('\n')[12].replace('pump_1.running', 'pump_1.fault') },
    ]);
    expect(traffic.writes()).toHaveLength(1);
    expect(traffic.writes()[0].edits).toEqual([{ op: 'set', file: FILE, element: [7, 0], attribute: 'data-iron-tag', value: 'pump_1.fault' }]);
    await expect(page.getByTestId('bound-tag')).toContainText('pump_1.fault');
    await expect(page.getByTestId('strip-IRON-E114')).toHaveCount(0);
  });

  await test.step('undo is the inverse edit, and the file is back byte for byte', async () => {
    await page.getByTestId('undo').click();
    await expect.poll(() => site.read(FILE)).toBe(original);
    await expect(page.getByTestId('bound-tag')).toContainText('pump_1.running');
    expect(traffic.writes()).toHaveLength(2);
    await page.getByTestId('redo').click();
    await expect.poll(() => site.read(FILE)).toContain('data-iron-tag="pump_1.fault" data-iron-class-true="state-on"');
  });
});

test('REQ-VIS-023, REQ-VIS-024: a tag dragged from the browser binds the element it is dropped on, checked first', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const tags = page.getByTestId('tags-list');

  await test.step('a refused drop marks the element and writes nothing', async () => {
    await row(page, PUMP).click();
    await showTags(page);
    await tags.locator('[data-tag="pump_1.motor_current"]').dragTo(drawn(page, PUMP));
    await expect(page.getByTestId('refused-mark')).toContainText('IRON-E114');
    await expect(page.getByTestId('strip-IRON-E114')).toBeVisible();
    expect(traffic.writes()).toEqual([]);
    expect(site.read(FILE)).toBe(original);
  });

  await test.step('a fitting drop on the Tank label adds one attribute on its line', async () => {
    await tags.locator('[data-tag="station.flow"]').dragTo(drawn(page, [3]));
    const after = await written(page, site, original);
    const line = original.split('\n')[6];
    expect(changedLines(original, after)).toEqual([{ line: 7, before: line, after: line.replace('>Tank<', ' data-iron-tag="station.flow">Tank<') }]);
    expect(traffic.writes()).toHaveLength(1);
    await expect(drawn(page, [3])).toHaveText(/^\d+(\.\d+)?$/);
  });
});

test('REQ-VIS-023: a drag is optimistic, one request on release, written as the element kind’s own position or a leading translate', async ({
  page,
}) => {
  const traffic = record(page);
  await openEditor(page, site);

  await test.step('the pump circle moves by its cx: no request during the drag, one on release, one line', async () => {
    await row(page, PUMP).click();
    const from = await centre(drawn(page, PUMP));
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 30, from.y, { steps: 6 });
    await page.mouse.move(from.x + 60, from.y, { steps: 6 });
    await expect(drawn(page, PUMP)).toHaveAttribute('transform', /^translate\(\d+ 0\)$/);
    await expect(page.getByTestId('readout')).toContainText(/x \d+ {2}y 220/);
    expect(traffic.edits).toEqual([]);
    await page.mouse.up();
    const after = await written(page, site, original);
    const changed = changedLines(original, after);
    expect(changed).toHaveLength(1);
    expect(changed[0].line).toBe(14);
    const cx = Number(/cx="(\d+)"/.exec(changed[0].after)?.[1]);
    expect(cx).toBeGreaterThan(260);
    expect(changed[0].after).toBe(changed[0].before.replace('cx="260"', `cx="${cx}"`));
    expect(traffic.edits).toHaveLength(1);
    expect(traffic.edits[0]).toMatchObject({ dry_run: false, edits: [{ op: 'set', element: [7, 0], attribute: 'cx', value: String(cx) }] });
    await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
    await expect(drawn(page, PUMP)).toHaveAttribute('cx', String(cx));
  });

  const moved = site.read(FILE);
  await test.step('the RUN button, a group, gains a leading translate in its opening tag', async () => {
    const from = await centre(drawn(page, RUN_BUTTON));
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x - 40, from.y + 20, { steps: 8 });
    await page.mouse.up();
    const after = await written(page, site, moved);
    const changed = changedLines(moved, after);
    expect(changed).toHaveLength(1);
    expect(changed[0].after).toMatch(/^ {2}<g data-iron-command="pump_1\.run" data-iron-command-value="true" transform="translate\(-\d+ \d+\)">$/);
    expect(traffic.writes()).toHaveLength(2);
  });

  await test.step('two undos bring back every byte, each touching only its element\'s line', async () => {
    const both = site.read(FILE);
    await page.getByTestId('undo').click();
    await expect.poll(() => site.read(FILE)).toBe(moved);
    expect(changedLines(both, moved).map((c) => c.line)).toEqual([changedLines(moved, both)[0].line]);
    expect(changedLines(moved, original).map((c) => c.line)).toEqual([14]);
    await page.getByTestId('undo').click();
    await expect.poll(() => site.read(FILE)).toBe(original);
    await expect(page.getByTestId('undo')).toBeDisabled();
  });
});

test('REQ-VIS-023: arrow keys nudge the selected element by one grid step, Shift by ten steps, each press written', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  await page.getByTestId('editor-page').focus();
  await expect((await address(page))).toHaveText('/7/0');
  await watchConnection(page);
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="270"');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Shift+ArrowUp');
  await expect.poll(() => site.read(FILE)).toContain('cx="280" cy="120"');
  await expect(page.getByTestId('connection')).toHaveText(/ live$/);
  expect(await connectionTexts(page)).not.toContainEqual(expect.stringContaining('lost'));
  await expect(page.getByTestId('editor-notice')).toHaveCount(0);
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  expect(changedLines(original, site.read(FILE)).map((c) => c.line)).toEqual([14]);
  expect(traffic.writes().length).toBeGreaterThanOrEqual(1);
  expect(traffic.writes().length).toBeLessThanOrEqual(3);
  for (const sent of traffic.writes()) expect(sent.edits.every((e) => e.element.toString() === '7,0')).toBe(true);
  while (await page.getByTestId('undo').isEnabled()) {
    const before = site.read(FILE);
    await page.getByTestId('undo').click();
    await expect.poll(() => site.read(FILE)).not.toBe(before);
    await expect(page.getByTestId('write-status')).toHaveText('All changes written');
    expect(changedLines(before, site.read(FILE)).map((c) => c.line)).toEqual([14]);
  }
  expect(site.read(FILE)).toBe(original);
});

test('REQ-API-027: a held arrow key writes a steady series, each write accepted and served in place, none dropped', async ({ page }) => {
  const traffic = record(page);
  const answers: { status: number; applied: unknown; generation: unknown }[] = [];
  page.on('requestfinished', async (r) => {
    if (r.method() !== 'POST' || !r.url().endsWith('/api/v1/dev/edits')) return;
    const answer = await r.response();
    const body = (await answer?.json()) as { applied?: unknown; served?: { generation?: unknown } };
    answers.push({ status: answer?.status() ?? 0, applied: body.applied, generation: body.served?.generation });
  });
  await openEditor(page, site);
  await row(page, PUMP).click();
  await page.getByTestId('editor-page').focus();
  await watchConnection(page);
  const renders = await page.getByTestId('editor-page').getAttribute('data-renders');
  for (let held = 0; held < 30; held++) {
    await page.keyboard.down('ArrowRight');
    await page.waitForTimeout(33);
  }
  await page.keyboard.up('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="560"');
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  await expect.poll(() => answers.length).toBe(traffic.writes().length);
  expect(answers.length).toBeGreaterThan(1);
  for (const answer of answers) expect(answer).toEqual({ status: 200, applied: 'in_place', generation: expect.any(Number) });
  const generations = answers.map((a) => a.generation as number);
  expect(generations).toEqual([...generations].sort((a, b) => a - b));
  expect(new Set(generations).size).toBe(generations.length);
  await expect(page.getByTestId('editor-notice')).toHaveCount(0);
  for (const shown of await connectionTexts(page)) expect(shown).toMatch(/^dev · configuration \d+ live$/);
  expect(changedLines(original, site.read(FILE)).map((c) => c.line)).toEqual([14]);
  expect(await page.getByTestId('editor-page').getAttribute('data-renders')).toBe(renders);
  await expect(drawn(page, PUMP)).toHaveAttribute('cx', '560');
  await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
});

const SHAPES = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 320">
  <title>Shapes</title>
  <rect id="tank"
        x='40' y="40" width="120" height="200"/>
  <g id="group"><circle cx="300" cy="100" r="10"/></g>
  <text xml:space="preserve" style="font-size:12px;line-height:1.25" x="25" y="300" id="label"><tspan id="t1" x="25" y="300">Pump</tspan></text>
  <circle id="bound" data-iron-tag="pump_1.running" data-iron-class-true="fill-green-500" data-iron-class-false="fill-gray-400" cx="500" cy="100" r="20"/>
</svg>
`;

test('REQ-API-027: an attribute edit patches the drawn elements in place, the same as drawing the answered file again; another change redraws', async ({ page }) => {
  site.write(FILE, SHAPES);
  await page.goto(`${site.base}/#/edit/pump_station`);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await expect(drawn(page, [1])).toHaveAttribute('id', 'tank', { timeout: 20_000 });
  const page_ = page.getByTestId('editor-page');
  const renders = await page_.getAttribute('data-renders');
  for (const path of [[1], [2], [3], [4]]) {
    await row(page, path).click();
    await page_.focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Shift+ArrowDown');
    await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  }
  await page.keyboard.press('Control+z');
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  await page.keyboard.press('Control+y');
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  await expect.poll(() => site.read(FILE)).toContain('cx="510" cy="200"');
  expect(site.read(FILE)).toContain(`x='50' y="140"`);
  expect(site.read(FILE)).toContain('<g id="group" transform="translate(10 100)">');
  expect(await page_.getAttribute('data-renders')).toBe(renders);
  const served = site.read(FILE);
  const differences = await page.evaluate((text) => {
    const fresh = new DOMParser().parseFromString(text, 'image/svg+xml').documentElement;
    const live = document.querySelector('[data-testid="editor-page"] .mimic > svg') as Element;
    const names = ['x', 'y', 'cx', 'cy', 'transform', 'width', 'height', 'r'];
    return [...fresh.children].flatMap((element, i) =>
      names.filter((n) => element.getAttribute(n) !== live.children[i].getAttribute(n)).map((n) => `${element.id} ${n}`),
    );
  }, served);
  expect(differences).toEqual([]);
  site.write(FILE, served.replace('cx="510"', 'cx="600"'));
  await expect(drawn(page, [4])).toHaveAttribute('cx', '600', { timeout: 15_000 });
  expect(Number(await page_.getAttribute('data-renders'))).toBeGreaterThan(Number(renders));
});

test('after the socket reconnects the editor reads the file again, even for the dev status its own write was answered with', async ({ page }) => {
  const sockets: { close: () => Promise<void> }[] = [];
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => ws.send(data));
    ws.onMessage((data) => server.send(data));
    sockets.push({ close: () => ws.close({ code: 1006, reason: 'dropped' }) });
  });
  const reads: string[] = [];
  page.on('request', (r) => r.url().includes('/api/v1/dev/mimics/') && reads.push(r.url()));
  await openEditor(page, site);
  await row(page, PUMP).click();
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  await written(page, site, original);
  const before = reads.length;
  await sockets[0].close();
  await expect(page.getByTestId('connection')).toHaveText(/ live$/, { timeout: 15_000 });
  await expect.poll(() => reads.length, { timeout: 10_000 }).toBeGreaterThan(before);
});

test('a drag cancelled by Esc or by a lost pointer capture reverts and sends nothing; the selection stays', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  for (const cancel of ['Escape', 'lostpointercapture']) {
    const from = await centre(drawn(page, PUMP));
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 40, from.y, { steps: 5 });
    await expect(drawn(page, PUMP)).toHaveAttribute('transform', /^translate\(\d+ 0\)$/);
    if (cancel === 'Escape') await page.keyboard.press('Escape');
    else await page.getByTestId('editor-page').dispatchEvent('lostpointercapture');
    await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
    await page.mouse.move(from.x + 80, from.y, { steps: 3 });
    await page.mouse.up();
    await expect((await address(page))).toHaveText('/7/0');
  }
  await page.waitForTimeout(500);
  expect(traffic.edits).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});

test('an edit request with no answer gives up after 10 s, reverts, reads the file again, and the next gesture still works', async ({ page }) => {
  await openEditor(page, site);
  await page.route('**/api/v1/dev/edits', () => undefined);
  await row(page, PUMP).click();
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByTestId('write-status')).toHaveText('Writing…');
  await expect(page.getByTestId('editor-notice')).toContainText('no answer within 10 s', { timeout: 20_000 });
  await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
  await expect(drawn(page, PUMP)).toHaveAttribute('cx', '260');
  expect(site.read(FILE)).toBe(original);
  await page.unroute('**/api/v1/dev/edits');
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="270"');
});

test('REQ-VIS-024: a file changed outside the editor refuses the gesture as stale, reverts it, reloads, and clears the undo stack', async ({
  page,
}) => {
  let firstDev: ServerMessage | null = null;
  await injectMessages(page, (message) => (message.type === 'dev' ? (firstDev ??= message) : message));
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  const nudged = await written(page, site, original);
  await expect(page.getByTestId('undo')).toBeEnabled();

  const outside = nudged.replace('>Pump 1<', '>Pump A<');
  site.write(FILE, outside);
  const from = await centre(drawn(page, PUMP));
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x, from.y + 40, { steps: 5 });
  await page.mouse.up();

  await expect(page.getByTestId('stale-banner')).toContainText('the move of circle /7/0 was not written');
  await expect(page.getByTestId('stale-banner')).toContainText('undo stack is cleared');
  await expect(drawn(page, [8])).toHaveText('Pump A');
  await expect(drawn(page, PUMP)).not.toHaveAttribute('transform');
  await expect(drawn(page, PUMP)).toHaveAttribute('cy', '220');
  await expect(page.getByTestId('undo')).toBeDisabled();
  expect(site.read(FILE)).toBe(outside);
  expect(traffic.writes()).toHaveLength(2);
  await page.getByTestId('changes-toggle').click();
  await expect(page.getByTestId('changes-outside')).toContainText(/^The file changed outside the editor at \d\d:\d\d:\d\d/);
  await expect(page.getByTestId('changes-count')).toHaveCount(0);
  await expect(page.getByTestId('changes-diff')).toContainText('as it was');
});

test('REQ-VIS-024: a mimic that stops validating is shown read-only, last valid drawing kept, its diagnostics listed', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  site.write(FILE, original.replace('data-iron-tag="pump_1.running" data-iron-class-true', 'data-iron-tag="pump_9.running" data-iron-class-true'));
  await expect(page.getByTestId('read-only')).toHaveText('Read-only', { timeout: 15_000 });
  await expect(page.getByTestId('write-status')).toContainText('does not validate');
  await expect(page.getByTestId('strip-IRON-E114').first()).toContainText(`${FILE}:13:5`);
  await expect(drawn(page, PUMP)).toBeVisible();
  await expect(page.getByTestId('bind-control')).toBeDisabled();
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  site.write(FILE, original);
  await expect(page.getByTestId('read-only')).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready');
  expect(traffic.edits).toEqual([]);
});

test('Run mode: the page is the operator’s; drags, keys and clicks send no edit, a command asks for confirmation', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await row(page, PUMP).click();
  await expect(drawn(page, RUN_BUTTON).locator('text')).toHaveText('RUN');
  await page.getByTestId('mode-run').click();
  await expect(page.getByTestId('editor')).toHaveAttribute('data-mode', 'run');
  await expect(drawn(page, RUN_BUTTON).locator('text')).toHaveText('RUN…');
  await expect(page.getByTestId('editor-overlay')).toHaveCount(0);
  const from = await centre(drawn(page, PUMP));
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 50, from.y, { steps: 5 });
  await page.mouse.up();
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Control+z');
  await drawn(page, RUN_BUTTON).click();
  await expect(page.getByTestId('mimic-confirm')).toContainText('pump_1.run');
  await page.getByRole('button', { name: 'Cancel' }).click();
  await page.waitForTimeout(500);
  expect(traffic.edits).toEqual([]);
  expect(traffic.commands).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});

test('REQ-VIS-025: in Edit mode a click on a command element selects it and sends nothing', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await drawn(page, RUN_BUTTON).locator('text').click();
  await expect((await address(page))).toHaveText('/13');
  await expect(drawn(page, RUN_BUTTON)).not.toHaveAttribute('role', 'button');
  for (const key of ['Enter', ' ']) await drawn(page, RUN_BUTTON).dispatchEvent('keydown', { key, bubbles: true });
  await page.waitForTimeout(500);
  await expect(page.getByTestId('mimic-confirm')).toHaveCount(0);
  expect(traffic.commands).toEqual([]);
  expect(traffic.edits).toEqual([]);
});

test('REQ-VIS-025: in Edit mode a tap on a command element selects it and sends nothing', async ({ browser }) => {
  const context = await browser.newContext({ hasTouch: true, viewport: { width: 1400, height: 1000 } });
  const page = await context.newPage();
  const traffic = record(page);
  await openEditor(page, site);
  await drawn(page, RUN_BUTTON).locator('text').tap();
  await expect((await address(page))).toHaveText('/13');
  await page.waitForTimeout(500);
  await expect(page.getByTestId('mimic-confirm')).toHaveCount(0);
  expect(traffic.commands).toEqual([]);
  await context.close();
});

for (const scheme of ['light', 'dark'] as const) {
  test(`REQ-VIS-027: the editor's chrome is neutral grey, with hue only in diagnostics and the one accent (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await openEditor(page, site);
    await row(page, PUMP).click();
    await page.getByTestId('bind-control').click();
    await page.getByTestId('picker-search').fill('motor');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('refused-mark')).toBeVisible();
    await page.mouse.move(0, 0);
    await page.waitForTimeout(500);
    const offenders = await page.evaluate(() => {
      const diagnostic = '[data-testid="diagnostics-summary"], [data-testid^="strip-"], [data-testid="inspector-refusal"], [data-testid="refused-mark"], [data-testid="refused-outline"], [data-diagnostic]';
      const accentRoles = [
        '.k-btn[data-variant="primary"]',
        '[role="tab"][aria-selected="true"]',
        '[role="radio"][aria-checked="true"]',
        '[role="treeitem"][aria-selected="true"]',
        '[role="option"][aria-selected="true"]',
        ':focus-visible',
        'input[type="checkbox"]:checked',
        'input[type="checkbox"]:checked ~ *',
        '[data-testid="selection"]',
        '[data-testid="selection-frame"]',
        '[data-testid^="handle-"]',
      ].join(', ');
      const accentTextRoles = 'a, .link, .k-btn[data-variant="secondary"], .k-btn[aria-pressed="true"], [data-tone="accent"]';
      const probe = document.createElement('i');
      document.body.append(probe);
      const resolved = (token: string) => {
        probe.style.color = token.startsWith('--') ? `var(${token})` : token;
        return getComputedStyle(probe).color;
      };
      const greys = new Set(['--bg', '--surface', '--surface-2', '--line', '--text', '--muted', '--field', '--border-control', '--text-disabled', '--surface-raised', 'color-mix(in srgb, var(--surface) 50%, transparent)'].map(resolved));
      const scope = document.createElement('div');
      scope.setAttribute('data-chrome', 'engineering');
      const scoped = document.createElement('i');
      scope.append(scoped);
      document.body.append(scope);
      const resolvedIn = (tokens: string[]) =>
        new Set(
          tokens.map((token) => {
            scoped.style.color = `var(${token})`;
            return getComputedStyle(scoped).color;
          }),
        );
      const accents = resolvedIn(['--accent', '--accent-hover', '--accent-active', '--accent-fill', '--accent-fill-hover', '--accent-fill-active', '--accent-fill-border', '--on-accent', '--accent-wash']);
      const accentTexts = resolvedIn(['--accent-text', '--accent-text-hover']);
      scope.remove();
      const fault = resolved('--fault');
      probe.remove();
      const found: string[] = [];
      let allowed = 0;
      for (const element of document.querySelectorAll('[data-testid="editor"] *')) {
        if (element.closest('.mimic, [data-paint]')) continue;
        const style = getComputedStyle(element);
        const parentColor = element.parentElement ? getComputedStyle(element.parentElement).color : '';
        const shown = style.color === parentColor ? [] : [style.color];
        if (!style.backgroundColor.endsWith(', 0)')) shown.push(style.backgroundColor);
        if (style.borderTopStyle !== 'none' && style.borderTopWidth !== '0px') shown.push(style.borderTopColor);
        if (style.borderLeftStyle !== 'none' && style.borderLeftWidth !== '0px') shown.push(style.borderLeftColor);
        if (style.outlineStyle !== 'none') shown.push(style.outlineColor);
        const inScope = element.closest('[data-chrome="engineering"]') !== null;
        for (const color of shown) {
          if (greys.has(color) || color.endsWith(', 0)')) continue;
          const accentRole = inScope && accents.has(color) && (element.matches(accentRoles) || element.closest('.k-btn[data-variant="primary"], input[type="checkbox"]:checked ~ *') !== null);
          const accentTextRole = inScope && (accentTexts.has(color) || accents.has(color)) && element.matches(accentTextRoles);
          if (accentRole || accentTextRole) {
            allowed++;
            continue;
          }
          if (color === fault && element.closest(diagnostic)) continue;
          found.push(`${element.tagName.toLowerCase()}.${String(element.className)}: ${color}`);
        }
      }
      return { found: [...new Set(found)], allowed };
    });
    expect(offenders.found).toEqual([]);
    expect(offenders.allowed, 'the allow-list is exercised').toBeGreaterThan(0);
  });
}

test('REQ-VIS-029: the editor overlay keeps the page paint and does not take the mimic ink', async ({ page }) => {
  await openEditor(page, site);
  const [overlay, sheet, mimic] = await page.evaluate(() =>
    ['[data-testid="editor-overlay"]', '[data-testid="editor-page"]', '[data-testid="mimic"]'].map((s) => getComputedStyle(document.querySelector(s) as Element).fill),
  );
  expect(overlay).toBe(sheet);
  expect(overlay).not.toBe(mimic);
});
