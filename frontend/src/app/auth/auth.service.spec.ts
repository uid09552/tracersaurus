import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TestBed } from '@angular/core/testing';
import { AuthService, LOGOUT_PATH, NAVIGATION, REAUTH_COOLDOWN_MS } from './auth.service';

/** REQ-AUTH-024 and REQ-AUTH-025: the browser's side of the gateway session. */
describe('AuthService', () => {
  let assign: ReturnType<typeof vi.fn>;
  let reload: ReturnType<typeof vi.fn>;
  let auth: AuthService;

  beforeEach(() => {
    sessionStorage.clear();
    assign = vi.fn();
    reload = vi.fn();
    TestBed.configureTestingModule({
      providers: [{ provide: NAVIGATION, useValue: { assign, reload } }],
    });
    auth = TestBed.inject(AuthService);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('signs out by navigating to the gateway logout path', () => {
    auth.signOut();
    expect(LOGOUT_PATH).toBe('/logout');
    expect(assign).toHaveBeenCalledWith('/logout');
  });

  it('reloads on the first 401, then not again within a minute', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-12-21T10:00:00Z'));
    expect(auth.reauthenticate()).toBe(true);
    expect(reload).toHaveBeenCalledOnce();

    vi.setSystemTime(new Date('2026-12-21T10:00:30Z'));
    expect(auth.reauthenticate()).toBe(false);
    expect(reload).toHaveBeenCalledOnce();

    vi.setSystemTime(new Date(Date.parse('2026-12-21T10:00:00Z') + REAUTH_COOLDOWN_MS + 1));
    expect(auth.reauthenticate()).toBe(true);
    expect(reload).toHaveBeenCalledTimes(2);
  });

  it('still reloads once when session storage is not available', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(auth.reauthenticate()).toBe(true);
    expect(reload).toHaveBeenCalledOnce();
    expect(auth.reauthenticate()).toBe(false);
  });
});
