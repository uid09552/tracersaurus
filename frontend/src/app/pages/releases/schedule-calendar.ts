import { AppCheckbox, AppInput, AppSelect } from '../../shared/fields';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import {
  SCHEDULE_API,
  ScheduleEntryInfo,
  provideScheduleApi,
  type CalendarTrain,
  type TimelineResult,
} from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { Icon } from '../dashboard/icon';
import { stateLabel } from '../versions/versions.logic';
import { TrainPanel } from './train-panel';
import { TrainStrip, type StripTrain } from './train-strip';
import { SPRINT_API, provideSprintApi } from '../../api/sprints-api';
import { SprintSchedules } from '../../api/sprint-schedules';
import { SprintStatus } from '../../shared/sprint-status';
import {
  csvOf,
  filterEntries,
  monthOptions,
  stageOrder,
  stripRange,
  stripTrains,
  trainsByVersion,
} from './release-view.logic';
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
/** Trains whose members are read for the labels and the train filter. */
const MAX_MEMBER_TRAINS = 30;
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const FILTERS = ['q', 'state', 'late', 'includeArchived', 'train', 'stages', 'past', 'panel'];
/** Filters that only change what is drawn: no new request for them. */
const LOCAL = ['stages', 'past', 'panel'];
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
  providers: [provideScheduleApi(), provideSprintApi()],
  imports: [
    AppCheckbox,
    AppInput,
    AppSelect,
    ErrorState,
    Icon,
    SprintStatus,
    TrainPanel,
    TrainStrip,
  ],
  template: `
    <header class="head">
      <div>
        <h1 class="ix-text-h1" data-testid="page-title">Release Management</h1>
        <p class="soft subtitle">Release trains, stages and dependencies</p>
      </div>
      <app-input
        class="search"
        data-testid="calendar-filter-q"
        aria-label="Search"
        placeholder="Search service, project, version or stage"
        [value]="filter('q')"
        (valueChange)="search($event.detail)"
      ></app-input>
    </header>

    <nav class="tabs" aria-label="Release management">
      @for (tab of tabs; track tab.label) {
        <a
          [href]="tab.href"
          [class.active]="tab.href === '/calendar'"
          [attr.aria-current]="tab.href === '/calendar' ? 'page' : null"
          (click)="follow($event, tab.href)"
          ><app-icon [name]="tab.icon" />{{ tab.label }}</a
        >
      }
    </nav>

    <form
      class="filters"
      role="search"
      aria-label="Filter the calendar"
      (submit)="$event.preventDefault()"
    >
      <app-select
        data-testid="calendar-filter-month"
        label="Time range"
        [value]="params().date.slice(0, 7)"
        (valueChange)="pickMonth($event.detail)"
      >
        @for (m of months(); track m.value) {
          <ix-select-item [label]="m.label" [value]="m.value" />
        }
      </app-select>
      <app-select
        data-testid="calendar-filter-train"
        label="Release train"
        [value]="filter('train') || 'any'"
        (valueChange)="pick('train', $event.detail)"
      >
        <ix-select-item label="All" value="any" />
        @for (t of allTrains(); track t.id) {
          <ix-select-item [label]="t.name" [value]="t.id" />
        }
      </app-select>
      <app-select
        data-testid="calendar-filter-stages"
        label="Stage"
        mode="multiple"
        i18nPlaceholder="All stages"
        [value]="chosenStages()"
        (valueChange)="pickStages($event.detail)"
      >
        @for (name of stageNames(); track name) {
          <ix-select-item [label]="name" [value]="name" />
        }
      </app-select>
      <app-select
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
      </app-select>
      <app-select
        data-testid="calendar-filter-late"
        label="Late"
        [value]="filter('late') || 'any'"
        (valueChange)="pick('late', $event.detail)"
      >
        <ix-select-item label="Any" value="any" />
        <ix-select-item label="Late only" value="true" />
        <ix-select-item label="Not late" value="false" />
      </app-select>
      <div class="checks">
        <app-checkbox
          data-testid="calendar-show-past"
          label="Show past releases"
          [checked]="past()"
          (checkedChange)="setPast($event.detail)"
        ></app-checkbox>
        <app-checkbox
          data-testid="calendar-filter-archived"
          label="Include withdrawn versions"
          [checked]="filter('includeArchived') === 'true'"
          (checkedChange)="pick('includeArchived', $event.detail ? 'true' : 'any')"
        ></app-checkbox>
      </div>
      <div class="actions">
        <div class="seg" role="group" aria-label="View">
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
          <ix-button variant="secondary" data-testid="view-timeline" (click)="go_to('/')"
            >Timeline</ix-button
          >
        </div>
        <ix-button
          variant="secondary"
          data-testid="calendar-export"
          [disabled]="loading() || !!error()"
          (click)="exportCsv()"
          >Export</ix-button
        >
        <a
          data-testid="calendar-table-link"
          class="link"
          [href]="tableHref()"
          (click)="toTable($event)"
          >Show as table</a
        >
      </div>
    </form>

    <div class="layout" [class.with-panel]="panelId()">
      <div class="main">
        @if (strip().length > 0) {
          <app-sprint-status [states]="sprints.states()" (retry)="sprints.retry($event)" />
          <app-train-strip
            [trains]="strip()"
            [schedules]="sprints.states()"
            [today]="today"
            [selected]="panelId()"
            (choose)="openPanel($event)"
          />
        }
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
          @if (membersError(); as m) {
            <p role="alert" class="soft" data-testid="calendar-members-error">
              Release train members could not be loaded: {{ m.title
              }}{{ m.traceId ? ' (trace ' + m.traceId + ')' : '' }}
            </p>
          }
          <section class="month">
            <div class="month-head">
              <app-icon name="calendar" [size]="22" />
              <h2 class="title" data-testid="calendar-title" aria-live="polite">{{ title() }}</h2>
              <div class="nav" role="group" aria-label="Choose the period">
                <ix-button
                  variant="secondary"
                  data-testid="calendar-previous"
                  aria-label="Previous period"
                  (click)="move(-1)"
                  ><app-icon name="back"
                /></ix-button>
                <ix-button
                  variant="secondary"
                  data-testid="calendar-next"
                  aria-label="Next period"
                  (click)="move(1)"
                  ><app-icon name="arrow"
                /></ix-button>
                <ix-button variant="secondary" data-testid="calendar-today" (click)="goToday()"
                  >Today</ix-button
                >
              </div>
            </div>
            <div class="scroll">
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
                                class="card milestone"
                                data-testid="calendar-milestone"
                                [attr.data-state]="m.state"
                                [class.late]="m.late"
                              >
                                <span class="name"
                                  ><span aria-hidden="true">◆ </span
                                  ><a
                                    [href]="'/projects/' + m.projectId + '/trains/' + m.trainId"
                                    (click)="openTrain($event, m)"
                                    >{{ m.name }}</a
                                  ></span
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
                                [class]="'card entry tone-' + tone(e.stageName)"
                                data-testid="calendar-entry"
                                [attr.data-kind]="e.state === 'released' ? 'released' : 'planned'"
                                [class.late]="e.late"
                                [class.released]="e.state === 'released'"
                              >
                                <span class="name"
                                  ><a
                                    [href]="
                                      '/projects/' + e.projectId + '/versions/' + e.serviceVersionId
                                    "
                                    (click)="open($event, e)"
                                    >{{ e.serviceName }} {{ e.version }}</a
                                  ></span
                                >
                                @if (trainLabel(e.serviceVersionId); as label) {
                                  <span class="meta">{{ label }}</span>
                                }
                                <span class="foot">
                                  <span class="pill">{{ e.stageName }}</span>
                                  <span class="meta">{{
                                    e.state === 'released' ? 'Released' : label(e.state)
                                  }}</span>
                                  @if (e.late) {
                                    <strong class="flag">Late</strong>
                                  }
                                </span>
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
            </div>
          </section>
        }
      </div>
      @if (panelId(); as id) {
        <app-train-panel [trainId]="id" [today]="today" (closed)="closePanel()" />
      }
    </div>
  `,
  styles: `
    :host {
      display: block;
    }
    .head {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
    }
    .head h1 {
      margin: 0;
    }
    .subtitle {
      margin: var(--theme-space-1, 0.25rem) 0 0;
    }
    .search {
      width: min(22rem, 100%);
    }
    .tabs {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .tabs a {
      display: inline-flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      color: inherit;
      font-weight: 600;
      text-decoration: none;
    }
    .tabs a.active {
      border-color: transparent;
      background: var(--si-sys-color-background-accent);
      color: var(--si-sys-color-text-on-accent);
    }
    .filters {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-3, 0.75rem);
      margin-block-end: var(--theme-space-4, 1rem);
    }
    .filters ix-select {
      width: 10.5rem;
    }
    .checks {
      display: flex;
      flex-direction: column;
    }
    .actions {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
      margin-inline-start: auto;
    }
    .seg,
    .nav {
      display: flex;
      gap: var(--theme-space-1, 0.25rem);
    }
    .layout {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: var(--theme-space-3, 0.75rem);
      align-items: start;
    }
    .layout.with-panel {
      grid-template-columns: minmax(0, 1fr) 19rem;
    }
    @media (max-width: 64rem) {
      .layout.with-panel {
        grid-template-columns: minmax(0, 1fr);
      }
      app-train-panel {
        order: -1;
      }
    }
    .main {
      display: grid;
      gap: var(--theme-space-3, 0.75rem);
      min-width: 0;
    }
    .month {
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      overflow: hidden;
    }
    .month-head {
      display: flex;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-3, 0.75rem);
    }
    .title {
      flex: 1;
      margin: 0;
      font-size: inherit;
      font-weight: 600;
    }
    .scroll {
      overflow-x: auto;
    }
    .grid {
      width: 100%;
      min-width: 48rem;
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
    th:first-child,
    td:first-child {
      border-inline-start: 0;
    }
    th:last-child,
    td:last-child {
      border-inline-end: 0;
    }
    th {
      background: var(--si-sys-color-background-2);
      font-weight: 600;
    }
    td {
      height: 6.5rem;
    }
    td.outside {
      background: var(--si-sys-color-background-2, transparent);
    }
    td.outside .day {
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
    .card {
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-1, 0.25rem);
      margin-block-start: var(--theme-space-1, 0.25rem);
      padding: var(--theme-space-1, 0.25rem) var(--theme-space-2, 0.5rem);
      border-inline-start: 3px dashed var(--tone-bar);
      border-radius: var(--theme-space-1, 0.25rem);
      background: color-mix(in srgb, var(--tone-bar) 8%, transparent);
      overflow-wrap: anywhere;
    }
    .entry.released,
    .milestone {
      border-inline-start-style: solid;
    }
    .milestone {
      --tone-bar: var(--si-ref-color-data-deep-blue-500);
    }
    .milestone[data-state='open'] .name > span[aria-hidden] {
      opacity: 0.5;
    }
    .name {
      font-weight: 600;
    }
    .name a {
      color: inherit;
      text-decoration: none;
    }
    .name a:hover {
      text-decoration: underline;
    }
    .foot {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-1, 0.25rem);
    }
    .pill {
      padding: 0 var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-space-4, 1rem);
      background: var(--tone-bg);
      color: var(--tone-text);
      font-weight: 600;
    }
    .tone-0 {
      --tone-bar: var(--si-ref-color-data-blue-500);
      --tone-bg: var(--si-ref-color-data-blue-100);
      --tone-text: var(--si-ref-color-data-blue-900);
    }
    .tone-1 {
      --tone-bar: var(--si-ref-color-data-orange-500);
      --tone-bg: var(--si-ref-color-data-orange-100);
      --tone-text: var(--si-ref-color-data-orange-900);
    }
    .tone-2 {
      --tone-bar: var(--si-ref-color-data-green-500);
      --tone-bg: var(--si-ref-color-data-green-100);
      --tone-text: var(--si-ref-color-data-green-900);
    }
    .tone-3 {
      --tone-bar: var(--si-ref-color-data-purple-500);
      --tone-bg: var(--si-ref-color-data-purple-100);
      --tone-text: var(--si-ref-color-data-purple-900);
    }
    .flag {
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
export class ScheduleCalendar implements OnInit, OnDestroy {
  protected readonly sprints = new SprintSchedules(inject(SPRINT_API));
  private readonly refreshSprints = () => this.sprints.refresh();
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
  protected readonly today = todayOf(new Date());
  protected readonly tabs = [
    { label: 'Calendar', href: '/calendar', icon: 'calendar' },
    { label: 'Release Trains', href: '/projects', icon: 'train' },
    { label: 'Services', href: '/services', icon: 'cube' },
    { label: 'Dependencies', href: '/', icon: 'graph' },
  ];
  private readonly gridTrains = signal<TimelineResult['items']>([]);
  private readonly stripItems = signal<TimelineResult['items']>([]);
  private readonly memberIds = signal<Map<string, string[]>>(new Map());
  protected readonly membersError = signal<ApiError | null>(null);
  protected readonly past = computed(() => this.query().get('past') === 'true');
  protected readonly panelId = computed(() => {
    const id = this.query().get('panel') ?? '';
    return ID.test(id) ? id : '';
  });
  protected readonly months = computed(() => monthOptions(this.params().date));
  protected readonly chosenStages = computed(() =>
    (this.query().get('stages') ?? '').split(',').filter(Boolean),
  );
  private readonly order = computed(() =>
    stageOrder(
      this.stripItems().map((t) => t.stageWindows),
      this.items().map((e) => e.stageName),
    ),
  );
  protected readonly stageNames = computed(() => [
    ...new Set([...this.order(), ...this.chosenStages()]),
  ]);
  protected readonly allTrains = computed(() => {
    const byId = new Map<string, CalendarTrain>();
    for (const t of [...this.gridTrains(), ...this.stripItems()]) byId.set(t.train.id, t.train);
    return [...byId.values()].sort((a, b) => a.name.localeCompare(b.name));
  });
  protected readonly strip = computed<StripTrain[]>(() =>
    stripTrains(
      this.stripItems().map((t) => ({ ...t.train, milestones: t.milestones })),
      this.today,
      this.past(),
    ),
  );
  private readonly trainsOf = computed(() =>
    trainsByVersion(
      this.gridTrains().map(({ train }) => ({
        train,
        memberIds: this.memberIds().get(train.id) ?? [],
      })),
    ),
  );
  private readonly visible = computed(() => {
    const train = this.query().get('train');
    return filterEntries(this.items(), {
      stages: this.chosenStages(),
      members: train ? new Set(this.memberIds().get(train) ?? []) : null,
    });
  });
  private readonly byDay = computed(() => groupByDay(this.visible()));
  protected readonly rows = computed(() => {
    const cells = cellsFor(this.params(), new Date());
    return Array.from({ length: cells.length / 7 }, (_, i) => cells.slice(i * 7, i * 7 + 7));
  });

  constructor() {
    effect(() => {
      const projects = this.strip().map((train) => train.projectId);
      untracked(() => this.sprints.sync(projects));
    });
  }

  async ngOnInit(): Promise<void> {
    window.addEventListener('focus', this.refreshSprints);
    window.addEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    const map = this.route.snapshot.queryParamMap;
    const query = new URLSearchParams();
    for (const key of FILTERS) {
      const value = map.get(key);
      if (value) query.set(key, value);
    }
    this.query.set(query);
    this.params.set(readParams(this.route.snapshot.queryParamMap, new Date()));
    await this.reload();
  }

  ngOnDestroy(): void {
    window.removeEventListener('focus', this.refreshSprints);
    window.removeEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    this.sprints.destroy();
  }

  protected filter(name: string): string {
    return this.query().get(name) ?? '';
  }

  protected shown(day: string): ScheduleEntryInfo[] {
    const all = this.byDay().get(day) ?? [];
    return this.params().view === 'week' ? all : all.slice(0, PER_CELL);
  }

  protected milestonesOn(day: string): DayMilestone[] {
    if (this.chosenStages().length > 0) return [];
    const train = this.query().get('train');
    const all = this.milestones().get(day) ?? [];
    return train ? all.filter((m) => m.trainId === train) : all;
  }

  protected tone(stage: string): number {
    return Math.max(0, this.order().indexOf(stage)) % 4;
  }

  protected trainLabel(versionId: string): string {
    const trains = this.trainsOf().get(versionId) ?? [];
    if (trains.length === 0) return '';
    return trains.length === 1 ? trains[0].name : `${trains[0].name} +${trains.length - 1}`;
  }

  protected follow(event: Event, href: string): void {
    event.preventDefault();
    this.go_to(href);
  }

  protected go_to(href: string): void {
    void this.router.navigateByUrl(href);
  }

  protected pickMonth(value: string | string[]): void {
    const month = Array.isArray(value) ? value[0] : value;
    if (!month || month === this.params().date.slice(0, 7)) return;
    void this.go({ ...this.params(), date: `${month}-01` });
  }

  protected pickStages(value: string | string[]): void {
    void this.setFilter('stages', (Array.isArray(value) ? value : [value]).join(','));
  }

  protected setPast(on: boolean): void {
    void this.setFilter('past', on ? 'true' : '');
  }

  protected openPanel(id: string): void {
    void this.setFilter('panel', id);
  }

  protected closePanel(): void {
    void this.setFilter('panel', '');
  }

  protected exportCsv(): void {
    const { from, to } = rangeFor(this.params());
    const url = URL.createObjectURL(
      new Blob([csvOf(this.visible(), this.trainsOf())], { type: 'text/csv' }),
    );
    const link = document.createElement('a');
    link.href = url;
    link.download = `releases-${from}-${to}.csv`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url));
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
    if (!LOCAL.includes(name)) await this.reload();
  }

  private async go(params: CalendarParams): Promise<void> {
    this.params.set(params);
    await this.navigate();
    await this.reload();
  }

  private async navigate(): Promise<void> {
    const filters = Object.fromEntries(FILTERS.map((k) => [k, this.query().get(k) || null]));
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
    void this.loadStrip(ticket);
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
      this.gridTrains.set(timeline.items);
      void this.loadMembers(ticket, timeline.items);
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
      this.gridTrains.set([]);
      this.milestonesError.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  /** The trains of the strip. Without them the strip is hidden; the grid does not depend on it. */
  private async loadStrip(ticket: number): Promise<void> {
    const { from, to } = stripRange(this.params().date);
    try {
      const timeline = await this.api.timeline(from, to, false);
      if (ticket === this.load) this.stripItems.set(timeline.items);
    } catch {
      if (ticket === this.load) this.stripItems.set([]);
    }
  }

  /** Who is in which train of the range, for the entry labels and the train filter. */
  private async loadMembers(ticket: number, trains: TimelineResult['items']): Promise<void> {
    const ids = trains.slice(0, MAX_MEMBER_TRAINS).map((t) => t.train.id);
    const chosen = this.query().get('train');
    if (chosen && ID.test(chosen) && !ids.includes(chosen)) ids.push(chosen);
    const found = new Map<string, string[]>();
    let failure: ApiError | null = null;
    for (let i = 0; i < ids.length; i += 6) {
      await Promise.all(
        ids.slice(i, i + 6).map(async (id) => {
          try {
            found.set(
              id,
              (await this.api.members(id)).map((m) => m.id),
            );
          } catch (e) {
            failure = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
          }
        }),
      );
      if (ticket !== this.load) return;
    }
    this.memberIds.set(found);
    this.membersError.set(failure);
  }
}
