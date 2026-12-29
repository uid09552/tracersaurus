import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';
import type { ReleaseDetail } from '../../api/generated/types.gen';

/** Says that a side was cut at 100, so it is never taken for all of them. */
@Component({
  selector: 'app-truncated-note',
  imports: [RouterLink],
  template: `
    @if (cut().length > 0) {
      <p data-testid="truncated">
        @for (text of cut(); track text) {
          {{ text }}
        }
        <a
          [routerLink]="[
            '/projects',
            detail().release.projectId,
            'versions',
            detail().release.serviceVersionId,
          ]"
          >See the version page</a
        >
      </p>
    }
  `,
  styles: `
    p {
      padding: 8px 12px;
      border: 2px solid var(--cs-warn-text);
      border-radius: 12px;
      background: var(--cs-warn-bg);
    }
  `,
})
export class TruncatedNote {
  readonly detail = input.required<ReleaseDetail>();

  protected readonly cut = computed(() => {
    const d = this.detail();
    if (!d.release.linksTruncated) return [];
    return [
      ...(d.release.upstreamCount >= 100
        ? ['More than 100 upstream releases; 100 are shown.']
        : []),
      ...(d.release.downstreamCount >= 100
        ? ['More than 100 downstream releases; 100 are shown.']
        : []),
    ];
  });
}
