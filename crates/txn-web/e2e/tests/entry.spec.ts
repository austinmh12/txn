import { expect, test } from '@playwright/test';
import { isoDate } from '../seed';
import { goTo, signIn } from './helpers';

test('adding a transaction on Entry lists it on Transactions', async ({ page }) => {
  const memo = `Coffee ${Date.now()}`;
  await signIn(page);
  await goTo(page, 'Entry');

  const form = page.locator('form.panel').filter({ has: page.locator('table.form') }).first();
  const field = (name: string) => form.locator('tr', { has: page.locator('th', { hasText: name }) }).locator('input').first();
  await field('Date').fill(isoDate(new Date()));
  await field('Description').fill(memo);
  await field('Amount').fill('4.75');
  await field('Category').fill('Coffee');
  await field('From').fill('Checking');
  await field('To').fill('Cafe');
  // Close any suggestion list before saving.
  await field('To').press('Escape');
  await form.getByRole('button', { name: 'Save', exact: true }).click();

  // The form clears after a save.
  await expect(field('Description')).toHaveValue('');
  await goTo(page, 'Transactions');
  const row = page.locator('table.sheet tr', { hasText: memo });
  await expect(row).toBeVisible();
  await expect(row).toContainText('$4.75');
  await expect(row).toContainText('Cafe');
});
