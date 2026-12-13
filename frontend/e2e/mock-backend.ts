import type { Page, Request } from '@playwright/test';

export interface Scenario {
  /** Roles of the caller; `dev` runs the UI against a dev-mode server (no login). */
  roles: ('user' | 'viewer')[];
  devMode?: boolean;
  /** Answer `GET /me` with a problem response instead. */
  meError?: { status: number; title: string; traceId: string };
  /** The projects the API starts with. Default: two, for the shell tests. */
  projects?: { name: string; labels: string[] }[];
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

const IDP = 'https://idp.test/realms/tracersaurus';
const CLIENT_ID = 'tracersaurus-ui';
export const ACCESS_TOKEN = 'access-token-for-e2e';

const b64 = (value: object) => Buffer.from(JSON.stringify(value)).toString('base64url');

/** What the API saw, so tests can assert on the bearer token. */
export interface Seen {
  meAuthorization: (string | undefined)[];
}

export async function mockBackend(page: Page, scenario: Scenario): Promise<Seen> {
  const seen: Seen = { meAuthorization: [] };
  let nonce = '';

  await page.route('**/config.json', (route) =>
    route.fulfill({
      json: {
        oidcAuthority: scenario.devMode ? '' : IDP,
        oidcClientId: CLIENT_ID,
        oidcAudience: 'tracersaurus',
        apiBasePath: '/api',
      },
    }),
  );

  await page.route(`${IDP}/.well-known/openid-configuration`, (route) =>
    route.fulfill({
      json: {
        issuer: IDP,
        authorization_endpoint: `${IDP}/protocol/openid-connect/auth`,
        token_endpoint: `${IDP}/protocol/openid-connect/token`,
        end_session_endpoint: `${IDP}/protocol/openid-connect/logout`,
        jwks_uri: `${IDP}/protocol/openid-connect/certs`,
        code_challenge_methods_supported: ['S256'],
      },
    }),
  );

  // The identity provider signs the user in at once and returns to the UI.
  await page.route(`${IDP}/protocol/openid-connect/auth*`, (route) => {
    const url = new URL(route.request().url());
    nonce = url.searchParams.get('nonce') ?? '';
    const back = new URL(url.searchParams.get('redirect_uri') ?? '');
    back.searchParams.set('code', 'code-1');
    back.searchParams.set('state', url.searchParams.get('state') ?? '');
    return route.fulfill({ status: 302, headers: { location: back.toString() } });
  });

  await page.route(`${IDP}/protocol/openid-connect/token`, (route) => {
    const now = Math.floor(Date.now() / 1000);
    const idToken = [
      b64({ alg: 'none', typ: 'JWT' }),
      b64({ iss: IDP, sub: 'user-1', aud: CLIENT_ID, nonce, iat: now, exp: now + 300 }),
      '',
    ].join('.');
    return route.fulfill({
      json: {
        access_token: ACCESS_TOKEN,
        token_type: 'Bearer',
        expires_in: 300,
        id_token: idToken,
      },
    });
  });

  await page.route('**/api/v1/me', (route) => {
    const request: Request = route.request();
    seen.meAuthorization.push(request.headers()['authorization']);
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
      .filter((p) => !p.archived)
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
