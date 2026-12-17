import { expect, test } from '@playwright/test';
import { PHONE, expectHeadersOnTheirTables, expectNoSidewaysScroll, goTo, signIn } from './helpers';

const PAGES = ['Summary', 'Entry', 'Lookahead', 'Repeats', 'Categories', 'Accounts', 'Transactions', 'Import', 'Settings'];

for (const [label, viewport] of [
  ['desktop', { width: 1280, height: 800 }],
  ['phone', PHONE],
] as const) {
  test(`every page lays out at ${label} width`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await signIn(page);
    await expect(page.locator('#summary-balances')).toContainText('Checking');
    for (const name of PAGES) {
      await test.step(name, async () => {
        await goTo(page, name);
        await expect(page.locator('nav button.active')).toHaveText(name);
        await expectNoSidewaysScroll(page);
        await expectHeadersOnTheirTables(page);
      });
    }
  });
}
