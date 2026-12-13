import { InMemoryWebStorage, UserManagerSettings, WebStorageStateStore } from 'oidc-client-ts';
import { RuntimeConfig } from '../runtime-config';
import { CALLBACK_PATH } from './return-url';

/**
 * Authorization code flow with PKCE (oidc-client-ts always sends an S256
 * challenge). Tokens live in memory only. The short-lived sign-in state (state,
 * nonce, code verifier) must survive the redirect to the identity provider, so
 * it alone uses session storage; it holds no token.
 */
export function userManagerSettings(config: RuntimeConfig, origin: string): UserManagerSettings {
  return {
    authority: config.oidcAuthority,
    client_id: config.oidcClientId,
    redirect_uri: `${origin}${CALLBACK_PATH}`,
    post_logout_redirect_uri: `${origin}/signed-out`,
    response_type: 'code',
    scope: 'openid profile',
    extraQueryParams: config.oidcAudience ? { audience: config.oidcAudience } : undefined,
    automaticSilentRenew: true,
    userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() }),
    stateStore: new WebStorageStateStore({ store: window.sessionStorage }),
  };
}
