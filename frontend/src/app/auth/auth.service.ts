import { Injectable, inject } from '@angular/core';
import type { User, UserManager } from 'oidc-client-ts';
import { RUNTIME_CONFIG } from '../runtime-config';
import { CALLBACK_PATH, safeReturnUrl } from './return-url';

/**
 * OIDC login. With no `oidcAuthority` configured (a server in dev mode, which
 * has no authentication) the UI sends no token and never redirects. A
 * production deployment without an authority fails closed: `GET /me` answers
 * 401 and the UI shows the error state.
 */
@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly config = inject(RUNTIME_CONFIG);
  private manager: UserManager | null = null;
  private user: User | null = null;

  /** Valid bearer token, or `undefined` when there is none. */
  accessToken(): string | undefined {
    return this.user && !this.user.expired ? this.user.access_token : undefined;
  }

  /**
   * Called once before the first API call. Returns the path to show next.
   * On the callback route it completes the sign-in; otherwise it signs in
   * (redirects) when there is no session. Without a session it never resolves,
   * because the page is leaving.
   */
  async start(path: string): Promise<string> {
    if (!this.enabled) return path;
    // Loaded on demand: the OIDC library stays out of the first bundle's size budget.
    const [{ UserManager }, { userManagerSettings }] = await Promise.all([
      import('oidc-client-ts'),
      import('./auth.settings'),
    ]);
    const manager = new UserManager(userManagerSettings(this.config, window.location.origin));
    this.manager = manager;

    manager.events.addUserLoaded((user) => {
      this.user = user;
    });
    manager.events.addUserUnloaded(() => {
      this.user = null;
    });
    manager.events.addAccessTokenExpired(() => void this.login(this.currentPath()));
    manager.events.addSilentRenewError(() => void this.login(this.currentPath()));

    if (path.startsWith(CALLBACK_PATH)) {
      const user = await manager.signinRedirectCallback();
      this.user = user;
      return safeReturnUrl((user.state as { returnUrl?: string } | undefined)?.returnUrl);
    }
    this.user = await manager.getUser();
    if (!this.user || this.user.expired) {
      await this.login(path);
      return new Promise<string>(() => undefined);
    }
    return path;
  }

  login(returnUrl: string): Promise<void> {
    return this.manager?.signinRedirect({ state: { returnUrl } }) ?? Promise.resolve();
  }

  /** Ends the session at the identity provider, which returns to the Signed-out page. */
  async logout(): Promise<void> {
    if (!this.manager) return;
    this.user = null;
    await this.manager.signoutRedirect();
  }

  get enabled(): boolean {
    return this.config.oidcAuthority !== '';
  }

  private currentPath(): string {
    return window.location.pathname + window.location.search;
  }
}
