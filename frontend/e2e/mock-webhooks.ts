import type { Page } from '@playwright/test';

/** The webhook endpoints behind the project settings (REQ-WHK-010), in memory. */

interface MockWebhook {
  id: string;
  name: string;
  host: string;
  events: string[];
  active: boolean;
  pausedAt?: string;
  version: number;
}

interface MockDelivery {
  id: string;
  type: string;
  stageEventId: string;
  state: 'waiting' | 'succeeded' | 'failed';
  attempts: number;
  lastStatusCode?: number;
  lastError?: string;
  createdAt: string;
}

export interface Webhooks {
  webhooks: MockWebhook[];
  deliveries: Map<string, MockDelivery[]>;
  /** Every write, in order, with its body and `If-Match`. */
  writes: { method: string; body: unknown; ifMatch?: string }[];
  secrets: string[];
  /** The operator allows no host. */
  disabled: boolean;
}

const problem = (status: number, title: string, extra: object = {}) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId: 'trace-mock', ...extra },
});

export const RELAY_ID = '40000000-0000-4000-8000-000000000001';

export async function mockWebhooks(
  page: Page,
  initial: Partial<MockWebhook>[] = [],
): Promise<Webhooks> {
  let counter = 0;
  const make = (partial: Partial<MockWebhook>): MockWebhook => ({
    id: `40000000-0000-4000-8000-${String(++counter).padStart(12, '0')}`,
    name: 'relay',
    host: 'hooks.example.com',
    events: ['release.recorded'],
    active: true,
    version: 1,
    ...partial,
  });
  const state: Webhooks = {
    webhooks: initial.map(make),
    deliveries: new Map(),
    writes: [],
    secrets: [],
    disabled: false,
  };
  const view = (w: MockWebhook) => ({
    id: w.id,
    projectId: '00000000-0000-4000-8000-000000000001',
    name: w.name,
    host: w.host,
    events: w.events,
    active: w.active,
    ...(w.pausedAt ? { pausedAt: w.pausedAt } : {}),
    audit: {
      createdAt: '2027-01-01T00:00:00Z',
      createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
    },
  });
  const hostOf = (url: string) => new URL(url).host;
  const refused = (url: string) =>
    !url.startsWith('https://') || hostOf(url) !== 'hooks.example.com';
  const badAddress = problem(422, 'Unprocessable request', {
    errors: [{ pointer: '/url', message: 'the host is not allowed' }],
  });

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/webhooks(\?.*)?$/, (route) => {
    const request = route.request();
    if (request.method() !== 'POST') {
      return route.fulfill({ json: { items: state.webhooks.map(view) } });
    }
    const body = request.postDataJSON() as {
      name: string;
      url: string;
      events: string[];
      active: boolean;
    };
    state.writes.push({ method: 'POST', body });
    if (state.disabled) {
      return route.fulfill(
        problem(409, 'Webhooks disabled', {
          type: 'https://tracersaurus.dev/problems/webhooks-disabled',
        }),
      );
    }
    if (refused(body.url)) return route.fulfill(badAddress);
    const made = make({
      name: body.name,
      host: hostOf(body.url),
      events: body.events,
      active: body.active,
    });
    state.webhooks.push(made);
    const secret = `whsec_${'c2VjcmV0'.repeat(5)}${made.id.slice(-2)}`;
    state.secrets.push(secret);
    return route.fulfill({
      status: 201,
      headers: { etag: '"1"', 'cache-control': 'no-store' },
      json: { webhook: view(made), secret },
    });
  });

  await page.route(/\/api\/v1\/webhooks\/[0-9a-f-]+$/, (route) => {
    const request = route.request();
    const found = state.webhooks.find((w) => request.url().endsWith(w.id));
    if (!found) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'DELETE') {
      state.writes.push({ method: 'DELETE', body: null });
      state.webhooks.splice(state.webhooks.indexOf(found), 1);
      return route.fulfill({ status: 204 });
    }
    if (request.method() === 'PATCH') {
      const body = request.postDataJSON() as Partial<MockWebhook> & { url?: string };
      const ifMatch = request.headers()['if-match'];
      state.writes.push({ method: 'PATCH', body, ifMatch });
      if (ifMatch !== `"${found.version}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const { url, name, events, active } = body;
      if (url !== undefined && refused(url)) return route.fulfill(badAddress);
      // Only the fields of the contract: the host comes from the checked address.
      Object.assign(
        found,
        name === undefined ? {} : { name },
        events === undefined ? {} : { events },
        active === undefined ? {} : { active },
        url === undefined ? {} : { host: hostOf(url) },
        { version: found.version + 1 },
      );
      if (body.active) delete found.pausedAt;
    }
    return route.fulfill({ headers: { etag: `"${found.version}"` }, json: view(found) });
  });

  await page.route(/\/api\/v1\/webhooks\/[0-9a-f-]+\/deliveries(\?.*)?$/, (route) => {
    const url = new URL(route.request().url());
    const id = url.pathname.split('/').at(-2) ?? '';
    const limit = Number(url.searchParams.get('limit'));
    return route.fulfill({ json: { items: (state.deliveries.get(id) ?? []).slice(0, limit) } });
  });

  return state;
}
