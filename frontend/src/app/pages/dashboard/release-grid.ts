import { formatDayMonth } from '../../shared/dates';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnChanges,
  SimpleChanges,
  computed,
  inject,
  input,
  output,
  signal,
  ElementRef,
  afterRenderEffect,
  untracked,
} from '@angular/core';
import { Icon } from './icon';
import { ApiError } from '../../api/api';
import { DEPENDENCIES_API, DependencyInfo } from '../../api/dependencies-api';
import type { MemberInfo } from '../../api/trains-api';
import { stageCell, type StageCell } from './dashboard.logic';
import { collapse, insertChildren, serviceRefOf } from './dependency-tree.logic';
import { GridRow, childRow, memberRow, serviceDependencies } from './release-grid.logic';
import { focusToday } from '../../shared/focus-today';
import { Bar, bandsOf, barsOf, todayPosition, weeksOf, type StageLike } from './timeline.logic';
import { isoWeek, type Week } from './timeline.logic';
import type { SprintSchedule } from '../../api/generated/types.gen';
import { sprintAt, sprintBands, sprintWeekText } from '../../shared/sprints';

interface RowFailure {
  service: string;
  title: string;
  traceId?: string;
}

function failureOf(service: string, error: unknown): RowFailure {
  if (error instanceof ApiError) return { service, title: error.title, traceId: error.traceId };
  return { service, title: 'Request failed.' };
}

interface DateCell extends StageCell {
  stage: string;
}

interface GridView {
  row: GridRow;
  /** Bars per week column. */
  cells: Bar[][];
  /** The stage dates as text, per selected stage. */
  dates: DateCell[];
}

interface BandSegment {
  stage?: string;
  span: number;
}

/**
 * The release table (REQ-DSH-017 to 021): a tree of service versions and their
 * dependencies on the left, a week timeline with stage bands, bars and a
 * today marker on the right. The table of stage dates is its text alternative.
 */
@Component({
  selector: 'app-release-grid',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [Icon],
  template: `
    @if (failure(); as f) {
      <p role="alert">
        The dependencies of {{ f.service }} could not be loaded: {{ f.title }}
        @if (f.traceId) {
          (trace {{ f.traceId }})
        }
        Expand the row again to retry.
      </p>
    }
    <div class="scroll">
      <table class="grid" data-testid="release-grid">
        <caption class="visually-hidden">
          Release train timeline: service versions and their dependencies by week
        </caption>
        <thead>
          @for (band of bandRows(); track band.stage) {
            <tr class="band-row">
              <td colspan="2" class="lead"></td>
              @for (seg of band.segments; track $index) {
                @if (seg.stage) {
                  <th
                    scope="colgroup"
                    class="band"
                    data-testid="stage-band"
                    [attr.data-stage]="seg.stage"
                    [attr.colspan]="seg.span"
                    [attr.class]="'band tone-' + tone(seg.stage)"
                  >
                    {{ seg.stage }}
                  </th>
                } @else {
                  <td [attr.colspan]="seg.span"></td>
                }
              }
            </tr>
          }
          @if (schedule(); as s) {
            <tr class="sprint-row" data-testid="stage-sprint-row">
              <td colspan="2" class="lead"></td>
              @for (w of weeks(); track w.index) {
                <td class="sprint-cell">
                  <span class="sprint-bands">
                    @for (band of weekBands(s, w); track $index) {
                      <span
                        [class]="band.number === undefined ? 'sprint-band gap' : 'sprint-band'"
                        [attr.data-testid]="band.number === undefined ? null : 'stage-sprint-band'"
                        [attr.data-sprint]="band.number"
                        [style.flex-grow]="band.days"
                        [style.background-color]="
                          band.tone === undefined ? null : 'var(--cs-sprint-' + band.tone + ')'
                        "
                        >{{ band.number === undefined ? '' : 'S' + band.number }}</span
                      >
                    }
                  </span>
                </td>
              }
            </tr>
          }
          <tr>
            <th scope="col" class="name-head">Service / Component</th>
            <th scope="col" class="version">Version</th>
            @for (w of weeks(); track w.index) {
              <th scope="col" class="week" [attr.data-week]="w.index">
                {{ w.label }}
                <span class="week-detail">Week {{ isoWeek(w.start) }}</span>
                @if (schedule(); as s) {
                  @for (label of weekSprints(s, w); track label) {
                    <span class="week-detail sprint-detail" data-testid="stage-week-sprint">{{
                      label
                    }}</span>
                  }
                }
                @if (today()?.week === w.index) {
                  <span
                    class="today"
                    data-testid="today-marker"
                    [style.left.%]="(today()?.offset ?? 0) * 100"
                  ></span>
                }
              </th>
            }
          </tr>
        </thead>
        <tbody>
          @for (v of view(); track v.row.key) {
            <tr
              data-testid="dashboard-row"
              [attr.data-service]="v.row.service"
              [attr.data-depth]="v.row.depth"
              [class.selected]="v.row.id === versionId()"
              (contextmenu)="menuAt($event, v.row)"
            >
              <td class="name" [style.--depth]="v.row.depth">
                <div class="name-cell">
                  @if (v.row.expandable) {
                    <button
                      type="button"
                      class="toggle"
                      data-testid="row-toggle"
                      [attr.aria-expanded]="v.row.expanded"
                      [attr.aria-label]="(v.row.expanded ? 'Collapse ' : 'Expand ') + v.row.service"
                      (click)="toggle(v.row)"
                    >
                      <app-icon [name]="v.row.expanded ? 'down' : 'right'" [size]="14" />
                    </button>
                  } @else {
                    <span class="spacer"></span>
                  }
                  <app-icon
                    name="cube"
                    [size]="18"
                    [class]="v.row.depth === 0 ? 'cube root' : 'cube'"
                  />
                  <button
                    type="button"
                    class="select"
                    data-testid="row-select"
                    [attr.aria-pressed]="v.row.id === versionId()"
                    (click)="choose.emit(v.row.id)"
                    (keydown)="menuKey($event, v.row)"
                  >
                    {{ v.row.service }}
                  </button>
                  @if (v.row.cycle) {
                    <em data-testid="row-cycle">already shown</em>
                  }
                </div>
              </td>
              <td class="version" data-testid="row-version">{{ v.row.version }}</td>
              @for (w of weeks(); track w.index) {
                <td class="week">
                  @if (today()?.week === w.index) {
                    <span class="today-line" [style.left.%]="(today()?.offset ?? 0) * 100"></span>
                  }
                  @for (b of v.cells[w.index]; track b.stage) {
                    <span
                      data-testid="stage-bar"
                      [attr.data-stage]="b.stage"
                      [attr.data-kind]="b.kind"
                      [attr.title]="b.text"
                      [attr.class]="
                        'bar ' +
                        b.kind +
                        ' tone-' +
                        tone(b.stage) +
                        (b.rolledBack ? ' rolled-back' : '')
                      "
                    >
                      <span aria-hidden="true" class="stage-name">{{ b.stage }}</span>
                      <span aria-hidden="true" class="stage-date" data-testid="bar-date">{{
                        formatDayMonth(b.date)
                      }}</span>
                      @if (b.rolledBack) {
                        <span aria-hidden="true" class="stage-date">rolled back</span>
                      }
                      <span class="visually-hidden">{{ b.text }}</span>
                    </span>
                  }
                </td>
              }
            </tr>
          }
        </tbody>
      </table>
    </div>

    <details class="dates">
      <summary>Stage dates as a table</summary>
      <table class="dates-table" data-testid="dates-table">
        <caption class="visually-hidden">
          Planned and actual dates per service version and stage
        </caption>
        <thead>
          <tr>
            <th scope="col">Service</th>
            <th scope="col">Version</th>
            @for (name of selected(); track name) {
              <th scope="col" [attr.data-stage]="name">{{ name }}</th>
            }
          </tr>
        </thead>
        <tbody>
          @for (v of view(); track v.row.key) {
            <tr data-testid="dates-row" [attr.data-service]="v.row.service">
              <td>{{ v.row.service }}</td>
              <td>{{ v.row.version }}</td>
              @for (d of v.dates; track d.stage) {
                <td [attr.data-stage]="d.stage" [attr.data-kind]="d.kind">
                  @for (line of d.lines; track line) {
                    <div>{{ line }}</div>
                  } @empty {
                    <span aria-label="no date">—</span>
                  }
                </td>
              }
            </tr>
          }
        </tbody>
      </table>
    </details>
  `,
  styles: `
    :host {
      display: block;
    }
    .scroll {
      overflow-x: auto;
      background: var(--cs-container);
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 0.25rem 0.25rem 0.5rem 0;
    }
    .grid,
    .dates-table {
      border-collapse: collapse;
      width: 100%;
    }
    th,
    td {
      padding: 0 0.75rem;
      text-align: start;
      white-space: nowrap;
      color: var(--cs-heading);
    }
    .grid td {
      height: 3rem;
    }
    .dates-table th,
    .dates-table td {
      padding: 0.35rem 0.75rem;
      border-bottom: 1px solid var(--cs-border);
    }
    .name-head,
    .name {
      width: 16rem;
      min-width: 16rem;
      max-width: 16rem;
      box-sizing: border-box;
      overflow: hidden;
    }
    /* The names and versions stay while the weeks scroll (REQ-DSH-046). */
    .grid .name-head,
    .grid .name,
    .grid .version,
    .grid .lead {
      position: sticky;
      left: 0;
      z-index: 2;
      background: var(--cs-container);
    }
    .grid .version {
      left: 16rem;
    }
    .grid tbody tr:hover .name,
    .grid tbody tr:hover .version {
      background: var(--cs-raised);
    }
    .name-head,
    th[scope='col'] {
      font-weight: 600;
    }
    thead th[scope='col'] {
      height: 2.75rem;
      font-size: 0.9rem;
    }
    .name {
      padding-inline-start: calc(0.75rem + var(--depth, 0) * 1.4rem);
    }
    .name-cell {
      display: flex;
      align-items: center;
      gap: 0.5rem;
    }
    .cube {
      color: var(--cs-secondary);
    }
    .cube.root {
      color: var(--cs-accent);
    }
    .week {
      position: relative;
      min-width: 3.75rem;
      padding: 0;
      text-align: center;
    }
    tbody .week {
      border-inline-start: 1px dashed var(--cs-border);
    }
    th.week {
      font-weight: 500;
      color: var(--cs-heading);
      background: var(--cs-raised);
      border-inline-start: 1px solid #fff;
    }
    .week-detail {
      display: block;
      white-space: normal;
    }
    .sprint-detail {
      min-width: 6.5rem;
      font-size: 0.6rem;
      line-height: 1.2;
      color: var(--cs-secondary);
    }
    .sprint-row td {
      padding: 0 0 2px;
      border: 0;
    }
    .sprint-bands {
      display: flex;
      height: 1.4rem;
    }
    .sprint-band {
      flex-basis: 0;
      min-width: 0;
      overflow: hidden;
      text-align: center;
      font-size: 0.75rem;
      font-weight: 700;
      line-height: 1.4rem;
      color: #0f141a;
      border-inline-start: 1px solid #fff;
    }
    .sprint-band.gap {
      background: transparent;
    }
    .band-row th,
    .band-row td {
      padding-block: 0;
      height: 2.5rem;
    }
    .band {
      text-align: center;
      color: var(--cs-heading);
      font-weight: 600;
      font-size: 0.95rem;
      text-transform: capitalize;
      letter-spacing: 0.01em;
    }
    .band-row th:first-child,
    .band-row td:first-child {
      border-top-left-radius: 0.5rem;
    }
    .band-row .band:first-of-type {
      border-top-left-radius: 0.6rem;
    }
    .band-row .band:last-of-type {
      border-top-right-radius: 0.6rem;
    }
    tbody tr {
      transition: background-color 120ms ease;
    }
    tbody tr:hover {
      background: var(--cs-raised);
    }
    .band.tone-0,
    .tone-0 {
      background-color: #5ea2f5;
    }
    .tone-1 {
      background-color: #f7a53a;
    }
    .tone-2 {
      background-color: #55c27e;
    }
    .tone-3 {
      background-color: #b79cf0;
    }
    .bar {
      display: block;
      margin: 0.3rem 0;
      height: 2.2rem;
      line-height: 1.05rem;
      padding: 0.1rem 0.5rem;
      color: var(--cs-heading);
      font-size: 0.8rem;
      font-weight: 500;
      text-align: start;
      overflow: hidden;
      border-radius: 0.5rem;
      box-shadow:
        0 1px 3px rgb(20 40 80 / 20%),
        inset 0 1px 0 rgb(255 255 255 / 35%);
      transition:
        transform 120ms ease,
        box-shadow 120ms ease;
    }
    .stage-name,
    .stage-date {
      display: block;
    }
    .stage-date {
      font-size: 0.7rem;
      font-weight: 600;
    }
    .bar:hover {
      transform: translateY(-1px);
      box-shadow: 0 3px 8px rgb(20 40 80 / 25%);
    }
    .bar.planned {
      background-image: linear-gradient(var(--cs-planned-overlay), var(--cs-planned-overlay));
    }
    .bar.rolled-back {
      height: auto;
      border: 1px dashed var(--cs-input-border);
      background-color: var(--cs-raised);
      color: var(--si-sys-color-text-weak);
    }
    .today,
    .today-line {
      position: absolute;
      top: 0;
      bottom: 0;
      width: 2px;
      background: #1b2a41;
      pointer-events: none;
      z-index: 1;
    }
    .today::after {
      content: '';
      position: absolute;
      bottom: -5px;
      left: -4px;
      width: 10px;
      height: 10px;
      background: #1f6fe0;
      transform: rotate(45deg);
    }
    button {
      all: unset;
      cursor: pointer;
    }
    .select {
      font-weight: 500;
    }
    .select:hover {
      text-decoration: underline;
    }
    .toggle,
    .spacer {
      display: inline-flex;
      justify-content: center;
      align-items: center;
      width: 1.25rem;
      color: var(--cs-secondary);
    }
    button:focus-visible {
      outline: 2px solid #1f6fe0;
      outline-offset: 2px;
    }
    tbody tr:hover td {
      background: var(--cs-raised);
    }
    tr.selected td {
      background: var(--cs-selected);
    }
    tr.selected td.week {
      background: var(--cs-selected);
    }
    .dates {
      margin: 0.75rem 0.5rem;
      color: var(--cs-secondary);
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
export class ReleaseGrid implements OnChanges {
  protected readonly formatDayMonth = formatDayMonth;
  protected readonly isoWeek = isoWeek;
  private readonly api = inject(DEPENDENCIES_API);

  readonly members = input.required<MemberInfo[]>();
  /** All stage names of the project, in order: a stage keeps its color. */
  readonly stageNames = input.required<string[]>();
  readonly selected = input.required<string[]>();
  readonly trainStart = input.required<string>();
  readonly trainEnd = input.required<string>();
  readonly schedule = input<SprintSchedule>();
  readonly versionId = input<string>();
  readonly choose = output<string>();
  /** A context menu was asked for on a row, at a screen position (REQ-DSH-029). */
  readonly menu = output<{ row: GridRow; x: number; y: number }>();

  protected menuAt(event: MouseEvent, row: GridRow): void {
    event.preventDefault();
    event.stopPropagation();
    this.menu.emit({ row, x: event.clientX, y: event.clientY });
  }

  /** The context-menu key and Shift+F10 open the menu of the focused row. */
  protected menuKey(event: KeyboardEvent, row: GridRow): void {
    if (event.key !== 'ContextMenu' && !(event.key === 'F10' && event.shiftKey)) return;
    event.preventDefault();
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    this.menu.emit({ row, x: box.left, y: box.bottom });
  }

  private readonly rows = signal<GridRow[]>([]);
  private readonly serviceDeps = new Map<string, DependencyInfo[]>();

  protected readonly weeks = computed(() => weeksOf(this.trainStart(), this.trainEnd()));
  protected readonly today = computed(() => {
    const position = todayPosition(new Date(), this.weeks());
    if (position === undefined) return undefined;
    const scaled = position * this.weeks().length;
    return { week: Math.floor(scaled), offset: scaled - Math.floor(scaled) };
  });
  protected readonly view = computed<GridView[]>(() =>
    this.rows().map((row) => ({
      row,
      cells: this.weeks().map((w) =>
        barsOf(row.stages, this.selected(), this.weeks()).filter((b) => b.week === w.index),
      ),
      dates: this.selected().map((stage) => {
        const status = row.stages.find((s) => s.stageName === stage) ?? { stageName: stage };
        const cell = stageCell(status);
        const dates = [
          ...(status.plannedDate ? [status.plannedDate] : []),
          ...(status.actualAt ? [new Date(status.actualAt).toISOString().slice(0, 10)] : []),
        ];
        const schedule = this.schedule();
        return {
          stage,
          ...cell,
          lines: cell.lines.map((line, index) => {
            const number = schedule ? sprintAt(schedule, dates[index]) : undefined;
            return number === undefined ? line : `${line} — Sprint ${number}`;
          }),
        };
      }),
    })),
  );

  protected weekBands(schedule: SprintSchedule, week: Week) {
    const from = week.start < this.trainStart() ? this.trainStart() : week.start;
    const end = Math.min(
      Date.parse(`${week.start}T00:00:00Z`) + 6 * 86_400_000,
      Date.parse(`${this.trainEnd()}T00:00:00Z`),
    );
    return sprintBands(schedule, from, new Date(end).toISOString().slice(0, 10));
  }

  protected weekSprints(schedule: SprintSchedule, week: Week): string[] {
    const from = week.start < this.trainStart() ? this.trainStart() : week.start;
    const end = Math.min(
      Date.parse(`${week.start}T00:00:00Z`) + 6 * 86_400_000,
      Date.parse(`${this.trainEnd()}T00:00:00Z`),
    );
    return sprintWeekText(schedule, from, new Date(end).toISOString().slice(0, 10));
  }
  /**
   * One row of stage bands, like the reference: each stage starts in the week
   * of its first date and runs until the next stage starts (the last one to
   * its own last week). The weeks before the first stage and after the last
   * are empty. A stage keeps at least one week.
   */
  protected readonly bandRows = computed(() => {
    const count = this.weeks().length;
    const bands = bandsOf(
      this.rows().map((r) => r.stages),
      this.selected(),
      this.weeks(),
    ).sort((a, b) => a.from - b.from);
    if (bands.length === 0) return [];
    const segments: BandSegment[] = [];
    let cursor = 0;
    bands.forEach((band, i) => {
      const start = Math.max(band.from, cursor);
      const next = bands[i + 1];
      const end = Math.min(count - 1, Math.max(start, next ? next.from - 1 : band.to));
      if (start > cursor) segments.push({ span: start - cursor });
      segments.push({ stage: band.stage, span: end - start + 1 });
      cursor = end + 1;
    });
    if (cursor < count) segments.push({ span: count - cursor });
    return [{ stage: 'all', segments }];
  });

  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  /** The last failed read of a row's dependencies. */
  protected readonly failure = signal<RowFailure | null>(null);

  constructor() {
    // Each new range of weeks starts at today (REQ-DSH-046).
    const range = computed(() => `${this.trainStart()} ${this.trainEnd()}`);
    afterRenderEffect(() => {
      range();
      if (this.view().length === 0) return;
      untracked(() => {
        if (this.focused === range()) return;
        const root = this.host.nativeElement;
        const scroller = root.querySelector<HTMLElement>('.scroll');
        const marker = root.querySelector('[data-testid="today-marker"]');
        if (!scroller || !marker) return;
        focusToday(scroller, marker, root.querySelector('thead th.version'));
        this.focused = range();
      });
    });
  }

  private focused = '';

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['members']) this.load();
  }

  protected tone(stage: string): number {
    return Math.max(0, this.stageNames().indexOf(stage)) % 4;
  }

  protected async toggle(row: GridRow): Promise<void> {
    if (row.expanded) {
      this.rows.update((list) => collapse(list, row.key));
      return;
    }
    const members = this.members();
    let deps: DependencyInfo[];
    try {
      deps = await this.serviceDependenciesOf(row.id);
    } catch (error) {
      if (this.members() === members) this.failure.set(failureOf(row.service, error));
      return;
    }
    this.failure.set(null);
    const stages = await Promise.all(
      deps.map(async (dep): Promise<StageLike[]> => {
        const ref = serviceRefOf(dep);
        if (!ref || row.path.includes(ref.id)) return [];
        return this.api.version(ref.id).then(
          (v) => v.stages,
          () => [],
        );
      }),
    );
    const children = deps.flatMap((dep, i) => childRow(dep, row, stages[i]) ?? []);
    this.rows.update((list) =>
      children.length > 0
        ? insertChildren(list, row.key, children)
        : list.map((r) => (r.key === row.key ? { ...r, expandable: false } : r)),
    );
  }

  private async serviceDependenciesOf(versionId: string): Promise<DependencyInfo[]> {
    const known = this.serviceDeps.get(versionId);
    if (known) return known;
    const deps = serviceDependencies(await this.api.list(versionId));
    this.serviceDeps.set(versionId, deps);
    return deps;
  }

  /**
   * The members are the top rows. Their dependencies are read only when a row is
   * expanded (REQ-DSH-017), so opening a large train does not ask once per member.
   */
  private load(): void {
    this.serviceDeps.clear();
    this.failure.set(null);
    this.rows.set(this.members().map((m) => memberRow(m, true)));
  }
}
