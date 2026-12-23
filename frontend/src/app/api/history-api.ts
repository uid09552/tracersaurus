import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { Change, ChangePage } from './generated/types.gen';

export type ChangeInfo = Change;

export interface HistoryFilter {
  q?: string;
  entity?: string;
  serviceId?: string;
  serviceVersionId?: string;
  from?: string;
  to?: string;
}

/** The change history, newest first. Read only. */
export interface HistoryApi {
  list(filter: HistoryFilter, cursor?: string): Promise<ChangePage>;
}
export const HISTORY_API = new InjectionToken<HistoryApi>('HISTORY_API');

export function createHistoryApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): HistoryApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async list(filter, cursor) {
      const set = Object.entries(filter).filter(([, value]) => value);
      const result = await client.get<{ 200: ChangePage }>({
        url: '/changes',
        query: { limit: 50, ...Object.fromEntries(set), ...(cursor ? { cursor } : {}) },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
  };
}

export function provideHistoryApi(): Provider {
  return {
    provide: HISTORY_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createHistoryApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
