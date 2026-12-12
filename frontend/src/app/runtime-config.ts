import { InjectionToken } from '@angular/core';

/**
 * Settings that differ per environment. The container writes `/config.json` at
 * start from environment variables (frontend/docker/entrypoint.sh), so one image
 * works everywhere; `ng serve` uses public/config.json.
 */
export interface RuntimeConfig {
  oidcAuthority: string;
  oidcClientId: string;
  oidcAudience: string;
  apiBasePath: string;
}

export const RUNTIME_CONFIG = new InjectionToken<RuntimeConfig>('RUNTIME_CONFIG');

const KEYS = ['oidcAuthority', 'oidcClientId', 'oidcAudience', 'apiBasePath'] as const;

/** Loads `/config.json`; called once before bootstrap. Rejects on any invalid setting. */
export async function loadRuntimeConfig(fetchFn: typeof fetch = fetch): Promise<RuntimeConfig> {
  const response = await fetchFn('/config.json', { cache: 'no-store' });
  if (!response.ok) {
    throw new Error(`cannot load /config.json: HTTP ${response.status}`);
  }
  const raw = (await response.json()) as Record<string, unknown>;

  const config = {} as RuntimeConfig;
  for (const key of KEYS) {
    const value = raw[key];
    if (typeof value !== 'string') {
      throw new Error(`/config.json: ${key} must be a string`);
    }
    config[key] = value;
  }
  if (!config.apiBasePath.startsWith('/') || config.apiBasePath.startsWith('//')) {
    throw new Error('/config.json: apiBasePath must be an absolute path on this origin');
  }
  return config;
}
