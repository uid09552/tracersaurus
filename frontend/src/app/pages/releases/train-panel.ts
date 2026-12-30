import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import { Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { SCHEDULE_API, type CalendarMember, type CalendarTrain } from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { formatDate } from '../../shared/dates';
import { progressOf, trainStatus } from '../dashboard/overview.logic';
import { rolledBackNote } from '../versions/versions.logic';
import { Icon } from '../dashboard/icon';
import { stageOrder } from './release-view.logic';

type Tab = 'Overview' | 'Services' | 'Stages';

const STATUS = { released: 'Released', delayed: 'Delayed', 'on-track': 'On track' };
const STAGE = { done: 'Completed', skipped: 'Skipped', expected: 'Planned', open: 'Open' };

/**
 * One release train beside the calendar (REQ-SCH-009). Status and stage
 * progress use the dashboard's rules, so both screens agree.
 */
@Component({
  selector: 'app-train-panel',
  imports: [ErrorState, Icon],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  host: { '(document:keydown.escape)': 'closed.emit()' },
  template: `
    <aside data-testid="train-panel" aria-labelledby="train-panel-heading">
      <header>
        <app-icon name="train" [size]="22" />
        <h2 id="train-panel-heading">
          {{ train() ? 'Release Train ' + train()!.name : 'Release train' }}
        </h2>
        <ix-button variant="secondary" aria-label="Close release train" (click)="closed.emit()"
          ><app-icon name="close"
        /></ix-button>
      </header>
      @if (error(); as e) {
        @if (e.status === 404) {
          <p role="status">Release train not found</p>
        } @else {
          <app-error-state [title]="e.title" [traceId]="e.traceId" />
        }
      } @else if (train(); as t) {
        <p class="status" data-testid="panel-status" [attr.data-status]="status()">
          {{ statusLabel() }}
        </p>
        <div class="tabs" role="group" aria-label="Release train details">
          @for (name of tabs; track name) {
            <button type="button" [attr.aria-pressed]="tab() === name" (click)="tab.set(name)">
              {{ name }}
            </button>
          }
          <button type="button" (click)="openTrain(t)">Timeline</button>
        </div>
        @if (tab() === 'Overview') {
          <h3><app-icon name="calendar" />Schedule</h3>
          <dl>
            <dt>Start</dt>
            <dd>{{ date(t.startDate) }}</dd>
            <dt>Target</dt>
            <dd>{{ date(t.endDate) }}</dd>
            <dt>Status</dt>
            <dd>{{ statusLabel() }}</dd>
          </dl>
        }
        @if (tab() !== 'Services') {
          <h3>Stages</h3>
          @if (progress().length === 0) {
            <p class="soft">No stages yet</p>
          }
          <ol class="stages">
            @for (p of progress(); track p.stage) {
              <li data-testid="panel-stage" [attr.data-state]="p.state">
                <span class="dot" aria-hidden="true">{{ p.state === 'done' ? '✓' : '' }}</span>
                <span>
                  <strong>{{ p.stage }}</strong> – {{ stageLabel[p.state] }}
                  @if (p.date) {
                    <span class="soft block">{{ p.stage }} planned {{ date(p.date) }}</span>
                  }
                </span>
              </li>
            }
          </ol>
        }
        @if (tab() !== 'Stages') {
          <div class="row">
            <h3>Release Train Services ({{ members().length }})</h3>
            @if (tab() === 'Overview' && members().length > 4) {
              <button type="button" class="text" (click)="tab.set('Services')">View all</button>
            }
          </div>
          @if (members().length === 0) {
            <p class="soft">No services in this release train yet</p>
          }
          <ul class="services">
            @for (m of shownMembers(); track m.id) {
              <li data-testid="panel-service" [attr.title]="rolledBack(m) ?? null">
                <span aria-hidden="true">{{ rolledBack(m) ? '↩' : m.releasedAt ? '✓' : '◷' }}</span>
                <a [href]="versionHref(m)" (click)="open($event, m)"
                  >{{ m.serviceName }} <span class="soft">{{ m.version }}</span></a
                >
                @if (rolledBack(m)) {
                  <span class="soft">rolled back</span>
                }
              </li>
            }
          </ul>
          @if (members().length > shownMembers().length) {
            <p class="soft">+ {{ members().length - shownMembers().length }} more</p>
          }
        }
        @if (tab() === 'Overview' && members().length > 0) {
          <h3><app-icon name="graph" />Dependencies</h3>
          <div class="deps" aria-hidden="true">
            <span class="root">{{ t.name }}</span>
            <span class="leaves">
              @for (m of members().slice(0, 2); track m.id) {
                <span class="leaf">{{ m.serviceName }}</span>
              }
            </span>
          </div>
          <button type="button" class="text" (click)="openGraph(t)">Open dependency graph</button>
        }
      } @else {
        <p class="soft" role="status">Loading…</p>
      }
    </aside>
  `,
  styles: `
    aside {
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-3, 0.75rem);
      padding: var(--theme-space-3, 0.75rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      overflow-wrap: anywhere;
    }
    header,
    h3,
    .row {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
    }
    h2,
    h3 {
      margin: 0;
      font-size: inherit;
      font-weight: 600;
    }
    h2,
    .row h3 {
      flex: 1;
    }
    p,
    dl,
    dd,
    ol,
    ul {
      margin: 0;
      padding: 0;
      list-style: none;
    }
    .status {
      align-self: flex-start;
      padding: 0 var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-space-4, 1rem);
      background: var(--si-ref-color-data-green-100);
      color: var(--si-ref-color-data-green-900);
      font-weight: 600;
    }
    .status[data-status='delayed'] {
      background: var(--si-ref-color-data-red-100);
      color: var(--si-ref-color-data-red-900);
    }
    .tabs {
      display: flex;
      flex-wrap: wrap;
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    button {
      font: inherit;
      color: inherit;
      background: transparent;
      border: 0;
      cursor: pointer;
    }
    button:focus-visible {
      outline: 2px solid var(--si-sys-color-focus-border, currentColor);
    }
    .tabs button {
      padding: var(--theme-space-2, 0.5rem);
      border-bottom: 2px solid transparent;
    }
    .tabs button[aria-pressed='true'] {
      border-bottom-color: currentColor;
      color: var(--si-sys-color-text-accent);
      font-weight: 600;
    }
    button.text {
      align-self: flex-start;
      padding: var(--theme-space-1, 0.25rem) 0;
      color: var(--si-sys-color-text-accent);
    }
    dl {
      display: grid;
      grid-template-columns: 6rem 1fr;
      gap: var(--theme-space-2, 0.5rem);
    }
    .stages,
    .services {
      display: grid;
      gap: var(--theme-space-2, 0.5rem);
    }
    .stages li,
    .services li {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
    }
    .dot {
      flex: none;
      display: grid;
      place-items: center;
      width: 1.25rem;
      height: 1.25rem;
      border-radius: 50%;
      border: 2px solid var(--si-sys-color-border-3);
    }
    [data-state='done'] .dot {
      border-color: var(--si-ref-color-data-green-700);
      background: var(--si-ref-color-data-green-700);
      color: var(--si-sys-color-text-on-accent);
    }
    [data-state='expected'] .dot {
      border-color: var(--si-ref-color-data-orange-500);
      background: var(--si-ref-color-data-orange-100);
    }
    .block {
      display: block;
    }
    .services a {
      color: inherit;
      text-decoration: none;
    }
    .services a:hover {
      text-decoration: underline;
    }
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .deps {
      display: grid;
      justify-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    .root,
    .leaf {
      padding: 0 var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-space-4, 1rem);
      background: var(--si-sys-color-background-2);
    }
    .root {
      background: var(--si-sys-color-background-accent);
      color: var(--si-sys-color-text-on-accent);
    }
    .leaves {
      display: flex;
      flex-wrap: wrap;
      justify-content: center;
      gap: var(--theme-space-2, 0.5rem);
    }
  `,
})
export class TrainPanel {
  private readonly api = inject(SCHEDULE_API);
  private readonly router = inject(Router);
  readonly trainId = input.required<string>();
  /** A new number reads the train again after a change. */
  readonly revision = input(0);
  readonly today = input.required<string>();
  readonly closed = output<void>();

  protected readonly tabs: Tab[] = ['Overview', 'Services', 'Stages'];
  protected readonly tab = signal<Tab>('Overview');
  protected readonly train = signal<CalendarTrain | null>(null);
  protected readonly members = signal<CalendarMember[]>([]);
  /** The note of a member that is rolled back from a stage: it is not ticked. */
  protected rolledBack(m: CalendarMember): string | undefined {
    return m.stages.map(rolledBackNote).find((note) => note !== undefined);
  }
  protected readonly error = signal<ApiError | null>(null);
  protected readonly date = formatDate;
  protected readonly stageLabel = STAGE;

  protected readonly progress = computed(() => {
    const rows = this.members().map((m) => m.stages);
    return progressOf(rows, stageOrder(rows, []));
  });
  protected readonly status = computed(() => trainStatus(this.progress(), this.today()));
  protected readonly statusLabel = computed(() => STATUS[this.status()]);
  protected readonly shownMembers = computed(() =>
    this.tab() === 'Overview' ? this.members().slice(0, 4) : this.members(),
  );

  constructor() {
    effect((onCleanup) => {
      const id = this.trainId();
      this.revision();
      let stale = false;
      onCleanup(() => (stale = true));
      this.train.set(null);
      this.error.set(null);
      Promise.all([this.api.train(id), this.api.members(id)]).then(
        ([train, members]) => {
          if (stale) return;
          this.members.set(members);
          this.train.set(train);
        },
        (e: unknown) => {
          if (!stale) this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
        },
      );
    });
  }

  protected versionHref(m: CalendarMember): string {
    return `/projects/${m.projectId}/versions/${m.id}`;
  }

  protected open(event: Event, m: CalendarMember): void {
    event.preventDefault();
    void this.router.navigateByUrl(this.versionHref(m));
  }

  protected openTrain(t: CalendarTrain): void {
    void this.router.navigate(['/projects', t.projectId, 'trains', t.id]);
  }

  protected openGraph(t: CalendarTrain): void {
    void this.router.navigate(['/'], { queryParams: { project: t.projectId, train: t.id } });
  }
}
