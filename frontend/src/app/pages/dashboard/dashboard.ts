import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnDestroy,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import type { Subscription } from 'rxjs';
import { ActivatedRoute, Params, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { MemberInfo, TRAINS_API, TrainInfo, provideTrainsApi } from '../../api/trains-api';
import { SessionService } from '../../auth/session.service';
import { ErrorState } from '../../states/error-state';
import { ProjectsService } from '../../shell/projects.service';
import { DependencyTree } from './dependency-tree';
import { pickId, selectedStages, stageCell, stagesParam } from './dashboard.logic';

interface Column {
  stage: string;
  kind: 'actual' | 'planned' | 'none';
  lines: string[];
}

interface Row {
  id: string;
  service: string;
  version: string;
  columns: Column[];
}

/**
 * The main dashboard (DSH): the service versions of one release train, each in
 * its stage bars, and the details of the selected version. The project, train,
 * stage selection and selected version are in the URL, so links can be shared.
 */
@Component({
  selector: 'app-dashboard',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideTrainsApi()],
  imports: [DependencyTree, ErrorState],
  template: `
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
              <ix-select-item [value]="t.id">{{ t.name }}</ix-select-item>
            }
          </ix-select>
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
        @if (session.canWrite() && trainId()) {
          <ix-button data-testid="new-release" (click)="newRelease()">New release</ix-button>
        }
      </div>

      @if (projectsLoaded() && projects.projects().length === 0) {
        <ix-empty-state data-testid="empty-state" header="No projects yet"></ix-empty-state>
      } @else if (trainsLoaded() && trains().length === 0) {
        <ix-empty-state data-testid="empty-state" header="No release trains yet"></ix-empty-state>
      } @else if (membersLoaded() && members().length === 0) {
        <ix-empty-state
          data-testid="empty-state"
          header="No services in this release train yet"
        ></ix-empty-state>
      } @else if (members().length > 0) {
        <div class="layout">
          <table class="table" data-testid="dashboard-table">
            <caption class="visually-hidden">
              Service versions of the release train by stage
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
              @for (r of rows(); track r.id) {
                <tr data-testid="dashboard-row" [attr.data-service]="r.service">
                  <td>
                    <button
                      type="button"
                      data-testid="row-select"
                      [attr.aria-pressed]="r.id === versionId()"
                      (click)="selectVersion(r.id)"
                    >
                      {{ r.service }}
                    </button>
                  </td>
                  <td data-testid="row-version">{{ r.version }}</td>
                  @for (c of r.columns; track c.stage) {
                    <td [attr.data-stage]="c.stage" [attr.data-kind]="c.kind">
                      @if (c.kind === 'none') {
                        <span class="none" aria-label="no date">—</span>
                      } @else {
                        <span [attr.class]="'bar ' + c.kind">
                          @for (line of c.lines; track line) {
                            <span>{{ line }}</span>
                          }
                        </span>
                      }
                    </td>
                  }
                </tr>
              }
            </tbody>
          </table>

          @if (details(); as d) {
            <aside class="details" data-testid="details" aria-label="Selected service version">
              <h2 class="ix-text-h2">{{ d.serviceName }}</h2>
              <p>Version {{ d.version }}</p>
              <ul>
                @for (s of d.stages; track s.stageId) {
                  <li>
                    <strong>{{ s.stageName }}</strong>
                    @for (line of lines(s); track line) {
                      <span> · {{ line }}</span>
                    }
                  </li>
                }
              </ul>
            </aside>
          }
        </div>
        <app-dependency-tree [root]="treeRoot()" />
      }
    }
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
    .layout {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-4, 1rem);
      align-items: flex-start;
    }
    .table {
      flex: 999 1 560px;
      min-width: 0;
      border-collapse: collapse;
      border: 1px solid var(--si-sys-color-border-3);
    }
    th,
    td {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
      text-align: start;
      border-bottom: 1px solid var(--si-sys-color-border-3);
      vertical-align: top;
    }
    button {
      all: unset;
      cursor: pointer;
      text-decoration: underline;
    }
    button:focus-visible {
      outline: 2px solid var(--theme-color-primary);
    }
    .bar {
      display: inline-flex;
      flex-direction: column;
      padding: var(--theme-space-1, 0.25rem) var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-border-radius-s, 4px);
    }
    .bar.actual {
      background: var(--theme-color-primary);
      color: var(--theme-color-primary-contrast, var(--theme-color-default-contrast));
    }
    .bar.planned {
      border: 1px dashed var(--theme-color-primary);
    }
    .details {
      flex: 1 1 240px;
      min-width: 0;
      border: 1px solid var(--si-sys-color-border-3);
      padding: var(--theme-space-4, 1rem);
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
export class Dashboard implements OnInit, OnDestroy {
  private readonly api = inject(TRAINS_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private sub?: Subscription;
  protected readonly session = inject(SessionService);
  protected readonly projects = inject(ProjectsService);

  private readonly params = signal(this.route.snapshot.queryParamMap);
  protected readonly versionId = computed(() => this.params().get('version') ?? undefined);

  protected readonly projectsLoaded = signal(false);
  protected readonly trains = signal<TrainInfo[]>([]);
  protected readonly trainsLoaded = signal(false);
  protected readonly members = signal<MemberInfo[]>([]);
  protected readonly membersLoaded = signal(false);
  protected readonly failure = signal<{ title: string; traceId?: string } | null>(null);

  private readonly projectId = computed(() =>
    pickId(this.projects.projects(), this.params().get('project') ?? undefined),
  );
  /** The train in the URL, even when the list does not show it: the API answers 404 then (REQ-DSH-008). */
  protected readonly trainId = computed(() =>
    pickId(this.trains(), this.params().get('train') ?? undefined),
  );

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
  protected readonly rows = computed<Row[]>(() =>
    this.members().map((m) => ({
      id: m.id,
      service: m.serviceName ?? '',
      version: m.version,
      columns: this.selected().map((stage) => {
        const status = m.stages.find((s) => s.stageName === stage);
        return { stage, ...(status ? stageCell(status) : { kind: 'none' as const, lines: [] }) };
      }),
    })),
  );
  protected readonly treeRoot = computed(() => {
    const d = this.details();
    return d ? { id: d.id, label: `${d.serviceName} ${d.version}` } : undefined;
  });
  protected readonly details = computed(() =>
    this.members().find((m) => m.id === this.versionId()),
  );

  private loadedProject: string | undefined;
  private loadedTrain: string | undefined;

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

  protected lines(status: MemberInfo['stages'][number]): string[] {
    return stageCell(status).lines;
  }

  protected chooseTrain(value: string | string[]): void {
    const id = Array.isArray(value) ? value[0] : value;
    if (id) void this.go({ train: id, version: null });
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

  protected newRelease(): void {
    const project = this.projectId();
    const train = this.trainId();
    if (project && train) void this.router.navigate(['/projects', project, 'trains', train]);
  }

  /** Loads what the URL names and has not been loaded yet: first the trains of the project, then the members of the train. */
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
      const page = await this.api.trains(project, { includeArchived: false });
      this.trains.set(page.items);
      this.failure.set(null);
    } catch (error) {
      this.failure.set(failureOf(error));
    } finally {
      this.trainsLoaded.set(true);
    }
  }

  private async loadMembers(train: string): Promise<void> {
    this.membersLoaded.set(false);
    try {
      this.members.set(await this.api.members(train));
      this.failure.set(null);
    } catch (error) {
      this.members.set([]);
      this.failure.set(failureOf(error));
    } finally {
      this.membersLoaded.set(true);
    }
  }
}

function failureOf(error: unknown): { title: string; traceId?: string } {
  if (error instanceof ApiError) return { title: error.title, traceId: error.traceId };
  return { title: 'The dashboard could not be loaded.' };
}
