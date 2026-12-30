import { AppCheckbox, AppInput } from '../../shared/fields';
import { AppModal } from '../../shared/modal';
import { formatDate } from '../../shared/dates';
import { AutoMore } from '../../shared/auto-more';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  computed,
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
import { ReleaseActions } from '../releases/release-actions';
import { ComponentsPanel } from './components-panel';
import { DependentsPanel } from './dependents-panel';
import { MarkdownView } from './markdown-view';
import { SbomPanel } from './sbom-panel';
import { nextRelease, stageCell } from './versions.logic';
import { Icon } from '../dashboard/icon';

/**
 * The versions of one service (T4.6), newest version first, with the current
 * state of every stage. Withdrawn (archived) versions are hidden unless asked for.
 */
@Component({
  selector: 'app-version-list',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideVersionsApi()],
  imports: [
    AppCheckbox,
    AppInput,
    AppModal,
    AutoMore,
    ComponentsPanel,
    ConfirmDialog,
    DependentsPanel,
    ErrorState,
    Icon,
    MarkdownView,
    ReleaseActions,
    SbomPanel,
  ],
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
      @if (!embedded()) {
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
        <div class="scroll" data-testid="versions-table">
          <table aria-label="Versions">
            <thead>
              <tr>
                <th scope="col">Version</th>
                @for (stage of stages(); track stage.stageId) {
                  <th scope="col">{{ stage.stageName }}</th>
                }
                <th scope="col"><span class="visually-hidden">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              @for (v of versions(); track v.id) {
                <tr [class.open]="expanded() === v.id">
                  <td class="version">
                    <button
                      type="button"
                      class="toggle"
                      [attr.aria-expanded]="expanded() === v.id"
                      [attr.aria-label]="'Show details of ' + v.version"
                      (click)="toggle(v.id)"
                    >
                      <span aria-hidden="true">{{ expanded() === v.id ? '▾' : '▸' }}</span>
                    </button>
                    <a
                      data-testid="version-link"
                      [href]="'/projects/' + projectId + '/versions/' + v.id"
                      (click)="go($event, ['/projects', projectId, 'versions', v.id])"
                      >{{ v.version }}</a
                    >
                    @if (v.archived) {
                      <span class="withdrawn" data-testid="version-status">Withdrawn</span>
                    }
                  </td>
                  @for (s of v.stages; track s.stageId) {
                    @let c = cell(s);
                    <td
                      [attr.data-stage]="s.stageName"
                      [attr.data-state]="c.state"
                      [title]="cellTitle(s)"
                      [class]="'stage ' + c.state"
                    >
                      <span aria-hidden="true">{{ symbols[c.state] }}</span>
                      <span class="visually-hidden">{{ words[c.state] }}</span>
                      {{ c.date ? formatDate(c.date) : '' }}
                      @if (c.state === 'skipped' || c.state === 'rolledBack') {
                        <span aria-hidden="true">{{ words[c.state] }}</span>
                      }
                    </td>
                  }
                  <td class="actions">
                    @if (session.canWrite()) {
                      @if (!v.archived && next_(v); as stage) {
                        <button
                          type="button"
                          class="release"
                          data-testid="release-next"
                          [attr.aria-label]="
                            'Release to ' + stage.stageName + ': version ' + v.version
                          "
                          (click)="release(v, stage.stageId)"
                        >
                          Release to {{ stage.stageName }}
                        </button>
                      }
                      <span data-testid="edit-version"
                        ><button
                          type="button"
                          class="icon"
                          title="Edit"
                          [attr.aria-label]="'Edit ' + v.version"
                          (click)="open(v.id)"
                        >
                          <app-icon name="edit" /></button
                      ></span>
                      @if (v.archived) {
                        <span data-testid="restore-version"
                          ><button
                            type="button"
                            class="icon"
                            title="Restore"
                            [attr.aria-label]="'Restore ' + v.version"
                            (click)="setArchived(v, false)"
                          >
                            <app-icon name="undo" /></button
                        ></span>
                      } @else {
                        <span data-testid="delete-version"
                          ><button
                            type="button"
                            class="icon"
                            title="Delete"
                            [attr.aria-label]="'Delete ' + v.version"
                            (click)="remove(v)"
                          >
                            <app-icon name="remove" /></button
                        ></span>
                      }
                    }
                  </td>
                </tr>
                @if (expanded() === v.id) {
                  <tr class="details">
                    <td [attr.colspan]="stages().length + 2" data-testid="version-expanded">
                      <div class="subtabs">
                        @for (t of sections; track t) {
                          <button
                            type="button"
                            [attr.aria-pressed]="section() === t"
                            (click)="section.set(t)"
                          >
                            {{ t }}
                          </button>
                        }
                        <a
                          [href]="'/projects/' + projectId + '/versions/' + v.id"
                          (click)="go($event, ['/projects', projectId, 'versions', v.id])"
                          >Open full page</a
                        >
                      </div>
                      @switch (section()) {
                        @case ('Notes') {
                          @if (v.releaseNotes) {
                            <app-markdown [source]="v.releaseNotes" />
                          } @else {
                            <p>No release notes.</p>
                          }
                        }
                        @case ('Components') {
                          <app-components-panel [versionId]="v.id" />
                        }
                        @case ('SBOMs') {
                          <app-sbom-panel [versionId]="v.id" />
                        }
                        @case ('Used by') {
                          <app-dependents-panel [versionId]="v.id" />
                        }
                      }
                    </td>
                  </tr>
                }
              }
            </tbody>
          </table>
        </div>
        @if (next()) {
          <ix-button variant="secondary" data-testid="more" [appAutoMore]="next()" (click)="more()"
            >Show more</ix-button
          >
        }
      }
      @if (session.canWrite()) {
        <app-release-actions [releases]="[]" (changed)="load()" />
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
    .scroll {
      overflow-x: auto;
      container-type: inline-size;
    }
    table {
      width: 100%;
      border-collapse: collapse;
    }
    th,
    td {
      text-align: start;
      padding: 0.3rem 0.6rem;
      border-bottom: 1px solid var(--cs-border);
      white-space: nowrap;
    }
    tr.open {
      background: var(--cs-raised);
    }
    .details td {
      white-space: normal;
      padding: 0.6rem;
    }
    .published {
      color: var(--cs-ok-text);
    }
    .planned,
    .none,
    .skipped,
    .withdrawn {
      color: var(--cs-secondary);
    }
    .rolledBack {
      color: var(--cs-err-text);
    }
    .withdrawn {
      margin-inline-start: 0.5rem;
    }
    .actions {
      text-align: end;
    }
    button {
      font: inherit;
      color: inherit;
      background: none;
      border: 0;
      padding: 0.15rem 0.4rem;
      cursor: pointer;
      min-width: 24px;
      min-height: 24px;
    }
    button.release {
      border: 1px solid var(--cs-accent);
      border-radius: 999px;
      color: var(--cs-accent);
      padding-inline: 0.7rem;
    }
    button:focus-visible,
    a:focus-visible {
      outline: 2px solid var(--cs-accent);
      outline-offset: 1px;
    }
    .subtabs {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 0.5rem;
      margin-bottom: 0.5rem;
    }
    .subtabs button {
      border-bottom: 2px solid transparent;
    }
    .subtabs button[aria-pressed='true'] {
      border-bottom-color: var(--cs-accent);
      color: var(--cs-accent);
    }
    .subtabs a {
      margin-inline-start: auto;
    }
    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    /* Too narrow for the stage columns (phones): one block per version. */
    @container (max-width: 56rem) {
      table,
      tbody,
      td {
        display: block;
      }
      thead {
        position: absolute;
        width: 1px;
        height: 1px;
        overflow: hidden;
        clip-path: inset(50%);
      }
      tr {
        display: flex;
        flex-wrap: wrap;
        padding-block: 0.4rem;
        border-bottom: 1px solid var(--cs-border);
      }
      td {
        box-sizing: border-box;
        border-bottom: 0;
        padding-block: 0.15rem;
      }
      td.version,
      td.actions,
      .details td {
        flex: 0 0 100%;
        min-width: 0;
      }
      td.stage {
        flex: 0 0 50%;
      }
      td.stage::before {
        content: attr(data-stage) ' ';
        color: var(--cs-secondary);
      }
      .actions {
        text-align: start;
      }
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
  private readonly actions = viewChild.required(ReleaseActions);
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

  protected readonly expanded = signal('');
  protected readonly sections = ['Notes', 'Components', 'SBOMs', 'Used by'] as const;
  protected readonly section = signal<'Notes' | 'Components' | 'SBOMs' | 'Used by'>('Notes');
  /** The stage columns; every version lists all active stages. */
  protected readonly stages = computed(() => this.versions()[0]?.stages ?? []);
  protected readonly cell = stageCell;
  protected readonly next_ = (v: VersionInfo) => nextRelease(v.stages);
  protected readonly symbols = {
    published: '✓',
    planned: '○',
    skipped: '–',
    rolledBack: '↺',
    none: '–',
  } as const;
  protected readonly words = {
    published: 'published',
    planned: 'planned',
    skipped: 'skipped',
    rolledBack: 'rolled back',
    none: 'not planned',
  } as const;

  protected cellTitle(s: VersionInfo['stages'][number]): string {
    const { state, date } = stageCell(s);
    return `${s.stageName}: ${this.words[state]}${date ? ' ' + formatDate(date) : ''}`;
  }

  protected toggle(id: string): void {
    this.section.set('Notes');
    this.expanded.update((open) => (open === id ? '' : id));
  }

  protected release(v: VersionInfo, stageId: string): void {
    this.actions().release(
      {
        serviceVersionId: v.id,
        serviceName: this.serviceName(),
        version: v.version,
        stages: v.stages,
      },
      stageId,
    );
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

  protected async load(): Promise<void> {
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
