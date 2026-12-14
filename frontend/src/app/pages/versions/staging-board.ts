import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { BoardInfo, VERSIONS_API, provideVersionsApi } from '../../api/versions-api';
import { ErrorState } from '../../states/error-state';

type Cell = BoardInfo['rows'][number]['cells'][number];

/**
 * The staging board (T4.6): for each service, the newest version that reached
 * each stage, and the next planned one. Table first: it is read on small
 * screens and by screen readers too.
 */
@Component({
  selector: 'app-staging-board',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [ErrorState],
  template: `
    <a [href]="'/projects/' + projectId" (click)="go($event, ['/projects', projectId])"
      >Back to the project</a
    >
    <h1 class="ix-text-h1">Staging board</h1>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <ix-checkbox
        data-testid="include-archived"
        label="Include withdrawn versions"
        [checked]="includeArchived()"
        (checkedChange)="toggleArchived($event.detail)"
      ></ix-checkbox>

      @if (board(); as b) {
        @if (b.rows.length === 0) {
          <ix-empty-state
            data-testid="empty-state"
            header="No services yet"
            subHeader="Add a service to the project to see where its versions are."
          ></ix-empty-state>
        } @else {
          <div class="scroll">
            <table class="table" data-testid="board-table">
              <caption class="visually-hidden">
                Newest version per service and stage
              </caption>
              <thead>
                <tr>
                  <th scope="col">Service</th>
                  @for (s of b.stages; track s.id) {
                    <th scope="col" data-testid="board-stage">{{ s.name }}</th>
                  }
                </tr>
              </thead>
              <tbody>
                @for (row of b.rows; track row.serviceId) {
                  <tr data-testid="board-row">
                    <th scope="row" data-testid="board-service">{{ row.serviceName }}</th>
                    @for (cell of row.cells; track cell.stageId) {
                      <td data-testid="board-cell">
                        @if (cell.latestReleased; as r) {
                          <a
                            data-testid="board-released"
                            [href]="'/projects/' + projectId + '/versions/' + r.serviceVersionId"
                            (click)="
                              go($event, ['/projects', projectId, 'versions', r.serviceVersionId])
                            "
                            >{{ r.version }}</a
                          >
                          <span class="soft">{{ r.actualAt.slice(0, 10) }}</span>
                        } @else {
                          <span class="soft" data-testid="board-none">{{ none(cell) }}</span>
                        }
                        @if (cell.nextPlanned; as p) {
                          <div class="soft" data-testid="board-planned">
                            Next: {{ p.version }} on {{ p.plannedDate }}
                          </div>
                        }
                      </td>
                    }
                  </tr>
                }
              </tbody>
            </table>
          </div>
          @if (b.nextCursor) {
            <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
          }
        }
      }
    }
  `,
  styles: `
    .scroll {
      overflow-x: auto;
    }
    .table {
      width: 100%;
      border-collapse: collapse;
      border: 1px solid var(--si-sys-color-border-3);
      margin-block: var(--theme-space-4, 1rem);
    }
    th,
    td {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      text-align: start;
      border-bottom: 1px solid var(--si-sys-color-border-3);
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
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected projectId = '';
  protected readonly board = signal<BoardInfo | null>(null);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly includeArchived = signal(false);

  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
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
      this.board.set(await this.api.board(this.projectId, this.includeArchived()));
      this.error.set(null);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected async more(): Promise<void> {
    const current = this.board();
    if (!current?.nextCursor) return;
    try {
      const page = await this.api.board(this.projectId, this.includeArchived(), current.nextCursor);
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
