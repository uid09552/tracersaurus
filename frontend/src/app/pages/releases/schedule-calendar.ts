import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, computed, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { SCHEDULE_API, ScheduleEntryInfo, provideScheduleApi } from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from '../versions/versions.logic';
import {
  CalendarParams,
  View,
  cellsFor,
  DayMilestone,
  groupByDay,
  milestonesByDay,
  paramsFor,
  rangeFor,
  readParams,
  shift,
  tableQuery,
  titleOf,
  todayOf,
} from './calendar.logic';

/** Entries shown per day before the rest is counted. */
const PER_CELL = 3;
/** Pages read for one range (200 entries each) before the view says it is cut. */
const MAX_PAGES = 5;

/**
 * The release calendar (T5.2, REQ-SCH-005, ADR 0019): the schedule in a month
 * or a week grid. Plain table markup with theme tokens, no calendar library.
 * The view, the day and the filters live in the URL. The table view (T5.3) is
 * the text alternative and gets the same range and filters.
 */
@Component({
  selector: 'app-schedule-calendar',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideScheduleApi()],
  imports: [ErrorState],
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">Calendar</h1>

    <div class="bar">
      <div class="nav" role="group" aria-label="Choose the period">
        <ix-button
          variant="secondary"
          data-testid="calendar-previous"
          aria-label="Previous period"
          (click)="move(-1)"
          >Previous</ix-button
        >
        <ix-button variant="secondary" data-testid="calendar-today" (click)="goToday()"
          >Today</ix-button
        >
        <ix-button
          variant="secondary"
          data-testid="calendar-next"
          aria-label="Next period"
          (click)="move(1)"
          >Next</ix-button
        >
      </div>
      <h2 class="ix-text-h2 title" data-testid="calendar-title" aria-live="polite">
        {{ title() }}
      </h2>
      <div class="nav" role="group" aria-label="View">
        <ix-button
          [variant]="params().view === 'month' ? 'primary' : 'secondary'"
          data-testid="view-month"
          [attr.aria-pressed]="params().view === 'month'"
          (click)="setView('month')"
          >Month</ix-button
        >
        <ix-button
          [variant]="params().view === 'week' ? 'primary' : 'secondary'"
          data-testid="view-week"
          [attr.aria-pressed]="params().view === 'week'"
          (click)="setView('week')"
          >Week</ix-button
        >
      </div>
    </div>

    <form
      class="filters"
      role="search"
      aria-label="Filter the calendar"
      (submit)="$event.preventDefault()"
    >
      <ix-input
        data-testid="calendar-filter-q"
        label="Search"
        placeholder="Service, project, version or stage"
        [value]="filter('q')"
        (valueChange)="search($event.detail)"
      ></ix-input>
      <ix-select
        data-testid="calendar-filter-state"
        label="State"
        [value]="filter('state') || 'any'"
        (valueChange)="pick('state', $event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Not planned" value="notPlanned" />
        <ix-select-item label="Planned" value="planned" />
        <ix-select-item label="Released" value="released" />
        <ix-select-item label="Skipped" value="skipped" />
      </ix-select>
      <ix-select
        data-testid="calendar-filter-late"
        label="Late"
        [value]="filter('late') || 'any'"
        (valueChange)="pick('late', $event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Late only" value="true" />
        <ix-select-item label="Not late" value="false" />
      </ix-select>
      <ix-checkbox
        data-testid="calendar-filter-archived"
        label="Include withdrawn versions"
        [checked]="filter('includeArchived') === 'true'"
        (checkedChange)="pick('includeArchived', $event.detail ? 'true' : 'any')"
      ></ix-checkbox>
      <a
        data-testid="calendar-table-link"
        class="link"
        [href]="tableHref()"
        (click)="toTable($event)"
        >Show as table</a
      >
    </form>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      @if (cut()) {
        <p role="status" class="soft" data-testid="calendar-cut">
          Not all entries are shown. Narrow the filters or use the table.
        </p>
      }
      @if (milestonesError(); as m) {
        <p role="alert" class="soft" data-testid="calendar-milestones-error">
          Milestones could not be loaded: {{ m.title
          }}{{ m.traceId ? ' (trace ' + m.traceId + ')' : '' }}
        </p>
      }
      <table class="grid" data-testid="calendar-grid" [attr.aria-busy]="loading()">
        <caption class="visually-hidden">
          {{
            title()
          }}
          : planned and actual stage dates
        </caption>
        <thead>
          <tr>
            @for (name of weekdays; track name) {
              <th scope="col">{{ name }}</th>
            }
          </tr>
        </thead>
        <tbody>
          @for (row of rows(); track row[0].iso) {
            <tr>
              @for (c of row; track c.iso) {
                <td
                  data-testid="calendar-cell"
                  [attr.data-date]="c.iso"
                  [attr.data-today]="c.today"
                  [attr.data-in-month]="c.inMonth"
                  [class.today]="c.today"
                  [class.outside]="!c.inMonth"
                >
                  <span class="day"
                    ><span aria-hidden="true">{{ c.day }}</span
                    ><span class="visually-hidden">{{ c.iso }}</span></span
                  >
                  <ul class="entries">
                    @for (m of milestonesOn(c.iso); track m.id) {
                      <li
                        class="milestone"
                        data-testid="calendar-milestone"
                        [attr.data-state]="m.state"
                        [class.late]="m.late"
                      >
                        <span aria-hidden="true">◆</span>
                        <a
                          [href]="'/projects/' + m.projectId + '/trains/' + m.trainId"
                          (click)="openTrain($event, m)"
                          >{{ m.name }}</a
                        >
                        <span class="meta"
                          >{{ m.trainName }} ·
                          {{ m.state === 'reached' ? 'Reached' : 'Open' }}</span
                        >
                        @if (m.late) {
                          <strong class="flag">Late</strong>
                        }
                      </li>
                    }
                    @for (e of shown(c.iso); track e.serviceVersionId + e.stageId) {
                      <li
                        class="entry"
                        data-testid="calendar-entry"
                        [attr.data-kind]="e.state === 'released' ? 'released' : 'planned'"
                        [class.late]="e.late"
                        [class.released]="e.state === 'released'"
                      >
                        <a
                          [href]="'/projects/' + e.projectId + '/versions/' + e.serviceVersionId"
                          (click)="open($event, e)"
                          >{{ e.serviceName }} {{ e.version }}</a
                        >
                        <span class="meta"
                          >{{ e.stageName }} ·
                          {{ e.state === 'released' ? 'Released' : label(e.state) }}</span
                        >
                        @if (e.late) {
                          <strong class="flag">Late</strong>
                        }
                      </li>
                    }
                  </ul>
                  @if (hidden(c.iso) > 0) {
                    <a
                      class="more"
                      data-testid="cell-more"
                      [href]="'/calendar?view=week&date=' + c.iso"
                      (click)="showWeek($event, c.iso)"
                      >+{{ hidden(c.iso) }} more</a
                    >
                  }
                </td>
              }
            </tr>
          }
        </tbody>
      </table>
    }
  `,
  styles: `
    .bar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-4, 1rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .title {
      flex: 1;
      margin: 0;
      text-align: center;
    }
    .nav {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
    }
    .filters {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-3, 0.75rem);
      margin-block-end: var(--theme-space-4, 1rem);
    }
    .link {
      align-self: center;
    }
    .grid {
      width: 100%;
      table-layout: fixed;
      border-collapse: collapse;
    }
    th,
    td {
      border: 1px solid var(--si-sys-color-border-3);
      padding: var(--theme-space-2, 0.5rem);
      vertical-align: top;
      text-align: start;
    }
    td {
      height: 7rem;
    }
    td.outside {
      background: var(--si-sys-color-background-2, transparent);
      color: var(--si-sys-color-text-weak);
    }
    td.today {
      outline: 2px solid var(--si-sys-color-focus-border, currentColor);
      outline-offset: -2px;
    }
    .day {
      font-weight: 600;
    }
    .entries {
      margin: 0;
      padding: 0;
      list-style: none;
    }
    .entry {
      display: flex;
      flex-direction: column;
      margin-block-start: var(--theme-space-1, 0.25rem);
      padding-inline-start: var(--theme-space-2, 0.5rem);
      border-inline-start: 4px dashed var(--si-sys-color-border-3);
      overflow-wrap: anywhere;
    }
    .entry.released {
      border-inline-start-style: solid;
      border-inline-start-color: var(--si-sys-color-text-weak);
    }
    .milestone {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-1, 0.25rem);
      margin-block-start: var(--theme-space-1, 0.25rem);
      overflow-wrap: anywhere;
    }
    .milestone[data-state='open'] > span[aria-hidden] {
      opacity: 0.5;
    }
    .milestone.late .flag,
    .entry.late .flag {
      color: var(--si-sys-color-text-error, inherit);
    }
    .meta,
    .soft {
      color: var(--si-sys-color-text-weak);
    }
    .more {
      display: inline-block;
      margin-block-start: var(--theme-space-1, 0.25rem);
    }
    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  `,
})
export class ScheduleCalendar implements OnInit {
  private readonly api = inject(SCHEDULE_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  protected readonly params = signal<CalendarParams>(readParams(new URLSearchParams(), new Date()));
  private readonly query = signal(new URLSearchParams());
  protected readonly items = signal<ScheduleEntryInfo[]>([]);
  protected readonly loading = signal(true);
  protected readonly cut = signal(false);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly milestonesError = signal<ApiError | null>(null);
  private readonly milestones = signal<Map<string, DayMilestone[]>>(new Map());
  protected readonly label = stateLabel;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private load = 0;

  protected readonly title = computed(() => titleOf(this.params()));
  private readonly byDay = computed(() => groupByDay(this.items()));
  protected readonly rows = computed(() => {
    const cells = cellsFor(this.params(), new Date());
    return Array.from({ length: cells.length / 7 }, (_, i) => cells.slice(i * 7, i * 7 + 7));
  });

  async ngOnInit(): Promise<void> {
    const map = this.route.snapshot.queryParamMap;
    const query = new URLSearchParams();
    for (const key of ['q', 'state', 'late', 'includeArchived']) {
      const value = map.get(key);
      if (value) query.set(key, value);
    }
    this.query.set(query);
    this.params.set(readParams(this.route.snapshot.queryParamMap, new Date()));
    await this.reload();
  }

  protected filter(name: string): string {
    return this.query().get(name) ?? '';
  }

  protected shown(day: string): ScheduleEntryInfo[] {
    const all = this.byDay().get(day) ?? [];
    return this.params().view === 'week' ? all : all.slice(0, PER_CELL);
  }

  protected milestonesOn(day: string): DayMilestone[] {
    return this.milestones().get(day) ?? [];
  }

  protected openTrain(event: Event, m: DayMilestone): void {
    event.preventDefault();
    void this.router.navigate(['/projects', m.projectId, 'trains', m.trainId]);
  }

  protected hidden(day: string): number {
    if (this.params().view === 'week') return 0;
    return Math.max(0, (this.byDay().get(day)?.length ?? 0) - PER_CELL);
  }

  protected tableHref(): string {
    return `/releases?${tableQuery(rangeFor(this.params()), this.query())}`;
  }

  protected toTable(event: Event): void {
    event.preventDefault();
    void this.router.navigateByUrl(this.tableHref());
  }

  protected open(event: Event, e: ScheduleEntryInfo): void {
    event.preventDefault();
    void this.router.navigate(['/projects', e.projectId, 'versions', e.serviceVersionId]);
  }

  protected move(direction: -1 | 1): void {
    void this.go({ ...shift(this.params(), direction) });
  }

  protected goToday(): void {
    void this.go({ ...this.params(), date: todayOf(new Date()) });
  }

  protected setView(view: View): void {
    if (view !== this.params().view) void this.go({ ...this.params(), view });
  }

  protected showWeek(event: Event, day: string): void {
    event.preventDefault();
    void this.go({ view: 'week', date: day });
  }

  protected search(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.setFilter('q', text.length >= 2 ? text : ''), 200);
  }

  protected pick(name: string, value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    void this.setFilter(name, v === 'any' ? '' : v);
  }

  private async setFilter(name: string, value: string): Promise<void> {
    const next = new URLSearchParams(this.query());
    if (value) next.set(name, value);
    else next.delete(name);
    if (next.toString() === this.query().toString()) return;
    this.query.set(next);
    await this.navigate();
    await this.reload();
  }

  private async go(params: CalendarParams): Promise<void> {
    this.params.set(params);
    await this.navigate();
    await this.reload();
  }

  private async navigate(): Promise<void> {
    const filters = Object.fromEntries(
      ['q', 'state', 'late', 'includeArchived'].map((k) => [k, this.query().get(k) || null]),
    );
    await this.router.navigate([], {
      queryParams: { ...paramsFor(this.params(), new Date()), ...filters },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  /** Reads every page of the range, up to `MAX_PAGES`; a newer request makes an older one stop. */
  private async reload(): Promise<void> {
    const ticket = ++this.load;
    const { from, to } = rangeFor(this.params());
    const f = this.query();
    this.loading.set(true);
    void this.loadMilestones(ticket, from, to);
    try {
      const all: ScheduleEntryInfo[] = [];
      let cursor: string | undefined;
      let pages = 0;
      do {
        const page = await this.api.search({
          from,
          to,
          q: (f.get('q') ?? '').length >= 2 ? (f.get('q') ?? undefined) : undefined,
          state: f.get('state') ?? undefined,
          late: f.get('late') ? f.get('late') === 'true' : undefined,
          includeArchived: f.get('includeArchived') === 'true',
          sort: 'date',
          cursor,
          limit: 200,
        });
        if (ticket !== this.load) return;
        all.push(...page.items);
        cursor = page.nextCursor;
        pages += 1;
      } while (cursor && pages < MAX_PAGES);
      this.items.set(all);
      this.cut.set(Boolean(cursor));
      this.error.set(null);
    } catch (e) {
      if (ticket !== this.load) return;
      this.items.set([]);
      this.cut.set(false);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      if (ticket === this.load) this.loading.set(false);
    }
  }

  /** The milestones of the range; a failure is reported next to the grid and never hides the entries. */
  private async loadMilestones(ticket: number, from: string, to: string): Promise<void> {
    const f = this.query();
    try {
      const timeline = await this.api.timeline(from, to, f.get('includeArchived') === 'true');
      if (ticket !== this.load) return;
      this.milestones.set(
        milestonesByDay(
          timeline.items,
          { from, to },
          { q: f.get('q') ?? '', late: f.get('late') ?? '', state: f.get('state') ?? '' },
        ),
      );
      this.milestonesError.set(null);
    } catch (e) {
      if (ticket !== this.load) return;
      this.milestones.set(new Map());
      this.milestonesError.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
