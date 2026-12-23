import type { Page, Request } from '@playwright/test';

export interface Scenario {
  /** Roles of the caller; `dev` runs the UI against a dev-mode server (no login). */
  roles: ('user' | 'viewer')[];
  devMode?: boolean;
  /** Answer `GET /me` with a problem response instead. */
  meError?: { status: number; title: string; traceId: string };
  /** The projects the API starts with. Default: two, for the shell tests. */
  projects?: { name: string; labels: string[]; archived?: boolean }[];
  /** Answer `GET /projects` with a problem response instead. */
  listError?: { status: number; title: string; traceId: string };
}

interface MockProject {
  id: string;
  name: string;
  description?: string;
  labels: string[];
  archived: boolean;
  version: number;
}

const LABEL = /^[a-z0-9][a-z0-9._-]{0,62}$/;
const problem = (status: number, title: string, extra: object = {}) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId: 'trace-mock', ...extra },
});
const view = (p: MockProject, index = 0) => ({
  id: p.id,
  name: p.name,
  ...(p.description ? { description: p.description } : {}),
  labels: p.labels,
  archived: p.archived,
  audit: {
    createdAt: `2026-01-${String(index + 1).padStart(2, '0')}T00:00:00Z`,
    createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
  },
});

/** What the API saw, so tests can assert that the UI sends no token, only the CSRF header. */
export interface Seen {
  meAuthorization: (string | undefined)[];
  meCsrf: (string | undefined)[];
  logouts: number;
}

/**
 * The UI behind the gateway (ADR 0020): the gateway has already signed the
 * user in and adds the token itself, so the page sees only the API and `/logout`.
 */
export async function mockBackend(page: Page, scenario: Scenario): Promise<Seen> {
  const seen: Seen = { meAuthorization: [], meCsrf: [], logouts: 0 };

  await page.route('**/config.json', (route) => route.fulfill({ json: { apiBasePath: '/api' } }));

  // The gateway ends the session and the identity provider returns to the Signed-out page.
  await page.route('**/logout', (route) => {
    seen.logouts += 1;
    return route.fulfill({ status: 302, headers: { location: '/signed-out' } });
  });

  await page.route('**/api/v1/me', (route) => {
    const request: Request = route.request();
    seen.meAuthorization.push(request.headers()['authorization']);
    seen.meCsrf.push(request.headers()['x-tracersaurus-csrf']);
    if (scenario.meError) {
      return route.fulfill({
        status: scenario.meError.status,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: scenario.meError.title,
          status: scenario.meError.status,
          traceId: scenario.meError.traceId,
        },
      });
    }
    return route.fulfill({
      json: {
        subject: 'user-1',
        authMethod: scenario.devMode ? 'dev' : 'jwt',
        devMode: scenario.devMode ?? false,
        displayName: 'Release Manager',
        tenant: { id: '0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f', name: 'Acme' },
        roles: scenario.roles,
      },
    });
  });

  const store: MockProject[] = (
    scenario.projects ?? [
      { name: 'Payments', labels: [] },
      { name: 'Checkout', labels: [] },
    ]
  ).map((p, i) => ({
    id: `00000000-0000-4000-8000-${String(i + 1).padStart(12, '0')}`,
    archived: false,
    version: 1,
    ...p,
  }));

  await page.route(/\/api\/v1\/projects(\?.*)?$/, async (route) => {
    const request = route.request();
    if (request.method() === 'POST') {
      const body = request.postDataJSON() as {
        name: string;
        description?: string;
        labels?: string[];
      };
      const errors = (body.labels ?? []).flatMap((l, i) =>
        LABEL.test(l)
          ? []
          : [
              {
                pointer: `/labels/${i}`,
                message: 'label must be lowercase letters, digits, dots, dashes',
              },
            ],
      );
      if (errors.length > 0)
        return route.fulfill(problem(422, 'Unprocessable request', { errors }));
      if (store.some((p) => p.name === body.name)) {
        return route.fulfill(
          problem(409, 'Conflict', { detail: 'a project with this name already exists' }),
        );
      }
      const created: MockProject = {
        id: `00000000-0000-4000-8000-${String(store.length + 1).padStart(12, '0')}`,
        name: body.name,
        description: body.description,
        labels: body.labels ?? [],
        archived: false,
        version: 1,
      };
      store.push(created);
      return route.fulfill({
        status: 201,
        headers: { etag: `"${created.version}"` },
        json: view(created),
      });
    }
    if (scenario.listError) {
      return route.fulfill(
        problem(scenario.listError.status, scenario.listError.title, {
          traceId: scenario.listError.traceId,
        }),
      );
    }
    const url = new URL(request.url());
    const q = url.searchParams.get('q')?.toLowerCase();
    const labels = url.searchParams.getAll('label');
    const items = store
      .filter((p) => p.archived === (url.searchParams.get('archived') === 'true'))
      .filter((p) => !q || p.name.toLowerCase().includes(q))
      .filter((p) => labels.every((l) => p.labels.includes(l)))
      .map((p) => ({ p, at: store.indexOf(p) }));
    const sort = url.searchParams.get('sort') ?? 'name';
    const key = sort.replace('-', '');
    items.sort((a, b) => (key === 'createdAt' ? a.at - b.at : a.p.name.localeCompare(b.p.name)));
    if (sort.startsWith('-')) items.reverse();
    return route.fulfill({ json: { items: items.map(({ p, at }) => view(p, at)) } });
  });

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+$/, async (route) => {
    const request = route.request();
    const id = request.url().split('/').pop();
    const found = store.find((p) => p.id === id);
    if (!found) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'DELETE') {
      if (request.headers()['if-match'] !== `"${found.version}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      if (!found.archived) return route.fulfill(problem(409, 'Conflict'));
      store.splice(store.indexOf(found), 1);
      return route.fulfill({ status: 204 });
    }
    if (request.method() === 'PATCH') {
      if (request.headers()['if-match'] !== `"${found.version}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const body = request.postDataJSON() as Partial<MockProject>;
      Object.assign(found, body, { version: found.version + 1 });
    }
    return route.fulfill({ headers: { etag: `"${found.version}"` }, json: view(found) });
  });

  await page.route(/\/api\/v1\/labels(\?.*)?$/, (route) => {
    const counts = new Map<string, number>();
    for (const p of store.filter((p) => !p.archived)) {
      for (const l of p.labels) counts.set(l, (counts.get(l) ?? 0) + 1);
    }
    const items = [...counts]
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([label, count]) => ({ label, count }));
    return route.fulfill({ json: { items } });
  });

  return seen;
}
