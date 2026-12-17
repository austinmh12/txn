import { expect, type Locator, type Page } from '@playwright/test';
import { PASSWORD, USERNAME } from '../config';

/** A phone-sized viewport (iPhone 12-ish). */
export const PHONE = { width: 390, height: 844 };

/** Opens the app and signs in as the test user. */
export async function signIn(page: Page): Promise<void> {
  await page.goto('/');
  await page.getByLabel('Username').fill(USERNAME);
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(nav(page)).toBeVisible();
}

/** The tab bar. */
export function nav(page: Page): Locator {
  return page.locator('nav');
}

/** Switches to a page with its tab. */
export async function goTo(page: Page, tab: string): Promise<void> {
  await nav(page).getByRole('button', { name: tab, exact: true }).click();
}

/** The page never scrolls sideways (wide tables scroll inside their own box). */
export async function expectNoSidewaysScroll(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => {
    const root = document.scrollingElement ?? document.documentElement;
    return root.scrollWidth - root.clientWidth;
  });
  expect(overflow, 'page is wider than the viewport').toBeLessThanOrEqual(0);
}

/**
 * Every visible `table.sheet`'s header row sits on top of its table while
 * nothing is scrolled. A header that sticks at `top: var(--nav-height)` inside
 * a scrolling box (the year-grid bug) slides down over the first rows instead.
 */
export async function expectHeadersOnTheirTables(page: Page): Promise<void> {
  await page.evaluate(() => window.scrollTo(0, 0));
  const misplaced = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLTableElement>('table.sheet')]
      .filter((table) => table.getClientRects().length > 0)
      .flatMap((table) => {
        const header = table.querySelector<HTMLTableCellElement>('tr:first-child > th');
        if (!header) return [];
        const offset = header.getBoundingClientRect().top - table.getBoundingClientRect().top;
        if (Math.abs(offset) <= 1) return [];
        const where = table.parentElement?.closest('[id], [class]');
        return [`${where?.id || where?.className}: header ${Math.round(offset)}px below its table top`];
      }),
  );
  expect(misplaced).toEqual([]);
}
