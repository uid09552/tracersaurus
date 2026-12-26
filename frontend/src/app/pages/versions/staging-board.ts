import { AppCheckbox, AppInput } from '../../shared/fields';
import { formatDate } from '../../shared/dates';
import { DataTable, TableColumn } from '../../shared/data-table';
import { AutoMore } from '../../shared/auto-more';
import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { BoardInfo, BoardQuery, VERSIONS_API, provideVersionsApi } from '../../api/versions-api';
import { ErrorState } from '../../states/error-state';
import { Icon } from '../dashboard/icon';
import { asOfTime, pastDate, utcToday } from './board.logic';

type Cell = BoardInfo['rows'][number]['cells'][number];
type BoardRow = { id: string; serviceName: string; cells: Cell[] };

/**
 * The staging board (T4.6): for each service, the newest version that reached
 * each stage, and the next planned one. Table first: it is read on small
 * screens and by screen readers too. With a past date in the URL (`asOf`) it
 * shows what was published at the end of that day, without plans (REQ-BOARD-007).
 */
@Component({
  selector: 'app-staging-board',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [AppCheckbox, AppInput, DataTable, AutoMore, Icon, ErrorState],
  template: `
    <a class="back-link" [href]="'/projects/' + projectId" (click)="back($event)"
      ><app-icon name="back" />Back to the project</a
    >
    <h1 class="ix-text-h1">Staging board</h1>

    <div class="date">
      <app-input
        data-testid="board-date"
        label="Date"
        type="date"
        [value]="draft()"
        [lastDate]="today"
        (valueChange)="pickDate($event.detail)"
      ></app-input>
      @if (asOf()) {
        <ix-button variant="secondary" data-testid="board-today" (click)="showDate(null)"
          >Today</ix-button
        >
      }
    </div>
    @if (asOf(); as date) {
      <ix-message-bar type="information" persistent data-testid="board-as-of"
        >State at the end of {{ date }} (UTC)</ix-message-bar
      >
    }

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      @if (!asOf()) {
        <app-checkbox
          data-testid="include-archived"
          label="Include withdrawn versions"
          [checked]="includeArchived()"
          (checkedChange)="toggleArchived($event.detail)"
        ></app-checkbox>
      }

      @if (board(); as b) {
        @if (b.rows.length === 0) {
          <ix-empty-state
            data-testid="empty-state"
            header="No services yet"
            subHeader="Add a service to the project to see where its versions are."
          ></ix-empty-state>
        } @else {
          <app-data-table
            testid="board-table"
            ariaLabel="Newest version per service and stage"
            [rows]="boardRows(b)"
            [columns]="boardColumns(b)"
            (linked)="openCell($event.row, $event.column)"
          />
          @if (b.nextCursor) {
            <ix-button
              variant="secondary"
              data-testid="more"
              [appAutoMore]="b.nextCursor"
              (click)="more()"
              >Show more</ix-button
            >
          }
        }
      }
    }
  `,
  styles: `
    .date {
      display: flex;
      align-items: flex-end;
      gap: var(--theme-space-2, 0.5rem);
      margin-block-end: var(--theme-space-2, 0.5rem);
    }
    ix-message-bar {
      display: block;
      margin: 0 0 var(--theme-space-2, 0.5rem);
    }
    .soft {
      color: var(--si-sys-color-text-weak);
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
export class StagingBoard implements OnInit {
  protected readonly formatDate = formatDate;
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected projectId = '';
  protected readonly board = signal<BoardInfo | null>(null);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly includeArchived = signal(false);
  /** The past date shown (YYYY-MM-DD), `null` for the current board. */
  protected readonly asOf = signal<string | null>(null);
  /** What the date field holds, also while a date is being typed. */
  protected readonly draft = signal('');
  /** Counts the reads, so that a late answer for another date is dropped. */
  private reads = 0;

  protected get today(): string {
    return utcToday(new Date());
  }

  protected back(event: Event): void {
    event.preventDefault();
    void this.router.navigate(['/projects', this.projectId]);
  }

  protected boardRows(b: BoardInfo): BoardRow[] {
    return b.rows.map((r) => ({ id: r.serviceId, serviceName: r.serviceName, cells: r.cells }));
  }

  protected boardColumns(b: BoardInfo): TableColumn<BoardRow>[] {
    const cellOf = (row: BoardRow, stageId: string) => row.cells.find((c) => c.stageId === stageId);
    return [
      { id: 'service', header: 'Service', testid: 'board-service', value: (r) => r.serviceName },
      ...b.stages.map((s) => ({
        id: s.id,
        header: s.name,
        testid: 'board-cell',
        value: (r: BoardRow) => {
          const cell = cellOf(r, s.id);
          return cell?.latestReleased ? cell.latestReleased.version : cell ? this.none(cell) : '';
        },
        href: (r: BoardRow) => {
          const released = cellOf(r, s.id)?.latestReleased;
          return released
            ? `/projects/${this.projectId}/versions/${released.serviceVersionId}`
            : '';
        },
        sub: (r: BoardRow) => {
          const cell = cellOf(r, s.id);
          return [
            cell?.latestReleased ? formatDate(cell.latestReleased.actualAt) : '',
            cell?.nextPlanned && !this.asOf()
              ? `Next: ${cell.nextPlanned.version} on ${formatDate(cell.nextPlanned.plannedDate)}`
              : '',
          ]
            .filter(Boolean)
            .join(' · ');
        },
      })),
    ];
  }

  protected openCell(row: BoardRow, stageId: string): void {
    const released = row.cells.find((c) => c.stageId === stageId)?.latestReleased;
    if (released) {
      void this.router.navigate([
        '/projects',
        this.projectId,
        'versions',
        released.serviceVersionId,
      ]);
    }
  }

  /** An empty cell says what the stage asks for, so a gap is not mistaken for a missing rule. */
  protected none(cell: Cell): string {
    return cell.requirement === 'mandatory' ? 'Not reached (mandatory)' : 'Not reached';
  }

  ngOnInit(): void {
    this.projectId = this.route.snapshot.paramMap.get('projectId') ?? '';
    let first = true;
    this.route.queryParamMap.subscribe((params) => {
      const date = pastDate(params.get('asOf'), new Date());
      if (!first && date === this.asOf()) return;
      first = false;
      this.asOf.set(date);
      this.draft.set(date ?? '');
      // Rows and cursor belong to the date they were read for.
      this.board.set(null);
      void this.load();
    });
  }

  protected pickDate(value: string): void {
    this.draft.set(value);
    // Half a typed date changes nothing.
    if (/^\d{4}-\d{2}-\d{2}$/.test(value)) this.showDate(pastDate(value, new Date()));
  }

  /** The date is in the URL, so that the page can be shared. */
  protected showDate(date: string | null): void {
    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams: { asOf: date },
      queryParamsHandling: 'merge',
    });
  }

  private query(cursor?: string): BoardQuery {
    const date = this.asOf();
    return {
      includeArchived: this.includeArchived(),
      asOf: date ? asOfTime(date) : undefined,
      cursor,
    };
  }

  protected async toggleArchived(on: boolean): Promise<void> {
    this.includeArchived.set(on);
    await this.load();
  }

  private async load(): Promise<void> {
    const read = ++this.reads;
    try {
      const board = await this.api.board(this.projectId, this.query());
      if (read !== this.reads) return;
      this.board.set(board);
      this.error.set(null);
    } catch (e) {
      if (read !== this.reads) return;
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected async more(): Promise<void> {
    const current = this.board();
    if (!current?.nextCursor) return;
    const read = this.reads;
    try {
      const page = await this.api.board(this.projectId, this.query(current.nextCursor));
      if (read !== this.reads) return;
      this.board.set({
        ...current,
        rows: [...current.rows, ...page.rows],
        nextCursor: page.nextCursor,
      });
    } catch (e) {
      if (read !== this.reads) return;
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
