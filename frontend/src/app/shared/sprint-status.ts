import { CUSTOM_ELEMENTS_SCHEMA, Component, computed, input, output } from '@angular/core';
import type { SprintLoad } from '../api/sprint-schedules';

@Component({
  selector: 'app-sprint-status',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    @for (entry of entries(); track entry[0]) {
      @if (entry[1].status === 'loading') {
        <p role="status" aria-busy="true">Loading sprint schedule…</p>
      } @else if (entry[1].status === 'error') {
        <p role="alert">
          Sprint schedule for project {{ entry[0] }} could not be loaded:
          {{ entry[1].error.title }}
          @if (entry[1].error.traceId) {
            (trace {{ entry[1].error.traceId }})
          }
          <ix-button variant="secondary" (click)="retry.emit(entry[0])">Retry</ix-button>
        </p>
      }
    }
  `,
})
export class SprintStatus {
  readonly states = input.required<ReadonlyMap<string, SprintLoad>>();
  readonly retry = output<string>();
  protected readonly entries = computed(() => [...this.states().entries()]);
}
