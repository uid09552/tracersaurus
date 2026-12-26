import { AppCheckbox } from '../../shared/fields';
import { formatDate } from '../../shared/dates';
import { DataTable, TableColumn } from '../../shared/data-table';
import { AutoMore } from '../../shared/auto-more';
import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { BoardInfo, VERSIONS_API, provideVersionsApi } from '../../api/versions-api';
import { ErrorState } from '../../states/error-state';
import { Icon } from '../dashboard/icon';

type Cell = BoardInfo['rows'][number]['cells'][number];
type BoardRow = { id: string; serviceName: string; cells: Cell[] };

/**
 * The staging board (T4.6): for each service, the newest version that reached
 * each stage, and the next planned one. Table first: it is read on small
 * screens and by screen readers too.
 */
@Component({
  selector: 'app-staging-board',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [AppCheckbox, DataTable, AutoMore, Icon, ErrorState],
  template: `
    <a class="back-link" [href]="'/projects/' + projectId" (click)="back($event)"
      ><app-icon name="back" />Back to the project</a
    >
    <h1 class="ix-text-h1">Staging board</h1>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <app-checkbox
        data-testid="include-archived"
        label="Include withdrawn versions"
        [checked]="includeArchived()"
        (checkedChange)="toggleArchived($event.detail)"
      ></app-checkbox>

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
            cell?.nextPlanned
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

  async ngOnInit(): Promise<void> {
    this.projectId = this.route.snapshot.paramMap.get('projectId') ?? '';
    await this.load();
  }

  protected async toggleArchived(on: boolean): Promise<void> {
    this.includeArchived.set(on);
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      this.board.set(
        await this.api.board(this.projectId, { includeArchived: this.includeArchived() }),
      );
      this.error.set(null);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected async more(): Promise<void> {
    const current = this.board();
    if (!current?.nextCursor) return;
    try {
      const page = await this.api.board(this.projectId, {
        includeArchived: this.includeArchived(),
        cursor: current.nextCursor,
      });
      this.board.set({
        ...current,
        rows: [...current.rows, ...page.rows],
        nextCursor: page.nextCursor,
      });
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
