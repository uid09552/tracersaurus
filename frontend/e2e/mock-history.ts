import type { Page } from '@playwright/test';

const actor = { kind: 'user', id: 'u-2', displayName: 'Grace' };

const CHANGES = [
  {
    id: '2',
    at: '2027-01-12T09:30:00Z',
    actor,
    entity: 'stageEvent',
    operation: 'update',
    subject: 'shop / orders 2.4.0 prod',
    changes: [{ field: 'plannedDate', from: '2027-02-01', to: '2027-03-15' }],
  },
  {
    id: '1',
    at: '2027-01-11T08:00:00Z',
    actor,
    entity: 'serviceVersion',
    operation: 'update',
    subject: 'shop / orders 2.4.0',
    changes: [{ field: 'releaseNotes', from: 'first', to: 'second' }],
  },
];

/** `GET /changes`; returns the query of every request. */
export async function mockHistory(page: Page): Promise<URLSearchParams[]> {
  const asked: URLSearchParams[] = [];
  await page.route('**/api/v1/changes**', (route) => {
    const query = new URL(route.request().url()).searchParams;
    asked.push(query);
    const q = query.get('q')?.toLowerCase();
    const items = CHANGES.filter((c) => !q || JSON.stringify(c).toLowerCase().includes(q));
    return route.fulfill({ json: { items } });
  });
  return asked;
}
