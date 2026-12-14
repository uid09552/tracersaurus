import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnDestroy,
  OnInit,
  computed,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import type { Subscription } from 'rxjs';
import { ActivatedRoute, Params, Router } from '@angular/router';
import { ApiError, FieldProblem } from '../../api/api';
import {
  DEPENDENCIES_API,
  SbomInfo,
  VersionInfo,
  provideDependenciesApi,
} from '../../api/dependencies-api';
import {
  MemberInfo,
  NewTrain,
  TRAINS_API,
  TrainInfo,
  provideTrainsApi,
} from '../../api/trains-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { ProjectsService } from '../../shell/projects.service';
import { fieldErrors } from '../projects/projects.logic';
import { checkTrain } from '../trains/trains.logic';
import { pickId, selectedStages, stagesParam } from './dashboard.logic';
import { ContextMenu, type MenuItem } from './context-menu';
import type { GridRow } from './release-grid.logic';
import { DependencyGraph } from './dependency-graph';
import { DependencyTree } from './dependency-tree';
import { progressOf, relatedTrains } from './overview.logic';
import { ReleaseGrid } from './release-grid';
import { windowOf } from './timeline.logic';
import { TrainOverview } from './train-overview';

interface Modal {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

type Failure = { title: string; traceId?: string };

/**
 * The main dashboard (DSH): the service versions of one release train and
 * their dependencies on a week timeline, the details of the selected version,
 * its dependency tree and graph, and the train's overview. The project, train,
 * stage selection and selected version are in the URL, so links can be shared.
 */
@Component({
  selector: 'app-dashboard',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideTrainsApi(), provideDependenciesApi()],
  imports: [ContextMenu, DependencyGraph, DependencyTree, ErrorState, ReleaseGrid, TrainOverview],
  template: `
    <div class="page" data-testid="dashboard-page" (contextmenu)="areaMenu($event)">
      <h1 class="ix-text-h1" data-testid="page-title">Dashboard</h1>

      @if (failure(); as f) {
        <app-error-state [title]="f.title" [traceId]="f.traceId" />
      } @else {
        <div class="toolbar">
          @if (trains().length > 0) {
            <ix-select
              data-testid="train-select"
              label="Release train"
              [value]="trainId() ?? ''"
              (valueChange)="chooseTrain($event.detail)"
            >
              @for (t of trains(); track t.id) {
                <ix-select-item [label]="t.name" [value]="t.id" />
              }
            </ix-select>
          }
          @if (stageNames().length > 0) {
            <fieldset class="stages">
              <legend>Stages</legend>
              @for (name of stageNames(); track name) {
                <ix-checkbox
                  [attr.data-testid]="'stage-filter-' + name"
                  [label]="name"
                  [checked]="selected().includes(name)"
                  (checkedChange)="toggleStage(name, $event.detail)"
                ></ix-checkbox>
              }
            </fieldset>
          }
          @if (session.canWrite() && projectId()) {
            <ix-button variant="secondary" data-testid="new-train" (click)="openCreate()"
              >New release train</ix-button
            >
          }
          @if (session.canWrite() && trainId()) {
            <ix-button data-testid="new-release" (click)="newRelease()">New release</ix-button>
          }
        </div>

        @if (projectsLoaded() && projects.projects().length === 0) {
          <ix-empty-state
            data-testid="empty-state"
            header="No projects yet"
            [description]="session.canWrite() ? undefined : askAUser"
            [action]="session.canWrite() ? 'New project' : undefined"
            (actionClick)="newProject()"
          ></ix-empty-state>
        } @else if (trainsLoaded() && !trainsError() && trains().length === 0 && !trainId()) {
          <ix-empty-state
            data-testid="empty-state"
            header="No release trains yet"
            [description]="session.canWrite() ? undefined : askAUser"
            [action]="session.canWrite() ? 'New release train' : undefined"
            (actionClick)="openCreate()"
          ></ix-empty-state>
        } @else {
          @if (membersLoaded() && members().length === 0) {
            <ix-empty-state
              data-testid="empty-state"
              header="No services in this release train yet"
              [action]="session.canWrite() ? 'Add service versions' : undefined"
              (actionClick)="newRelease()"
            ></ix-empty-state>
          }

          @if (members().length > 0) {
            <div class="row">
              <div class="wide">
                <app-release-grid
                  [members]="members()"
                  [stageNames]="stageNames()"
                  [selected]="selected()"
                  [trainStart]="window().start"
                  [trainEnd]="window().end"
                  [versionId]="versionId()"
                  (choose)="selectVersion($event)"
                  (menu)="rowMenu($event)"
                />
              </div>
              @if (detail(); as d) {
                <aside
                  class="card side"
                  data-testid="details"
                  aria-label="Selected service version"
                >
                  <h2 class="ix-text-h2">
                    {{ d.serviceName }} – {{ d.version }}
                    @if (d.releasedAt) {
                      <span class="pill" data-testid="details-released">Released</span>
                    }
                  </h2>
                  @if (tagList(d).length > 0) {
                    <p class="pills">
                      @for (tag of tagList(d); track tag) {
                        <span class="pill">{{ tag }}</span>
                      }
                    </p>
                  }
                  <h3 class="ix-text-h3">General information</h3>
                  <dl>
                    <dt>Version</dt>
                    <dd>{{ d.version }}</dd>
                    <dt>Release train</dt>
                    <dd>{{ trainName() ?? '—' }}</dd>
                    <dt>Stages</dt>
                    <dd>
                      @for (s of d.stages; track s.stageId) {
                        <span class="stage">{{ s.stageName }}{{ s.actualAt ? ' ✓' : '' }}</span>
                      }
                    </dd>
                    <dt>Released on</dt>
                    <dd [attr.title]="d.releasedAt ?? null">{{ when(d.releasedAt) }}</dd>
                  </dl>
                  @if (sbom(); as b) {
                    <section data-testid="sbom-summary" aria-label="SBOM summary">
                      <h3 class="ix-text-h3">SBOM summary</h3>
                      <dl>
                        <dt>Components</dt>
                        <dd>{{ b.componentCount ?? '—' }}</dd>
                        <dt>Status</dt>
                        <dd>{{ b.status }}</dd>
                      </dl>
                      <a
                        [href]="'/projects/' + d.projectId + '/versions/' + d.id"
                        (click)="openVersion($event, d)"
                        >View full SBOM</a
                      >
                    </section>
                  }
                  <a
                    data-testid="details-version-link"
                    [href]="'/projects/' + d.projectId + '/versions/' + d.id"
                    (click)="openVersion($event, d)"
                    >View version{{ d.currentSbomId ? ' and SBOM' : '' }}</a
                  >
                </aside>
              }
            </div>
          }

          @if (projectId() && (members().length > 0 || trainsError() || trains().length > 0)) {
            <div class="row">
              @if (members().length > 0) {
                <div class="wide">
                  <app-dependency-graph [root]="treeRoot()" />
                  <app-dependency-tree [root]="treeRoot()" />
                </div>
              }
              <div class="side">
                <app-train-overview
                  [trainName]="trainName()"
                  [progress]="progress()"
                  [related]="related()"
                  [error]="trainsError()"
                  [trainId]="trainId()"
                  (choose)="chooseTrain($event)"
                  (menu)="trainMenu($event)"
                />
              </div>
            </div>
          }
        }
      }
    </div>
    <app-context-menu />
    <ix-modal data-testid="train-dialog">
      <ix-modal-header>New release train</ix-modal-header>
      <ix-modal-content>
        @if (errors()['form']; as message) {
          <p role="alert" data-testid="error-form">{{ message }}</p>
        }
        <ix-input
          data-testid="train-name"
          label="Name"
          [value]="name"
          (valueChange)="name = $event.detail"
          [class.ix-invalid]="!!errors()['name']"
        ></ix-input>
        @if (errors()['name']; as message) {
          <p role="alert" data-testid="error-name">{{ message }}</p>
        }
        <ix-input
          data-testid="train-start"
          label="Start date"
          type="date"
          [value]="startDate"
          (valueChange)="startDate = $event.detail"
        ></ix-input>
        @if (errors()['startDate']; as message) {
          <p role="alert" data-testid="error-start">{{ message }}</p>
        }
        <ix-input
          data-testid="train-end"
          label="End date"
          type="date"
          [value]="endDate"
          (valueChange)="endDate = $event.detail"
        ></ix-input>
        @if (errors()['endDate']; as message) {
          <p role="alert" data-testid="error-end">{{ message }}</p>
        }
        <ix-textarea
          data-testid="train-description"
          label="Description"
          [value]="description"
          (valueChange)="description = $event.detail"
        ></ix-textarea>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog().dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-train" (click)="saveTrain()">Create train</ix-button>
      </ix-modal-footer>
    </ix-modal>
  `,
  styles: `
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-4, 1rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .stages {
      display: flex;
      gap: var(--theme-space-3, 0.75rem);
      border: 0;
      padding: 0;
    }
    .stages legend {
      font-size: var(--theme-font-size-small, 0.875rem);
    }
    .row {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-4, 1rem);
      align-items: flex-start;
      margin-block-end: var(--theme-space-4, 1rem);
    }
    .wide {
      flex: 999 1 560px;
      min-width: 0;
    }
    .side {
      flex: 1 1 300px;
      min-width: 0;
    }
    .card {
      border: 1px solid var(--si-sys-color-border-3);
      padding: var(--theme-space-4, 1rem);
    }
    .pill {
      display: inline-block;
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: 999px;
      padding-inline: var(--theme-space-3, 0.75rem);
      margin-inline-end: var(--theme-space-2, 0.5rem);
      font-size: var(--theme-font-size-small, 0.875rem);
    }
    dl {
      display: grid;
      grid-template-columns: max-content 1fr;
      gap: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
    }
    dt {
      color: var(--si-sys-color-text-weak);
    }
    dd {
      margin: 0;
    }
    .stage {
      margin-inline-end: var(--theme-space-3, 0.75rem);
    }
  `,
})
export class Dashboard implements OnInit, OnDestroy {
  private readonly trainsApi = inject(TRAINS_API);
  private readonly depsApi = inject(DEPENDENCIES_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private sub?: Subscription;
  protected readonly session = inject(SessionService);
  protected readonly projects = inject(ProjectsService);
  protected readonly askAUser = 'Ask a user of your tenant to create one';

  private readonly params = signal(this.route.snapshot.queryParamMap);
  protected readonly versionId = computed(() => this.params().get('version') ?? undefined);

  protected readonly projectsLoaded = signal(false);
  protected readonly trains = signal<TrainInfo[]>([]);
  protected readonly trainsLoaded = signal(false);
  /** A failed train list does not hide the table of a train named in the URL (REQ-DSH-024). */
  protected readonly trainsError = signal<Failure | null>(null);
  protected readonly members = signal<MemberInfo[]>([]);
  protected readonly membersLoaded = signal(false);
  protected readonly failure = signal<Failure | null>(null);
  protected readonly detail = signal<VersionInfo | undefined>(undefined);
  protected readonly errors = signal<Record<string, string>>({});
  /** The current SBOM of the selected version, when it has one (REQ-DSH-028). */
  protected readonly sbom = signal<SbomInfo | undefined>(undefined);
  private readonly contextMenu = viewChild.required(ContextMenu);

  protected name = '';
  protected startDate = '';
  protected endDate = '';
  protected description = '';

  protected readonly projectId = computed(() =>
    pickId(this.projects.projects(), this.params().get('project') ?? undefined),
  );
  /** The train in the URL, even when the list does not show it: the API answers 404 then (REQ-DSH-008). */
  protected readonly trainId = computed(() =>
    pickId(this.trains(), this.params().get('train') ?? undefined),
  );
  private readonly train = computed(() => this.trains().find((t) => t.id === this.trainId()));
  protected readonly trainName = computed(() => this.train()?.name);

  /** Stage names in the project's order, from the members' stage status. */
  protected readonly stageNames = computed(() => {
    const names: string[] = [];
    for (const m of this.members()) {
      for (const s of m.stages) if (!names.includes(s.stageName)) names.push(s.stageName);
    }
    return names;
  });
  protected readonly selected = computed(() =>
    selectedStages(this.params().get('stages'), this.stageNames()),
  );
  protected readonly window = computed(() => {
    const t = this.train();
    return t
      ? { start: t.startDate, end: t.endDate }
      : windowOf(
          this.members().map((m) => m.stages),
          new Date(),
        );
  });
  protected readonly progress = computed(() =>
    progressOf(
      this.members().map((m) => m.stages),
      this.stageNames(),
    ),
  );
  protected readonly related = computed(() => relatedTrains(this.trains(), this.trainId()));
  protected readonly treeRoot = computed(() => {
    const d = this.detail();
    return d ? { id: d.id, label: `${d.serviceName} ${d.version}` } : undefined;
  });

  private loadedProject: string | undefined;
  private loadedTrain: string | undefined;
  private loadedVersion: string | undefined;

  async ngOnInit(): Promise<void> {
    await this.projects.load();
    this.projectsLoaded.set(true);
    // Plain subscription instead of `effect`: effects would pull the effect machinery into the first bundle.
    this.sub = this.route.queryParamMap.subscribe((params) => {
      this.params.set(params);
      void this.refresh();
    });
  }

  ngOnDestroy(): void {
    this.sub?.unsubscribe();
  }

  protected dialog(): Modal {
    return this.host.nativeElement.querySelector('ix-modal') as unknown as Modal;
  }

  protected tagList(version: VersionInfo): string[] {
    return Object.entries(version.tags ?? {}).map(([k, v]) => (v ? `${k}: ${v}` : k));
  }

  protected when(timestamp: string | undefined): string {
    return timestamp ? new Date(timestamp).toLocaleString() : '—';
  }

  protected chooseTrain(value: string | string[]): void {
    const id = Array.isArray(value) ? value[0] : value;
    if (id && id !== this.trainId()) void this.go({ train: id, version: null });
  }

  protected toggleStage(name: string, on: boolean): void {
    const current = this.selected();
    const next = this.stageNames().filter((s) => (s === name ? on : current.includes(s)));
    if (next.length === 0) return; // at least one stage stays on screen
    void this.go({ stages: stagesParam(next, this.stageNames()) ?? null });
  }

  protected selectVersion(id: string): void {
    void this.go({ version: id });
  }

  protected newProject(): void {
    void this.router.navigate(['/projects'], { queryParams: { new: 1 } });
  }

  /** "New release" and "Add service versions": the train page is where versions join a train. */
  protected newRelease(): void {
    const project = this.projectId();
    const train = this.trainId();
    if (project && train) void this.router.navigate(['/projects', project, 'trains', train]);
  }

  protected openVersion(event: Event, version: VersionInfo): void {
    event.preventDefault();
    void this.router.navigate(['/projects', version.projectId, 'versions', version.id]);
  }

  protected openCreate(): void {
    this.name = '';
    this.startDate = '';
    this.endDate = '';
    this.description = '';
    this.errors.set({});
    void this.dialog().showModal();
  }

  protected async saveTrain(): Promise<void> {
    const project = this.projectId();
    if (!project) return;
    const draft = {
      name: this.name,
      startDate: this.startDate,
      endDate: this.endDate,
      description: this.description,
    };
    const problems = checkTrain(draft);
    // A train is saved by name, so the same name would silently overwrite its dates.
    if (!problems['name'] && this.trains().some((t) => t.name === draft.name)) {
      problems['name'] = 'A train with this name already exists.';
    }
    this.errors.set(problems);
    if (Object.keys(problems).length > 0) return;
    const body: NewTrain = {
      name: draft.name,
      startDate: draft.startDate,
      endDate: draft.endDate,
      ...(draft.description ? { description: draft.description } : {}),
    };
    try {
      const train = await this.trainsApi.create(project, body);
      await this.dialog().dismissModal();
      await this.loadTrains(project);
      await this.go({ train: train.id, version: null });
    } catch (e) {
      const problem = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
      const fields: FieldProblem[] = problem.errors.length
        ? problem.errors
        : [{ pointer: '', message: problem.detail ?? problem.title }];
      this.errors.set(fieldErrors(fields));
    }
  }

  /** Loads what the URL names and has not been loaded yet: the trains of the project, the members of the train, the selected version. */
  private async refresh(): Promise<void> {
    const project = this.projectId();
    if (project && project !== this.loadedProject) {
      this.loadedProject = project;
      await this.loadTrains(project);
    }
    const train = this.trainId();
    if (train && train !== this.loadedTrain) {
      this.loadedTrain = train;
      await this.loadMembers(train);
    }
    const version = this.versionId();
    if (version !== this.loadedVersion || (version && !this.detail())) {
      this.loadedVersion = version;
      await this.loadDetail(version);
    }
  }

  private go(params: Params): Promise<boolean> {
    return this.router.navigate([], {
      relativeTo: this.route,
      queryParams: params,
      queryParamsHandling: 'merge',
    });
  }

  private async loadTrains(project: string): Promise<void> {
    this.trainsLoaded.set(false);
    try {
      const page = await this.trainsApi.trains(project, { includeArchived: false });
      this.trains.set(page.items);
      this.trainsError.set(null);
    } catch (error) {
      this.trains.set([]);
      this.trainsError.set(failureOf(error));
    } finally {
      this.trainsLoaded.set(true);
    }
  }

  private async loadMembers(train: string): Promise<void> {
    this.membersLoaded.set(false);
    try {
      this.members.set(await this.trainsApi.members(train));
      this.failure.set(null);
    } catch (error) {
      this.members.set([]);
      this.failure.set(failureOf(error));
    } finally {
      this.membersLoaded.set(true);
    }
  }

  /** The selected version: a member, or a dependency that is fetched. */
  private async loadDetail(version: string | undefined): Promise<void> {
    this.sbom.set(undefined);
    if (!version) {
      this.detail.set(undefined);
      return;
    }
    const member = this.members().find((m) => m.id === version);
    const found = member ?? (await this.depsApi.version(version).catch(() => undefined));
    this.detail.set(found);
    const sbomId = found?.currentSbomId;
    if (sbomId) {
      const sbom = await this.depsApi.sbom(sbomId).catch(() => undefined);
      if (this.detail()?.id === found.id) this.sbom.set(sbom);
    }
  }

  /** What a context menu action does, set when the menu opens. */
  private openMenu(event: { x: number; y: number }, items: MenuItem[], go: (id: string) => void) {
    this.contextMenu().open(event.x, event.y, items, go);
  }

  /** A row of the release table (REQ-DSH-029). */
  protected rowMenu(event: { row: GridRow; x: number; y: number }): void {
    const project = this.projectId();
    const train = this.trainId();
    if (!project) return;
    const row = event.row;
    const write = this.session.canWrite();
    const items: MenuItem[] = [{ id: 'version', label: 'Open version' }];
    if (row.serviceId) {
      items.push(
        write ? { id: 'service', label: 'Edit service' } : { id: 'service', label: 'Open service' },
      );
    }
    if (write && train) items.push({ id: 'members', label: 'Manage release train members' });
    this.openMenu(event, items, (id) => {
      const target: Record<string, string[] | undefined> = {
        version: ['/projects', project, 'versions', row.id],
        service: row.serviceId ? ['/projects', project, 'services', row.serviceId] : undefined,
        members: train ? ['/projects', project, 'trains', train] : undefined,
      };
      const path = target[id];
      if (path) void this.router.navigate(path);
    });
  }

  /** The empty area of the page: create things (REQ-DSH-030). Other elements keep the browser's menu. */
  protected areaMenu(event: MouseEvent): void {
    if (event.defaultPrevented || !this.session.canWrite()) return;
    const target = event.target as HTMLElement;
    if (
      target.closest(
        'a, button, input, textarea, select, table, canvas, ix-select, ix-checkbox, ix-input, ix-textarea, ix-modal, app-dependency-graph, app-dependency-tree, app-train-overview, aside',
      )
    )
      return;
    const items: MenuItem[] = [];
    if (this.projectId()) items.push({ id: 'train', label: 'New release train' });
    if (this.trainId()) items.push({ id: 'release', label: 'New release' });
    items.push({ id: 'project', label: 'New project' });
    event.preventDefault();
    this.openMenu({ x: event.clientX, y: event.clientY }, items, (id) => {
      if (id === 'train') this.openCreate();
      else if (id === 'release') this.newRelease();
      else this.newProject();
    });
  }

  /** A train of the overview (REQ-DSH-031). */
  protected trainMenu(event: { trainId: string; x: number; y: number }): void {
    const project = this.projectId();
    if (!project) return;
    const items: MenuItem[] = [{ id: 'open', label: 'Open release train' }];
    if (this.session.canWrite()) items.push({ id: 'edit', label: 'Edit release train' });
    this.openMenu(event, items, () => {
      void this.router.navigate(['/projects', project, 'trains', event.trainId]);
    });
  }
}

function failureOf(error: unknown): Failure {
  if (error instanceof ApiError) return { title: error.title, traceId: error.traceId };
  return { title: 'The dashboard could not be loaded.' };
}
