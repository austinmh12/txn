import { expect, test, type Locator, type Page } from '@playwright/test';
import { PHONE, signIn } from './helpers';

/** The "vs last month" cell of the Groceries row in the Month table. */
function groceriesChange(page: Page): Locator {
  return page.locator('.details tr', { hasText: 'Groceries' }).locator('td[data-tip]').first();
}

test('hovering a month comparison shows its explanation', async ({ page }) => {
  await signIn(page);
  const cell = groceriesChange(page);
  // The seeded Groceries went from $120.50 last month to $305.25 this month.
  await expect(cell).toHaveAttribute('data-tip', /\$120\.50 → .* \$305\.25/);
  const text = await cell.getAttribute('data-tip');

  await cell.hover();
  const tip = page.locator('.cell-tip');
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText(text ?? '');
  await expect(cell).not.toHaveAttribute('title', /.*/);

  // Placed over or under its cell, inside the window.
  const [tipBox, cellBox, viewport] = [await tip.boundingBox(), await cell.boundingBox(), page.viewportSize()];
  expect(tipBox && cellBox && viewport).toBeTruthy();
  if (tipBox && cellBox && viewport) {
    expect(tipBox.x).toBeGreaterThanOrEqual(0);
    expect(tipBox.x + tipBox.width).toBeLessThanOrEqual(viewport.width);
    const above = tipBox.y + tipBox.height <= cellBox.y + 1;
    const below = tipBox.y >= cellBox.y + cellBox.height - 1;
    expect(above || below).toBe(true);
  }

  // Moving the mouse away hides it.
  await page.mouse.move(0, 0);
  await page.locator('h2').first().hover();
  await expect(tip).toBeHidden();
});

test('tapping a comparison on a phone shows its explanation inside the screen', async ({ browser }) => {
  const context = await browser.newContext({ viewport: PHONE, hasTouch: true, isMobile: true });
  const page = await context.newPage();
  await signIn(page);
  const cell = groceriesChange(page);
  await expect(cell).toHaveAttribute('data-tip', /\$120\.50 → .* \$305\.25/);
  await cell.scrollIntoViewIfNeeded();
  await cell.tap();
  const tip = page.locator('.cell-tip');
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText((await cell.getAttribute('data-tip')) ?? '');
  const box = await tip.boundingBox();
  expect(box).not.toBeNull();
  if (box) {
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(PHONE.width);
  }
  await context.close();
});
