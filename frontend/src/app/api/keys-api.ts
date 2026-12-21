import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { ApiKey, ApiKeyCreate, ApiKeyCreated, ApiKeyPage } from './generated/types.gen';

export type KeyInfo = ApiKey;
export type NewKey = ApiKeyCreate;
export type CreatedKey = ApiKeyCreated;

/** The caller's own API keys (T4.7). The server decides what is allowed. */
export interface KeysApi {
  list(cursor?: string): Promise<ApiKeyPage>;
  create(body: NewKey): Promise<CreatedKey>;
  revoke(id: string): Promise<void>;
}
export const KEYS_API = new InjectionToken<KeysApi>('KEYS_API');

/**
 * Uses the generated client directly, not a function of `sdk.gen`: that module
 * is shared and would pull the whole SDK into the first bundle (see settings-api).
 */
export function createKeysApi(config: RuntimeConfig, onUnauthorized?: OnUnauthorized): KeysApi {
  const client = makeClient(config, onUnauthorized);
  const json = { 'Content-Type': 'application/json' };
  return {
    async list(cursor) {
      const result = await client.get<{ 200: ApiKeyPage }>({
        url: '/me/api-keys',
        query: { limit: 50, ...(cursor ? { cursor } : {}) },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async create(body) {
      const result = await client.post<{ 201: ApiKeyCreated }>({
        url: '/me/api-keys',
        headers: json,
        body,
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async revoke(id) {
      const { error, response } = await client.delete({
        url: '/me/api-keys/{apiKeyId}',
        path: { apiKeyId: id },
      });
      if (!response?.ok) throw toError(error, response);
    },
  };
}

export function provideKeysApi(): Provider {
  return {
    provide: KEYS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createKeysApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
