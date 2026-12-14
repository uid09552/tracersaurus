import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, signal } from '@angular/core';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { VERSIONS_API, VersionInfo, provideVersionsApi } from '../../api/versions-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from './versions.logic';

/**
 * The versions of one service (T4.6), newest version first, with the current
 * state of every stage. Withdrawn (archived) versions are hidden unless asked for.
 */
@Component({
  selector: 'app-version-list',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [ErrorState],
  template: `
    <a [href]="'/projects/' + projectId + '/services/' + serviceId" (click)="go($event, back())"
      >Back to the service</a
    >
    <h1 class="ix-text-h1" data-testid="versions-title">{{ serviceName() }} versions</h1>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <ix-checkbox
        data-testid="include-archived"
        label="Show withdrawn versions"
        [checked]="includeArchived()"
        (checkedChange)="toggleArchived($event.detail)"
      ></ix-checkbox>

      @if (!loading() && versions().length === 0) {
        <ix-empty-state
          data-testid="empty-state"
          header="No versions yet"
          subHeader="A pipeline records a version when it builds one."
        ></ix-empty-state>
      } @else {
        <table class="table" data-testid="versions-table">
          <caption class="visually-hidden">
            Versions
          </caption>
          <thead>
            <tr>
              <th scope="col">Version</th>
              <th scope="col">Stages</th>
              <th scope="col">Released</th>
              <th scope="col">Status</th>
            </tr>
          </thead>
          <tbody>
            @for (v of versions(); track v.id) {
              <tr data-testid="version-row">
                <td>
                  <a
                    data-testid="version-link"
                    [href]="'/projects/' + projectId + '/versions/' + v.id"
                    (click)="go($event, ['/projects', projectId, 'versions', v.id])"
                    >{{ v.version }}</a
                  >
                </td>
                <td data-testid="version-stages">
                  @for (s of v.stages; track s.stageId) {
                    <span class="chip">{{ s.stageName }}: {{ label(s.state) }}</span>
                  }
                </td>
                <td data-testid="version-released">
                  {{ v.releasedAt ? v.releasedAt.slice(0, 10) : '' }}
                </td>
                <td data-testid="version-status">{{ v.archived ? 'Withdrawn' : 'Active' }}</td>
              </tr>
            }
          </tbody>
        </table>
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" (click)="more()">Show more</ix-button>
        }
      }
    }
  `,
  styles: `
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
    .chip {
      display: inline-block;
      margin-inline-end: var(--theme-space-2, 0.5rem);
      white-space: nowrap;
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
export class VersionList implements OnInit {
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected projectId = '';
  protected serviceId = '';
  protected readonly serviceName = signal('Service');
  protected readonly versions = signal<VersionInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly includeArchived = signal(false);
  protected readonly label = stateLabel;

  protected back(): string[] {
    return ['/projects', this.projectId, 'services', this.serviceId];
  }

  /** A plain link that routes inside the app (`RouterLink` would land in the first bundle). */
  protected go(event: Event, commands: string[]): void {
    event.preventDefault();
    void this.router.navigate(commands);
  }

  async ngOnInit(): Promise<void> {
    const params = this.route.snapshot.paramMap;
    this.projectId = params.get('projectId') ?? '';
    this.serviceId = params.get('serviceId') ?? '';
    try {
      this.serviceName.set((await this.api.service(this.serviceId)).name);
    } catch (e) {
      this.fail(e);
      return;
    }
    await this.load();
  }

  protected async toggleArchived(on: boolean): Promise<void> {
    this.includeArchived.set(on);
    await this.load();
  }

  private async load(): Promise<void> {
    this.loading.set(true);
    try {
      const page = await this.api.versions(this.serviceId, {
        includeArchived: this.includeArchived(),
      });
      this.versions.set(page.items);
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      this.fail(e);
    } finally {
      this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    try {
      const page = await this.api.versions(this.serviceId, {
        includeArchived: this.includeArchived(),
        cursor: this.next(),
      });
      this.versions.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.fail(e);
    }
  }

  private fail(e: unknown): void {
    this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
  }
}
