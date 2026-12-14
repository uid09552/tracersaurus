import { CUSTOM_ELEMENTS_SCHEMA, Component, input, output } from '@angular/core';
import type { TrainInfo } from '../../api/trains-api';
import type { StageProgress } from './overview.logic';

/** The overview of the selected train: stage progress and the other trains of the project (REQ-DSH-022 to 024). */
@Component({
  selector: 'app-train-overview',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <section class="card" data-testid="train-overview" aria-labelledby="overview-title">
      <h2 class="ix-text-h2" id="overview-title">Release train overview</h2>
      @if (error(); as e) {
        <p role="alert" data-testid="overview-error">{{ e.title }}</p>
        @if (e.traceId) {
          <p data-testid="overview-error-trace-id">
            Trace ID: <code>{{ e.traceId }}</code>
          </p>
        }
      } @else {
        @if (trainName(); as name) {
          <p
            class="ix-text-h3"
            data-testid="overview-train"
            (contextmenu)="menuAt($event, trainId())"
          >
            {{ name }}
          </p>
        }
        <ix-workflow-steps vertical data-testid="overview-steps">
          @for (p of progress(); track p.stage) {
            <ix-workflow-step
              data-testid="progress-step"
              [attr.data-stage]="p.stage"
              [attr.data-state]="p.state"
              [status]="p.state === 'done' ? 'done' : 'open'"
              [clickable]="false"
            >
              {{ p.stage }}: {{ text(p) }}
            </ix-workflow-step>
          }
        </ix-workflow-steps>
        <h3 class="ix-text-h3">Related releases</h3>
        <ul class="related">
          @for (t of related(); track t.id) {
            <li data-testid="related-train" (contextmenu)="menuAt($event, t.id)">
              <button type="button" data-testid="related-choose" (click)="choose.emit(t.id)">
                {{ t.name }}
              </button>
              <span>{{ t.startDate }} to {{ t.endDate }}</span>
            </li>
          } @empty {
            <li>No other release trains</li>
          }
        </ul>
      }
    </section>
  `,
  styles: `
    .card {
      border: 1px solid var(--si-sys-color-border-3);
      padding: var(--theme-space-4, 1rem);
    }
    .related {
      list-style: none;
      margin: 0;
      padding: 0;
    }
    .related li {
      display: flex;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
      padding-block: var(--theme-space-1, 0.25rem);
    }
    button {
      all: unset;
      cursor: pointer;
      text-decoration: underline;
    }
    button:focus-visible {
      outline: 2px solid var(--si-sys-color-text-primary);
    }
  `,
})
export class TrainOverview {
  readonly trainName = input<string>();
  readonly progress = input<StageProgress[]>([]);
  readonly related = input<TrainInfo[]>([]);
  readonly error = input<{ title: string; traceId?: string } | null>(null);
  readonly trainId = input<string>();
  readonly choose = output<string>();
  /** A context menu was asked for on a train (REQ-DSH-031). */
  readonly menu = output<{ trainId: string; x: number; y: number }>();

  protected menuAt(event: MouseEvent, id: string | undefined): void {
    if (!id) return;
    event.preventDefault();
    event.stopPropagation();
    this.menu.emit({ trainId: id, x: event.clientX, y: event.clientY });
  }

  protected text(p: StageProgress): string {
    if (p.state === 'done') return 'Done';
    return p.state === 'expected' ? `Expected ${p.date}` : 'No date yet';
  }
}
