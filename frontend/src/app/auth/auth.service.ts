import { Injectable, InjectionToken, inject } from '@angular/core';

/** Where the gateway ends the session; `logout_path` of the gateway's openid-connect plugin. */
export const LOGOUT_PATH = '/logout';

/** A 401 reloads the page at most this often, so a gateway that keeps refusing cannot loop. */
export const REAUTH_COOLDOWN_MS = 60_000;

/** The navigation calls the service makes; a token so tests can replace them. */
export interface Navigation {
  assign(url: string): void;
  reload(): void;
}
export const NAVIGATION = new InjectionToken<Navigation>('NAVIGATION', {
  providedIn: 'root',
  factory: () => ({
    assign: (url) => window.location.assign(url),
    reload: () => window.location.reload(),
  }),
});

/**
 * The browser's side of authentication (ADR 0020). The gateway runs the OIDC
 * login, keeps the session in an HttpOnly cookie and adds the access token to
 * every API request, so the UI holds no token. That leaves two things to do:
 * end the session, and start a new sign-in when it has ended.
 */
@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly navigation = inject(NAVIGATION);
  /** Kept in memory as well, for browsers that block session storage. */
  private lastReload = 0;

  /** A full navigation: the session is a gateway cookie that nothing in the page can clear. */
  signOut(): void {
    this.navigation.assign(LOGOUT_PATH);
  }

  /**
   * After a 401, reloads the page so the gateway sends the browser to the
   * identity provider. Returns false, and does nothing, if it already did so
   * within the last minute; the caller then shows the error.
   */
  reauthenticate(): boolean {
    const now = Date.now();
    const last = Math.max(Number(read(RELOAD_KEY) ?? 0), this.lastReload);
    if (now - last < REAUTH_COOLDOWN_MS) return false;
    this.lastReload = now;
    write(RELOAD_KEY, String(now));
    this.navigation.reload();
    return true;
  }
}

const RELOAD_KEY = 'tracersaurus:auth-reload-at';

function read(key: string): string | null {
  try {
    return sessionStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    sessionStorage.setItem(key, value);
  } catch {
    /* the in-memory value still throttles until the page reloads */
  }
}
