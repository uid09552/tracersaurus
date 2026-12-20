import { AppCheckbox, AppInput } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { DataTable, TableAction, TableColumn } from '../../shared/data-table';
import { formatDate } from '../../shared/dates';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { SessionService } from '../../auth/session.service';
import { ConfirmDialog } from '../../shared/confirm-dialog';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { VERSIONS_API, VersionInfo, provideVersionsApi } from '../../api/versions-api';
import { ErrorState } from '../../states/error-state';
import { stateLabel } from './versions.logic';
import { Icon } from '../dashboard/icon';

/**
 * The versions of one service (T4.6), newest version first, with the current
 * state of every stage. Withdrawn (archived) versions are hidden unless asked for.
 */
@Component({
  selector: 'app-version-list',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [AppCheckbox, AppInput, AppModal, DataTable, AutoMore, ConfirmDialog, Icon, ErrorState],
  template: `
    @if (!embedded()) {
      <a
        class="back-link"
        [href]="'/projects/' + projectId + '/services/' + serviceId"
        (click)="go($event, back())"
        ><app-icon name="back" />Back to the service</a
      >
    }
    <div class="title-row">
      @if (embedded()) {
        <h2 class="ix-text-h4">Versions</h2>
      } @else {
        <h1 class="ix-text-h1" data-testid="versions-title">{{ serviceName() }} versions</h1>
      }
      @if (session.canWrite() && !error()) {
        <ix-button icon="plus" data-testid="new-version" (click)="openCreate()"
          >New version</ix-button
        >
      }
    </div>
    @if (failure(); as message) {
      <p role="alert" data-testid="version-failure">{{ message }}</p>
    }

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <app-checkbox
        data-testid="include-archived"
        label="Show withdrawn versions"
        [checked]="includeArchived()"
        (checkedChange)="toggleArchived($event.detail)"
      ></app-checkbox>

      @if (!loading() && versions().length === 0) {
        <ix-empty-state
          data-testid="empty-state"
          header="No versions yet"
          subHeader="A pipeline records a version when it builds one."
        ></ix-empty-state>
      } @else {
        <app-data-table
          testid="versions-table"
          ariaLabel="Versions"
          [rows]="versions()"
          [columns]="columns"
          [actions]="session.canWrite() ? actions : []"
          (linked)="open($event.row.id)"
          (acted)="act($event.row, $event.action)"
        />
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
            >Show more</ix-button
          >
        }
      }
    }

    <app-modal size="720" #dialog data-testid="new-version-dialog">
      <ix-modal-header>New version</ix-modal-header>
      <ix-modal-content>
        @if (createError(); as message) {
          <p role="alert" data-testid="new-version-error">{{ message }}</p>
        }
        <app-input
          data-testid="new-version-name"
          label="Version"
          helperText="For example 2.5.0"
          [value]="newVersion"
          (valueChange)="newVersion = $event.detail"
        ></app-input>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog.dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-new-version" [disabled]="saving()" (click)="create()"
          >Create</ix-button
        >
      </ix-modal-footer>
    </app-modal>
    <app-confirm-dialog />
  `,
  styles: `
    .title-row {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
    }
    .row-actions {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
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
  /** Shown as a section of the service page instead of a page of its own. */
  readonly embedded = input(false);
  protected readonly formatDate = formatDate;
  private readonly api = inject(VERSIONS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  protected readonly session = inject(SessionService);
  private readonly confirm = viewChild.required(ConfirmDialog);
  private readonly dialog =
    viewChild.required<
      ElementRef<HTMLElement & { showModal(): void; dismissModal(): Promise<void> }>
    >('dialog');
  protected readonly failure = signal('');
  protected readonly createError = signal('');
  protected readonly saving = signal(false);
  protected newVersion = '';

  protected projectId = '';
  protected serviceId = '';
  protected readonly serviceName = signal('Service');
  protected readonly versions = signal<VersionInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly loading = signal(true);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly includeArchived = signal(false);
  protected readonly label = stateLabel;

  protected readonly columns: TableColumn<VersionInfo>[] = [
    {
      id: 'version',
      header: 'Version',
      testid: 'version-link',
      value: (v) => v.version,
      href: (v) => `/projects/${this.projectId}/versions/${v.id}`,
    },
    {
      id: 'stages',
      header: 'Stages',
      testid: 'version-stages',
      value: () => '',
      badges: (v) => v.stages.map((s) => `${s.stageName}: ${stateLabel(s.state)}`),
    },
    {
      id: 'released',
      header: 'Released',
      testid: 'version-released',
      value: (v) => formatDate(v.releasedAt),
    },
    {
      id: 'status',
      header: 'Status',
      testid: 'version-status',
      value: (v) => (v.archived ? 'Withdrawn' : 'Active'),
    },
  ];
  protected readonly actions: TableAction<VersionInfo>[] = [
    { id: 'edit-version', label: 'Edit', icon: 'edit' },
    { id: 'restore-version', label: 'Restore', icon: 'undo', visible: (v) => v.archived },
    { id: 'delete-version', label: 'Delete', icon: 'remove', visible: (v) => !v.archived },
  ];

  protected act(v: VersionInfo, action: string): void {
    if (action === 'edit-version') this.open(v.id);
    else if (action === 'restore-version') void this.setArchived(v, false);
    else void this.remove(v);
  }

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

  protected open(id: string): void {
    void this.router.navigate(['/projects', this.projectId, 'versions', id]);
  }

  private reason(e: unknown): string {
    if (!(e instanceof ApiError)) return 'Request failed';
    return e.errors[0]?.message ?? e.detail ?? e.title;
  }

  protected openCreate(): void {
    this.newVersion = '';
    this.createError.set('');
    this.dialog().nativeElement.showModal();
  }

  protected async create(): Promise<void> {
    const name = this.newVersion.trim();
    if (!name) {
      this.createError.set('Enter a version number.');
      return;
    }
    this.saving.set(true);
    this.createError.set('');
    try {
      const { id, created } = await this.api.create(this.serviceId, name);
      if (!created) {
        this.createError.set(`Version ${name} already exists.`);
        return;
      }
      await this.dialog().nativeElement.dismissModal();
      this.open(id);
    } catch (e) {
      this.createError.set(
        e instanceof ApiError && e.status === 409
          ? `Version ${name} was deleted. Tick "Show withdrawn versions" to restore it.`
          : this.reason(e),
      );
    } finally {
      this.saving.set(false);
    }
  }

  protected async remove(v: VersionInfo): Promise<void> {
    const yes = await this.confirm().ask(
      'Delete version',
      `Delete version ${v.version}? It is withdrawn: its history is kept and you can restore it.`,
    );
    if (yes) await this.setArchived(v, true);
  }

  protected async setArchived(v: VersionInfo, archived: boolean): Promise<void> {
    this.failure.set('');
    try {
      const { etag } = await this.api.version(v.id);
      await this.api.update(v.id, etag, { archived });
      await this.load();
    } catch (e) {
      this.failure.set(this.reason(e));
    }
  }

  private fail(e: unknown): void {
    this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
  }
}
