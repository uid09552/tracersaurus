import { InMemoryWebStorage } from 'oidc-client-ts';
import { RuntimeConfig } from '../runtime-config';
import { userManagerSettings } from './auth.settings';

const config: RuntimeConfig = {
  oidcAuthority: 'https://idp.example.org/realms/t',
  oidcClientId: 'tracersaurus-ui',
  oidcAudience: 'tracersaurus',
  apiBasePath: '/api',
};

describe('userManagerSettings', () => {
  const s = userManagerSettings(config, 'https://app.example.org');

  it('uses the authorization code flow with the configured client', () => {
    expect(s.response_type).toBe('code');
    expect(s.authority).toBe(config.oidcAuthority);
    expect(s.client_id).toBe('tracersaurus-ui');
    expect(s.scope).toContain('openid');
  });

  it('returns to this origin', () => {
    expect(s.redirect_uri).toBe('https://app.example.org/auth/callback');
    expect(s.post_logout_redirect_uri).toBe('https://app.example.org/signed-out');
  });

  it('asks for the API audience', () => {
    expect(s.extraQueryParams).toEqual({ audience: 'tracersaurus' });
  });

  it('keeps tokens in memory, never in web storage', () => {
    expect((s.userStore as unknown as { _store: unknown })._store).toBeInstanceOf(
      InMemoryWebStorage,
    );
  });

  it('keeps only the short-lived sign-in state in session storage', () => {
    expect((s.stateStore as unknown as { _store: unknown })._store).toBe(window.sessionStorage);
  });

  it('renews silently before expiry', () => {
    expect(s.automaticSilentRenew).toBe(true);
  });

  it('sends no audience parameter when none is configured', () => {
    const none = userManagerSettings({ ...config, oidcAudience: '' }, 'https://app.example.org');
    expect(none.extraQueryParams).toBeUndefined();
  });
});
