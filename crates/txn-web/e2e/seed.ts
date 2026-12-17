// A little data, put in through the API before the tests run, so Summary has
// balances, a chart, month comparisons (with tooltips) and a Jan-Dec grid.

import { PASSWORD, USERNAME } from './config';

/** `YYYY-MM-DD` of a local date. */
export function isoDate(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Day `day` of the month `offset` months from today's. */
function dayOfMonth(offset: number, day: number): string {
  const today = new Date();
  return isoDate(new Date(today.getFullYear(), today.getMonth() + offset, day));
}

interface Draft {
  date: string;
  memo: string;
  /** Whole cents. */
  amount: number;
  category: string;
  from_account: string;
  to_account: string;
}

const UNTRACKED = ['Opening Balance', 'Employer', 'Grocer', 'Landlord'];

function drafts(): Draft[] {
  const t = (offset: number, day: number, memo: string, amount: number, category: string, from: string, to: string) => ({
    date: dayOfMonth(offset, day),
    memo,
    amount,
    category,
    from_account: from,
    to_account: to,
  });
  return [
    t(-1, 1, 'Opening balance', 250_000, 'Start', 'Opening Balance', 'Checking'),
    t(-1, 1, 'Rent', 100_000, 'Rent', 'Checking', 'Landlord'),
    t(-1, 5, 'Groceries', 12_050, 'Groceries', 'Checking', 'Grocer'),
    t(-1, 15, 'Pay', 180_000, 'Pay', 'Employer', 'Checking'),
    t(0, 1, 'Rent', 100_000, 'Rent', 'Checking', 'Landlord'),
    t(0, 1, 'Groceries', 30_525, 'Groceries', 'Checking', 'Grocer'),
    t(0, 1, 'Pay', 180_000, 'Pay', 'Employer', 'Checking'),
  ];
}

async function call(base: string, token: string, method: string, route: string, body?: unknown): Promise<unknown> {
  const response = await fetch(`${base}/api${route}`, {
    method,
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${method} ${route}: ${response.status} ${await response.text()}`);
  const text = await response.text();
  return text ? JSON.parse(text) : undefined;
}

/** Signs in as the test user and adds the seed transactions; payees are untracked. */
export async function seed(base: string): Promise<void> {
  const session = await fetch(`${base}/api/session`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username: USERNAME, password: PASSWORD }),
  });
  if (!session.ok) throw new Error(`sign-in for seeding failed: ${session.status} ${await session.text()}`);
  const { token } = (await session.json()) as { token: string };
  for (const draft of drafts()) {
    await call(base, token, 'POST', '/transactions', draft);
  }
  const accounts = (await call(base, token, 'GET', '/accounts')) as { id: number; name: string }[];
  for (const account of accounts.filter((a) => UNTRACKED.includes(a.name))) {
    await call(base, token, 'PATCH', `/accounts/${account.id}`, { tracked: false });
  }
  await call(base, token, 'DELETE', '/session');
}
