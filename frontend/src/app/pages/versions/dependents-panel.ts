import { CUSTOM_ELEMENTS_SCHEMA, Component, OnInit, inject, input, signal } from '@angular/core';
import { Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { DEPENDENTS_API, VersionDependent, provideDependentsApi } from '../../api/dependents-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from './versions.logic';

/**
 * "Used by" (T6.5, REQ-DEP-007): the service versions that depend on this one,
 * for impact analysis. Direct dependents first; indirect ones on request, with
 * the path that links them. Withdrawn versions that are left out are counted.
 */
@Component({
  selector: 'app-dependents-panel',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideDependentsApi()],
  imports: [ErrorState],
  template: `
    <section aria-labelledby="dependents-heading" data-testid="dependents-panel">
      <h2 id="dependents-heading" class="ix-text-h2">Used by</h2>
      <ix-checkbox
        data-testid="dependents-transitive"
        label="Include indirect dependents"
        [checked]="transitive()"
        (checkedChange)="setTransitive($event.detail)"
      ></ix-checkbox>
      @if (archivedHidden()) {
        <p class="soft" data-testid="dependents-archived">
          {{ archivedHidden() }} withdrawn
          {{ archivedHidden() === 1 ? 'version is' : 'versions are' }} not shown.
        </p>
      }
      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else if (items().length === 0 && !loading()) {
        <p class="soft" data-testid="dependents-empty">No service version depends on this one.</p>
      } @else {
        @if (truncated()) {
          <p role="alert" data-testid="dependents-truncated">
            The list is incomplete: the search stopped at its limits.
          </p>
        }
        <table class="table" data-testid="dependents-table">
          <caption class="visually-hidden">
            Service versions that depend on this version
          </caption>
          <thead>
            <tr>
              <th scope="col">Service</th>
              <th scope="col">Project</th>
              <th scope="col">Version</th>
              <th scope="col">Via</th>
              <th scope="col">Stages</th>
            </tr>
          </thead>
          <tbody>
            @for (d of items(); track d.serviceVersion.serviceVersionId) {
              <tr data-testid="dependents-row">
                <td>{{ d.serviceVersion.serviceName }}</td>
                <td>{{ d.projectName }}</td>
                <td>
                  <a
                    data-testid="dependents-version"
                    [href]="
                      '/projects/' +
                      d.serviceVersion.projectId +
                      '/versions/' +
                      d.serviceVersion.serviceVersionId
                    "
                    (click)="goto($event, d)"
                    >{{ d.serviceVersion.version }}</a
                  >
                </td>
                <td>{{ d.direct ? 'Direct' : (d.path ?? []).join(' → ') }}</td>
                <td>{{ stages(d) }}</td>
              </tr>
            }
          </tbody>
        </table>
        @if (next()) {
          <ix-button variant="secondary" data-testid="dependents-more" (click)="more()"
            >Show more</ix-button
          >
        }
      }
    </section>
  `,
  styles: `
    .table {
      width: 100%;
      border-collapse: collapse;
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
export class DependentsPanel implements OnInit {
  readonly versionId = input.required<string>();
  private readonly api = inject(DEPENDENTS_API);
  private readonly router = inject(Router);

  protected readonly items = signal<VersionDependent[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly truncated = signal(false);
  protected readonly archivedHidden = signal(0);
  protected readonly transitive = signal(false);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);

  async ngOnInit(): Promise<void> {
    await this.load();
  }

  protected stages(d: VersionDependent): string {
    return d.stages.map((s) => `${s.stageName}: ${stateLabel(s.state)}`).join(', ');
  }

  protected goto(event: Event, d: VersionDependent): void {
    event.preventDefault();
    const v = d.serviceVersion;
    void this.router.navigate(['/projects', v.projectId, 'versions', v.serviceVersionId]);
  }

  protected async setTransitive(on: boolean): Promise<void> {
    this.transitive.set(on);
    await this.load();
  }

  private async load(): Promise<void> {
    this.loading.set(true);
    try {
      const page = await this.api.of(this.versionId(), this.transitive());
      this.items.set(page.items);
      this.next.set(page.nextCursor);
      this.truncated.set(page.truncated);
      this.archivedHidden.set(page.archivedHidden ?? 0);
      this.error.set(null);
    } catch (e) {
      this.items.set([]);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      this.loading.set(false);
    }
  }

  protected async more(): Promise<void> {
    try {
      const page = await this.api.of(this.versionId(), this.transitive(), this.next());
      this.items.update((all) => [...all, ...page.items]);
      this.next.set(page.nextCursor);
    } catch (e) {
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }
}
