import { formatDate } from '../../shared/dates';
import { CUSTOM_ELEMENTS_SCHEMA, Component, input, output } from '@angular/core';
import type { TrainInfo } from '../../api/trains-api';
import { Icon } from './icon';
import { type StageProgress, type TrainStatus } from './overview.logic';

const LABEL: Record<TrainStatus, string> = {
  released: 'Released',
  delayed: 'Delayed',
  'on-track': 'On Track',
};

/** The overview of the selected train: stage progress and the other trains of the project (REQ-DSH-022 to 024, 031, 032). */
@Component({
  selector: 'app-train-overview',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [Icon],
  template: `
    <section class="card" data-testid="train-overview" aria-labelledby="overview-title">
      <h2 id="overview-title">
        <app-icon name="train" [size]="22" class="accent" /> Release Train Overview
      </h2>
      @if (error(); as e) {
        <p role="alert" data-testid="overview-error">{{ e.title }}</p>
        @if (e.traceId) {
          <p data-testid="overview-error-trace-id">
            Trace ID: <code>{{ e.traceId }}</code>
          </p>
        }
      } @else {
        @if (trainName(); as name) {
          <div class="title">
            <p class="name" data-testid="overview-train" (contextmenu)="menuAt($event, trainId())">
              {{ name }}
            </p>
            @if (status(); as s) {
              <span [class]="'status ' + s" data-testid="train-status">
                {{ label(s) }}
                @if (s !== 'delayed') {
                  <app-icon name="check" [size]="14" />
                }
              </span>
            }
          </div>
        }
        <ol class="steps" data-testid="overview-steps">
          @for (p of progress(); track p.stage; let i = $index) {
            <li
              data-testid="progress-step"
              [attr.data-stage]="p.stage"
              [attr.data-state]="p.state"
              [class]="'step tone-' + (i % 4) + ' ' + p.state"
            >
              <span class="dot">
                @if (p.state === 'done') {
                  <app-icon name="check" [size]="12" />
                }
              </span>
              <span class="stage">{{ p.stage }}</span>
              <span class="text">{{ text(p) }}</span>
            </li>
          }
        </ol>
        <div class="related-head">
          <h3>Related Releases</h3>
          <a
            class="more"
            href="#"
            data-testid="view-all"
            (click)="viewAll.emit(); $event.preventDefault()"
            >View all <app-icon name="arrow" [size]="14"
          /></a>
        </div>
        <ul class="related">
          @for (t of related(); track t.id) {
            <li data-testid="related-train" (contextmenu)="menuAt($event, t.id)">
              <app-icon name="train" [size]="20" class="accent" />
              <button type="button" data-testid="related-choose" (click)="choose.emit(t.id)">
                {{ t.name }}
              </button>
              <span class="date">{{ formatDate(t.startDate) }} to {{ formatDate(t.endDate) }}</span>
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
      container-type: inline-size;
      background: var(--cs-container);
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 1.25rem;
      color: var(--cs-heading);
    }
    h2 {
      display: flex;
      align-items: center;
      gap: 0.6rem;
      margin: 0 0 1rem;
      font-size: 1.05rem;
      font-weight: 700;
    }
    h3 {
      margin: 0;
      font-size: 1rem;
      font-weight: 700;
    }
    .accent {
      color: var(--cs-accent);
    }
    .title {
      display: flex;
      align-items: center;
      gap: 0.75rem;
      margin-bottom: 1.25rem;
    }
    .name {
      margin: 0;
      font-size: 1.4rem;
      font-weight: 700;
    }
    .status {
      display: inline-flex;
      align-items: center;
      gap: 0.25rem;
      border-radius: 999px;
      padding: 0.15rem 0.7rem;
      font-size: 0.8rem;
      font-weight: 500;
      background: var(--cs-ok-bg);
      color: var(--cs-ok-text);
      border: 1px solid #8fd3a9;
    }
    .status.delayed {
      background: var(--cs-err-bg);
      color: var(--cs-err-text);
      border-color: #f1a9a4;
    }
    .steps {
      display: flex;
      list-style: none;
      margin: 0 0 1.5rem;
      padding: 0;
    }
    .step {
      position: relative;
      flex: 1;
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: 0.2rem;
      padding-top: 1.5rem;
      text-align: center;
      font-size: 0.85rem;
    }
    .step::before {
      content: '';
      position: absolute;
      top: 0.5rem;
      left: 0;
      right: 0;
      height: 2px;
      background: #3f8cf0;
    }
    .step.tone-1::before {
      background: #f7a53a;
    }
    .step.tone-2::before {
      background: #55c27e;
    }
    .step:first-child::before {
      left: 50%;
    }
    .step:last-child::before {
      right: 50%;
    }
    .dot {
      position: absolute;
      top: 0;
      width: 1.1rem;
      height: 1.1rem;
      border-radius: 50%;
      background: #3f8cf0;
      border: 2px solid #fff;
      box-shadow: 0 0 0 1px #3f8cf0;
      color: #fff;
      display: inline-flex;
      align-items: center;
      justify-content: center;
    }
    .tone-1 .dot {
      background: #f7a53a;
      box-shadow: 0 0 0 1px #f7a53a;
    }
    .tone-2 .dot {
      background: #55c27e;
      box-shadow: 0 0 0 1px #55c27e;
    }
    .step.skipped .dot,
    .step.expected .dot,
    .step.open .dot {
      background: var(--cs-container);
    }
    .stage {
      font-weight: 500;
      text-transform: capitalize;
    }
    .text {
      color: var(--cs-secondary);
    }
    .related-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      margin-bottom: 0.5rem;
    }
    .more {
      display: inline-flex;
      align-items: center;
      gap: 0.25rem;
      color: var(--cs-accent);
      font-size: 0.875rem;
      text-decoration: none;
    }
    .more:hover {
      text-decoration: underline;
    }
    .related {
      list-style: none;
      margin: 0;
      padding: 0;
    }
    .related li {
      display: flex;
      align-items: center;
      flex-wrap: wrap;
      gap: 0.75rem;
      padding: 0.65rem 0;
      border-top: 1px solid var(--cs-border);
    }
    .related button {
      all: unset;
      cursor: pointer;
      font-weight: 500;
      white-space: nowrap;
    }
    .related button:hover {
      text-decoration: underline;
    }
    .date {
      margin-inline-start: auto;
      color: var(--cs-secondary);
      font-size: 0.8rem;
      white-space: nowrap;
    }
    /* Too narrow for a date under each step: the steps stack, with the date on the right. */
    @container (max-width: 30rem) {
      .steps {
        flex-direction: column;
      }
      .step {
        flex-direction: row;
        gap: 0.5rem;
        padding: 0.45rem 0 0.45rem 2rem;
        text-align: start;
      }
      .step::before,
      .step:first-child::before,
      .step:last-child::before {
        top: 0;
        bottom: 0;
        left: calc(0.55rem + 1px);
        right: auto;
        width: 2px;
        height: auto;
      }
      .step:first-child::before {
        top: 50%;
      }
      .step:last-child::before {
        bottom: 50%;
      }
      .dot {
        top: 50%;
        left: 0;
        transform: translateY(-50%);
      }
      .text {
        margin-inline-start: auto;
      }
    }
    button:focus-visible,
    a:focus-visible {
      outline: 2px solid #1f6fe0;
      outline-offset: 2px;
    }
  `,
})
export class TrainOverview {
  protected readonly formatDate = formatDate;
  readonly trainName = input<string>();
  readonly trainId = input<string>();
  readonly progress = input<StageProgress[]>([]);
  readonly status = input<TrainStatus>();
  readonly related = input<TrainInfo[]>([]);
  readonly error = input<{ title: string; traceId?: string } | null>(null);
  readonly choose = output<string>();
  /** "View all" was chosen: the project's list of release trains. */
  readonly viewAll = output<void>();
  /** A context menu was asked for on a train (REQ-DSH-031). */
  readonly menu = output<{ trainId: string; x: number; y: number }>();

  protected label(status: TrainStatus): string {
    return LABEL[status];
  }

  protected menuAt(event: MouseEvent, id: string | undefined): void {
    if (!id) return;
    event.preventDefault();
    event.stopPropagation();
    this.menu.emit({ trainId: id, x: event.clientX, y: event.clientY });
  }

  protected text(p: StageProgress): string {
    if (p.state === 'done') return '✓ Done';
    if (p.state === 'skipped') return 'Skipped';
    return p.state === 'expected' ? `Expected ${formatDate(p.date)}` : 'No date yet';
  }
}
