import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { ApiError, CSRF_HEADER, makeClient, toError, type OnUnauthorized } from './api';
import type { Problem, Sbom, SbomPage } from './generated/types.gen';

export type SbomItem = Sbom;

export interface SbomsApi {
  list(versionId: string): Promise<SbomItem[]>;
  get(sbomId: string): Promise<SbomItem>;
  /** Uploads the file as it is; `progress` gets 0 to 1 while the bytes go out. */
  upload(versionId: string, file: File, progress: (fraction: number) => void): Promise<SbomItem>;
  /** The stored bytes, for a download. */
  download(sbomId: string): Promise<Blob>;
}
export const SBOMS_API = new InjectionToken<SbomsApi>('SBOMS_API');

const MEDIA = {
  cyclonedx: 'application/vnd.cyclonedx+json',
  spdx: 'application/spdx+json',
} as const;

/** Which media type the API needs for a file: SPDX documents say so in the name or the body. */
export function mediaTypeOf(name: string, text: string): string {
  const head = text.slice(0, 4096);
  if (/"spdxVersion"/.test(head) || /spdx/i.test(name)) return MEDIA.spdx;
  return MEDIA.cyclonedx;
}

function problemOf(status: number, body: string): ApiError {
  let problem: Partial<Problem> = {};
  try {
    problem = JSON.parse(body) as Partial<Problem>;
  } catch {
    // not JSON: keep the status only
  }
  return new ApiError(
    status,
    problem.title ?? 'Upload failed',
    problem.traceId,
    problem.detail,
    problem.errors ?? [],
  );
}

/** Uses the generated client for reads; the upload needs `XMLHttpRequest` for progress. */
export function createSbomsApi(config: RuntimeConfig, onUnauthorized?: OnUnauthorized): SbomsApi {
  const client = makeClient(config, onUnauthorized);
  const base = `${config.apiBasePath}/v1`;
  return {
    async list(versionId) {
      const result = await client.get<{ 200: SbomPage }>({
        url: '/service-versions/{serviceVersionId}/sboms',
        path: { serviceVersionId: versionId },
        query: { limit: 50 },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data.items;
    },
    async get(sbomId) {
      const result = await client.get<{ 200: SbomItem }>({
        url: '/sboms/{sbomId}',
        path: { sbomId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async upload(versionId, file, progress) {
      const text = await file.text();
      const type = mediaTypeOf(file.name, text);
      return new Promise<SbomItem>((resolve, reject) => {
        const request = new XMLHttpRequest();
        request.open('POST', `${base}/service-versions/${encodeURIComponent(versionId)}/sboms`);
        request.setRequestHeader('Content-Type', type);
        request.setRequestHeader(CSRF_HEADER.name, CSRF_HEADER.value);
        request.upload.onprogress = (event) => {
          if (event.lengthComputable) progress(event.loaded / event.total);
        };
        request.onload = () => {
          if (request.status === 200 || request.status === 202) {
            progress(1);
            resolve(JSON.parse(request.responseText) as SbomItem);
          } else {
            if (request.status === 401) onUnauthorized?.();
            reject(problemOf(request.status, request.responseText));
          }
        };
        request.onerror = () => reject(new ApiError(0, 'Upload failed'));
        request.send(text);
      });
    },
    async download(sbomId) {
      const response = await fetch(`${base}/sboms/${encodeURIComponent(sbomId)}/content`, {
        headers: { [CSRF_HEADER.name]: CSRF_HEADER.value },
        credentials: 'same-origin',
      });
      if (response.status === 401) onUnauthorized?.();
      if (!response.ok) throw problemOf(response.status, await response.text());
      return response.blob();
    },
  };
}

export function provideSbomsApi(): Provider {
  return {
    provide: SBOMS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createSbomsApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
