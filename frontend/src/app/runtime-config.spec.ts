import { loadRuntimeConfig } from './runtime-config';

const valid = { apiBasePath: '/api' };

function respond(body: unknown, status = 200): typeof fetch {
  return vi.fn(async () => new Response(JSON.stringify(body), { status })) as typeof fetch;
}

describe('loadRuntimeConfig', () => {
  it('fetches /config.json without the HTTP cache and returns its settings', async () => {
    const fetchFn = respond(valid);
    await expect(loadRuntimeConfig(fetchFn)).resolves.toEqual(valid);
    expect(fetchFn).toHaveBeenCalledWith('/config.json', { cache: 'no-store' });
  });

  it('rejects when the file is missing', async () => {
    await expect(loadRuntimeConfig(respond({}, 404))).rejects.toThrow(/config\.json.*404/);
  });

  it('rejects a setting that is not a string', async () => {
    await expect(loadRuntimeConfig(respond({ apiBasePath: 42 }))).rejects.toThrow(/apiBasePath/);
  });

  it('rejects an API base path that is not an absolute path', async () => {
    await expect(
      loadRuntimeConfig(respond({ ...valid, apiBasePath: 'https://elsewhere.test/api' })),
    ).rejects.toThrow(/apiBasePath/);
  });

  it('ignores unknown keys, such as the OIDC settings of earlier versions (ADR 0020)', async () => {
    await expect(
      loadRuntimeConfig(respond({ ...valid, oidcAuthority: 'https://idp.test', extra: 'x' })),
    ).resolves.toEqual(valid);
  });
});
