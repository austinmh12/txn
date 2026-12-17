import { expect, test } from '@playwright/test';
import { USERNAME } from '../config';
import { goTo, nav, signIn } from './helpers';

test('a wrong password keeps the sign-in page', async ({ page }) => {
  await page.goto('/');
  await page.getByLabel('Username').fill(USERNAME);
  await page.getByLabel('Password').fill('not-the-password');
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page.getByText('Wrong username or password')).toBeVisible();
  await expect(nav(page)).toHaveCount(0);
});

test('signing in opens Summary, and signing out returns to sign-in', async ({ page }) => {
  await signIn(page);
  await expect(page.locator('#summary-balances')).toBeVisible();
  await expect(page.locator('#summary-balances')).toContainText('Checking');

  await goTo(page, 'Settings');
  await page.getByRole('button', { name: 'Sign out', exact: true }).click();
  await expect(page.locator('#sign-in-password')).toBeVisible();
  await expect(nav(page)).toHaveCount(0);
});
