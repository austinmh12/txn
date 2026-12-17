import { expect, test, type Page } from '@playwright/test';
import { PHONE, expectHeadersOnTheirTables, expectNoSidewaysScroll, signIn } from './helpers';

/** Waits for the seeded data: balances and a Jan-Dec grid with rows. */
async function expectSeededSummary(page: Page): Promise<void> {
  await expect(page.locator('#summary-balances')).toContainText('Checking');
  await expect(page.locator('.year-grid table.sheet tr', { hasText: 'Groceries' }).first()).toBeVisible();
}

test('Summary on a desktop: every table header sits on its table', async ({ page }) => {
  await signIn(page);
  await expectSeededSummary(page);
  await expectHeadersOnTheirTables(page);
  await expectNoSidewaysScroll(page);
});

test('Summary at phone width fits the screen', async ({ page }) => {
  await page.setViewportSize(PHONE);
  await signIn(page);
  await expectSeededSummary(page);
  await expectNoSidewaysScroll(page);
  await expectHeadersOnTheirTables(page);

  // Every panel stays inside the viewport; wide tables scroll inside it.
  const outside = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('main .panel')]
      .filter((panel) => panel.getClientRects().length > 0)
      .filter((panel) => {
        const box = panel.getBoundingClientRect();
        return box.left < -1 || box.right > window.innerWidth + 1;
      })
      .map((panel) => panel.id || panel.className),
  );
  expect(outside).toEqual([]);
});

test('the year grid header stays pinned when the page scrolls', async ({ page }) => {
  await signIn(page);
  await expectSeededSummary(page);
  const grid = page.locator('.year-grid').first();
  // Scroll the page so the grid's top is just under the tab bar.
  await grid.evaluate((element) => {
    const top = element.getBoundingClientRect().top + window.scrollY;
    window.scrollTo(0, top - 10);
  });
  const offset = await grid.evaluate((element) => {
    const table = element.querySelector('table.sheet');
    const header = table?.querySelector('tr:first-child > th');
    if (!table || !header) return null;
    return header.getBoundingClientRect().top - table.getBoundingClientRect().top;
  });
  expect(offset).not.toBeNull();
  expect(Math.abs(offset ?? 99)).toBeLessThanOrEqual(1);
});
