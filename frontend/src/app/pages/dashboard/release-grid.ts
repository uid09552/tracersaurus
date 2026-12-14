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
} from '@angular/core';
import { DEPENDENCIES_API, DependencyInfo } from '../../api/dependencies-api';
import type { MemberInfo } from '../../api/trains-api';
import { stageCell, type StageCell } from './dashboard.logic';
import { collapse, insertChildren, serviceRefOf } from './dependency-tree.logic';
import { GridRow, childRow, memberRow, serviceDependencies } from './release-grid.logic';
import { Bar, bandsOf, barsOf, todayPosition, weeksOf, type StageLike } from './timeline.logic';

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
  template: `
    <div class="scroll">
      <table class="grid" data-testid="release-grid">
        <caption class="visually-hidden">
          Release train timeline: service versions and their dependencies by week
        </caption>
        <thead>
          @for (band of bandRows(); track band.stage) {
            <tr class="band-row">
              <td colspan="2"></td>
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
          <tr>
            <th scope="col" class="name-head">Service / component</th>
            <th scope="col">Version</th>
            @for (w of weeks(); track w.index) {
              <th scope="col" class="week" [attr.data-week]="w.index">
                {{ w.label }}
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
                @if (v.row.expandable) {
                  <button
                    type="button"
                    class="toggle"
                    data-testid="row-toggle"
                    [attr.aria-expanded]="v.row.expanded"
                    [attr.aria-label]="(v.row.expanded ? 'Collapse ' : 'Expand ') + v.row.service"
                    (click)="toggle(v.row)"
                  >
                    {{ v.row.expanded ? '▾' : '▸' }}
                  </button>
                } @else {
                  <span class="spacer"></span>
                }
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
              </td>
              <td data-testid="row-version">{{ v.row.version }}</td>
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
                      [attr.class]="'bar ' + b.kind + ' tone-' + tone(b.stage)"
                    >
                      <span aria-hidden="true">{{ b.stage }}</span>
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
    .scroll {
      overflow-x: auto;
      border: 1px solid var(--si-sys-color-border-3);
    }
    .grid,
    .dates-table {
      border-collapse: collapse;
      width: 100%;
    }
    th,
    td {
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-3, 0.75rem);
      text-align: start;
      border-bottom: 1px solid var(--si-sys-color-border-3);
      white-space: nowrap;
    }
    .name-head,
    .name {
      min-width: 15rem;
    }
    .name {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
      padding-inline-start: calc(var(--theme-space-3, 0.75rem) + var(--depth, 0) * 1.5rem);
    }
    .week {
      position: relative;
      min-width: 4.5rem;
      text-align: center;
      border-inline-start: 1px solid var(--si-sys-color-border-3);
    }
    th.week {
      font-weight: normal;
      color: var(--si-sys-color-text-weak);
    }
    .band-row th,
    .band-row td {
      padding-block: var(--theme-space-1, 0.25rem);
      border-bottom: 0;
    }
    .band {
      text-align: center;
      color: var(--si-sys-color-text-on-accent);
    }
    .tone-0 {
      background: var(--si-ref-color-data-deep-blue-700);
      border-color: var(--si-ref-color-data-deep-blue-700);
    }
    .tone-1 {
      background: var(--si-ref-color-data-orange-700);
      border-color: var(--si-ref-color-data-orange-700);
    }
    .tone-2 {
      background: var(--si-ref-color-data-green-700);
      border-color: var(--si-ref-color-data-green-700);
    }
    .tone-3 {
      background: var(--si-ref-color-data-purple-700);
      border-color: var(--si-ref-color-data-purple-700);
    }
    .bar {
      display: inline-block;
      padding-inline: var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-border-radius-s, 4px);
      border: 2px solid transparent;
      color: var(--si-sys-color-text-on-accent);
      font-size: var(--theme-font-size-small, 0.875rem);
    }
    .bar.planned {
      background: transparent;
      color: var(--si-sys-color-text-primary);
      border-style: dashed;
    }
    .today,
    .today-line {
      position: absolute;
      top: 0;
      bottom: 0;
      width: 2px;
      background: var(--si-sys-color-text-primary);
      pointer-events: none;
    }
    button {
      all: unset;
      cursor: pointer;
    }
    .select {
      text-decoration: underline;
    }
    .toggle,
    .spacer {
      display: inline-block;
      width: 1.5rem;
      text-align: center;
    }
    button:focus-visible {
      outline: 2px solid var(--si-sys-color-text-primary);
    }
    tr.selected td {
      background: var(--si-sys-color-background-2);
    }
    .dates {
      margin-block: var(--theme-space-3, 0.75rem);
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
  private readonly api = inject(DEPENDENCIES_API);

  readonly members = input.required<MemberInfo[]>();
  /** All stage names of the project, in order: a stage keeps its color. */
  readonly stageNames = input.required<string[]>();
  readonly selected = input.required<string[]>();
  readonly trainStart = input.required<string>();
  readonly trainEnd = input.required<string>();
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
      dates: this.selected().map((stage) => ({
        stage,
        ...stageCell(row.stages.find((s) => s.stageName === stage) ?? { stageName: stage }),
      })),
    })),
  );
  protected readonly bandRows = computed(() => {
    const count = this.weeks().length;
    return bandsOf(
      this.rows().map((r) => r.stages),
      this.selected(),
      this.weeks(),
    ).map((band): { stage: string; segments: BandSegment[] } => ({
      stage: band.stage,
      segments: [
        { span: band.from },
        { stage: band.stage, span: band.to - band.from + 1 },
        { span: count - band.to - 1 },
      ].filter((s) => s.span > 0),
    }));
  });

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['members']) void this.load();
  }

  protected tone(stage: string): number {
    return Math.max(0, this.stageNames().indexOf(stage)) % 4;
  }

  protected async toggle(row: GridRow): Promise<void> {
    if (row.expanded) {
      this.rows.update((list) => collapse(list, row.key));
      return;
    }
    const deps = await this.serviceDependenciesOf(row.id);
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
    const deps = serviceDependencies(await this.api.list(versionId).catch(() => []));
    this.serviceDeps.set(versionId, deps);
    return deps;
  }

  /** The members are the top rows. A row is expandable once its dependencies are known to include service versions. */
  private async load(): Promise<void> {
    const members = this.members();
    this.serviceDeps.clear();
    this.rows.set(members.map((m) => memberRow(m, false)));
    await Promise.all(members.map((m) => this.serviceDependenciesOf(m.id)));
    if (this.members() !== members) return; // other members arrived meanwhile
    this.rows.set(members.map((m) => memberRow(m, (this.serviceDeps.get(m.id)?.length ?? 0) > 0)));
  }
}
