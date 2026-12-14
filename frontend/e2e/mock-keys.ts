import type { Page } from '@playwright/test';

/** The personal API key endpoints (T4.7), in memory. */

interface MockKey {
  id: string;
  name: string;
  role: 'user' | 'viewer';
  prefix: string;
  createdAt: string;
  expiresAt: string;
  lastUsedAt?: string;
  revokedAt?: string;
}

const problem = (status: number, title: string, extra: object = {}) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId: 'trace-mock', ...extra },
});

export interface Keys {
  keys: MockKey[];
  /** Request bodies of every create call. */
  created: unknown[];
  /** The one full secret the API ever returned, by key ID. */
  secrets: Map<string, string>;
}

/** `ownRole` is the caller's role: the mock refuses a stronger key, as the server does. */
export async function mockKeys(
  page: Page,
  ownRole: 'user' | 'viewer',
  initial: Partial<MockKey>[] = [],
): Promise<Keys> {
  const state: Keys = { keys: [], created: [], secrets: new Map() };
  let counter = 0;
  const make = (partial: Partial<MockKey>): MockKey => {
    counter += 1;
    const id = `abcdefghij${String(counter).padStart(2, '0')}`;
    return {
      id,
      name: 'key',
      role: 'user',
      prefix: `trsk_${id}`,
      createdAt: '2027-01-01T00:00:00Z',
      expiresAt: '2099-01-01T23:59:59Z',
      ...partial,
    };
  };
  state.keys = initial.map(make);
  const view = (k: MockKey) => ({
    ...k,
    createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
  });

  await page.route(/\/api\/v1\/me\/api-keys(\?.*)?$/, async (route) => {
    const request = route.request();
    if (request.method() === 'POST') {
      const body = request.postDataJSON() as {
        name: string;
        role?: 'user' | 'viewer';
        expiresAt: string;
      };
      state.created.push(body);
      const role = body.role ?? ownRole;
      if (role === 'user' && ownRole === 'viewer') {
        return route.fulfill(
          problem(403, 'Forbidden', { detail: 'a key cannot exceed its owner' }),
        );
      }
      if (new Date(body.expiresAt).getTime() > Date.now() + 365 * 86_400_000) {
        return route.fulfill(
          problem(422, 'Unprocessable request', {
            errors: [{ pointer: '/expiresAt', message: 'at most 365 days ahead' }],
          }),
        );
      }
      const key = make({ name: body.name, role, expiresAt: body.expiresAt });
      state.keys.unshift(key);
      const secret = `${key.prefix}_${'ABCDEFGH'.repeat(6).slice(0, 52)}`;
      state.secrets.set(key.id, secret);
      return route.fulfill({
        status: 201,
        headers: { 'cache-control': 'no-store' },
        json: { apiKey: view(key), secret },
      });
    }
    return route.fulfill({ json: { items: state.keys.map(view) } });
  });

  await page.route(/\/api\/v1\/me\/api-keys\/[a-z0-9]+$/, (route) => {
    const id = route.request().url().split('/').pop();
    const found = state.keys.find((k) => k.id === id);
    if (!found) return route.fulfill(problem(404, 'Not found'));
    found.revokedAt ??= new Date().toISOString();
    return route.fulfill({ status: 204 });
  });

  return state;
}
