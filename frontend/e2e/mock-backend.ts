import type { Page, Request } from '@playwright/test';

export interface Scenario {
  /** Roles of the caller; `dev` runs the UI against a dev-mode server (no login). */
  roles: ('user' | 'viewer')[];
  devMode?: boolean;
  /** Answer `GET /me` with a problem response instead. */
  meError?: { status: number; title: string; traceId: string };
}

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

  await page.route('**/api/v1/projects?*', (route) =>
    route.fulfill({
      json: {
        items: ['Payments', 'Checkout'].map((name, i) => ({
          id: `00000000-0000-4000-8000-00000000000${i + 1}`,
          name,
          labels: [],
          archived: false,
          audit: {
            createdAt: '2026-01-01T00:00:00Z',
            createdBy: { id: 'user-1', name: 'Release Manager' },
            updatedAt: '2026-01-01T00:00:00Z',
            updatedBy: { id: 'user-1', name: 'Release Manager' },
          },
        })),
      },
    }),
  );

  return seen;
}
