import { signal } from '@angular/core';
import { ApiError } from '../../api/api';
import type { ReleaseDetail } from '../../api/generated/types.gen';
import type { ReleasesApi } from '../../api/releases-api';
import { Latest } from './latest';

export const asApiError = (e: unknown) =>
  e instanceof ApiError ? e : new ApiError(0, 'Request failed');

/** One release with its links, as the side panel and the graph read it. */
export class ReleaseDetailState {
  readonly detail = signal<ReleaseDetail | null>(null);
  readonly notFound = signal(false);
  readonly error = signal<ApiError | null>(null);
  private readonly latest = new Latest();
  private id = '';

  constructor(private readonly api: ReleasesApi) {}

  /** Reads the release; an answer that a newer request has overtaken is dropped. */
  async load(id: string): Promise<boolean> {
    const current = this.latest.take();
    // Another release: what is shown would be taken for it.
    if (id !== this.id && this.detail()?.release.serviceVersionId !== id) this.notFound.set(false);
    this.id = id;
    this.error.set(null);
    if (!id) {
      this.detail.set(null);
      this.notFound.set(false);
      return false;
    }
    try {
      const detail = await this.api.get(id);
      if (!current()) return false;
      this.detail.set(detail);
      this.notFound.set(false);
      return true;
    } catch (e) {
      if (!current()) return false;
      const error = asApiError(e);
      this.detail.set(null);
      this.notFound.set(error.status === 404);
      this.error.set(error.status === 404 ? null : error);
      return false;
    }
  }
}
