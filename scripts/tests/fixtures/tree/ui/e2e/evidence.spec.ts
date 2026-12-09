import { test, expect } from '@playwright/test';

// test('REQ-BBB-008: a commented-out test', async () => {});

/*
test('REQ-BBB-008: a test in a block comment', async () => {});
*/

test.describe.skip('REQ-BBB-009: a skipped describe', () => {
  test('REQ-BBB-009: a test inside it', async () => {});
});

test.describe('REQ-BBB-010: a describe whose tests are all skipped', () => {
  test.skip('a skipped test', async () => {});
  test.fixme('an unfinished test', async () => {});
});

test('a live test with a step', async () => {
  await test.step('REQ-BBB-011: a step in a live test', async () => {
    expect(1).toBe(1);
  });
});

test.skip('a skipped test with a step', async () => {
  await test.step('REQ-BBB-012: a step in a skipped test', async () => {});
});

test.describe('REQ-BBB-013: a describe with a live test', () => {
  test('it runs', async () => {
    const label = "test('REQ-BBB-014: inside a string')";
    expect(label).toBeTruthy();
  });
});

test('REQ-BBB-014: a test that skips itself', async () => {
  test.skip();
});
