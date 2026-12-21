import { Injectable, computed, inject, signal } from '@angular/core';
import { API, ApiError, MeInfo } from '../api/api';

/** The signed-in caller, from `GET /me`. The server still enforces every role. */
@Injectable({ providedIn: 'root' })
export class SessionService {
  private readonly api = inject(API);
  readonly state = signal<'loading' | 'ready' | 'error' | 'signed-out'>('loading');
  readonly me = signal<MeInfo | null>(null);
  readonly error = signal<ApiError | null>(null);

  readonly devMode = computed(() => this.me()?.devMode === true);
  /** Create, edit and delete controls show only for role `user`. */
  readonly canWrite = computed(() => this.me()?.roles.includes('user') === true);
  readonly displayName = computed(() => this.me()?.displayName ?? '');
  readonly tenantName = computed(() => this.me()?.tenant.name ?? '');

  /** On the Signed-out page there is no session to load. */
  signedOut(): void {
    this.me.set(null);
    this.error.set(null);
    this.state.set('signed-out');
  }

  async load(): Promise<void> {
    this.state.set('loading');
    try {
      this.me.set(await this.api.me());
      this.error.set(null);
      this.state.set('ready');
    } catch (e) {
      this.me.set(null);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
      this.state.set('error');
    }
  }
}
