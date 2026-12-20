import { AppCheckbox } from '../../shared/fields';
import { FormCard } from '../../shared/form-card';
import { DataTable, TableColumn } from '../../shared/data-table';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnInit,
  computed,
  inject,
  input,
  signal,
} from '@angular/core';
import { Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { DEPENDENTS_API, VersionDependent, provideDependentsApi } from '../../api/dependents-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from './versions.logic';

type Row = VersionDependent & { id: string };

/**
 * "Used by" (T6.5, REQ-DEP-007): the service versions that depend on this one,
 * for impact analysis. Direct dependents first; indirect ones on request, with
 * the path that links them. Withdrawn versions that are left out are counted.
 */
@Component({
  selector: 'app-dependents-panel',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideDependentsApi()],
  imports: [AppCheckbox, DataTable, AutoMore, ErrorState, FormCard],
  template: `
    <app-form-card
      heading="Used by"
      headingId="dependents-heading"
      icon="graph"
      data-testid="dependents-panel"
      [compact]="true"
    >
      <app-checkbox
        data-testid="dependents-transitive"
        label="Include indirect dependents"
        [checked]="transitive()"
        (checkedChange)="setTransitive($event.detail)"
      ></app-checkbox>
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
        <app-data-table
          testid="dependents-table"
          ariaLabel="Service versions that depend on this version"
          [rows]="rows()"
          [columns]="columns"
          (linked)="goto($event.row)"
        />
        @if (next()) {
          <ix-button
            variant="secondary"
            data-testid="dependents-more"
            [appAutoMore]="next()"
            (click)="more()"
            >Show more</ix-button
          >
        }
      }
    </app-form-card>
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
export class DependentsPanel implements OnInit {
  readonly versionId = input.required<string>();
  private readonly api = inject(DEPENDENTS_API);
  private readonly router = inject(Router);

  protected readonly items = signal<VersionDependent[]>([]);
  protected readonly rows = computed<Row[]>(() =>
    this.items().map((d) => ({ ...d, id: d.serviceVersion.serviceVersionId })),
  );
  protected readonly columns: TableColumn<Row>[] = [
    { id: 'service', header: 'Service', value: (d) => d.serviceVersion.serviceName },
    { id: 'project', header: 'Project', value: (d) => d.projectName },
    {
      id: 'version',
      header: 'Version',
      testid: 'dependents-version',
      value: (d) => d.serviceVersion.version,
      href: (d) =>
        `/projects/${d.serviceVersion.projectId}/versions/${d.serviceVersion.serviceVersionId}`,
    },
    {
      id: 'via',
      header: 'Via',
      value: (d) => (d.direct ? 'Direct' : (d.path ?? []).join(' → ')),
    },
    {
      id: 'stages',
      header: 'Stages',
      value: (d) => d.stages.map((s) => `${s.stageName}: ${stateLabel(s.state)}`).join(', '),
    },
  ];
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly truncated = signal(false);
  protected readonly archivedHidden = signal(0);
  protected readonly transitive = signal(false);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);

  async ngOnInit(): Promise<void> {
    await this.load();
  }

  protected goto(d: VersionDependent): void {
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
