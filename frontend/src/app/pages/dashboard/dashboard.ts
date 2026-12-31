import { TourState } from '../../shell/tour-state';
import { AppCheckbox, AppInput, AppTextarea } from '../../shared/fields';
import { BoardEntry, BoardPanel } from '../../shared/board';
import { AppModal } from '../../shared/modal';
import { formatDateTime } from '../../shared/dates';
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
import { ApiError, FieldProblem, SETTINGS_API } from '../../api/api';
import { provideSettingsApi } from '../../api/settings-api';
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
import { Icon } from './icon';
import { ContextMenu, type MenuItem } from './context-menu';
import type { GridRow } from './release-grid.logic';
import { DependencyGraph } from './dependency-graph';
import { DependencyTree } from './dependency-tree';
import { progressOf, relatedTrains, trainStatus } from './overview.logic';
import { rolledBackNote } from '../versions/versions.logic';
import { ReleaseGrid } from './release-grid';
import { windowOf } from './timeline.logic';
import type { DateRange, StageWindowLike } from './train-timeline.logic';
import { TrainOverview } from './train-overview';
import { TrainTimeline } from './train-timeline';
import { SPRINT_API, provideSprintApi } from '../../api/sprints-api';
import { SprintSchedules } from '../../api/sprint-schedules';
import { SprintStatus } from '../../shared/sprint-status';
import { TrainStageData } from './train-stage-data';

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
  providers: [
    provideTrainsApi(),
    provideDependenciesApi(),
    provideSprintApi(),
    provideSettingsApi(),
  ],
  imports: [
    BoardPanel,
    AppCheckbox,
    AppInput,
    AppTextarea,
    AppModal,
    ContextMenu,
    Icon,
    DependencyGraph,
    DependencyTree,
    ErrorState,
    ReleaseGrid,
    SprintStatus,
    TrainOverview,
    TrainTimeline,
  ],
  template: `
    <div class="page" data-testid="dashboard-page" (contextmenu)="areaMenu($event)">
      <header class="head">
        <div>
          <h1 data-testid="page-title">Release Management</h1>
          <p class="sub">
            Track, visualize and manage your release dependencies across services and components.
          </p>
        </div>
      </header>

      @if (failure(); as f) {
        <app-error-state [title]="f.title" [traceId]="f.traceId" />
      } @else {
        @if (projectId()) {
          <app-sprint-status [states]="sprints.states()" (retry)="sprints.retry($event)" />
          @if (stageData.stages(); as state) {
            @if (state.status === 'loading') {
              <p role="status">Loading project stages…</p>
            } @else if (state.status === 'error') {
              <p role="alert">
                Project stages unavailable: {{ state.error.title }}
                @if (state.error.traceId) {
                  (trace {{ state.error.traceId }})
                }
                <ix-button variant="secondary" (click)="stageData.retryStages()">Retry</ix-button>
              </p>
            }
          }
          @for (t of trains(); track t.id) {
            @if (stageData.milestones().get(t.id); as state) {
              @if (state.status === 'loading') {
                <p role="status">Loading milestone stage information for {{ t.name }}…</p>
              } @else if (state.status === 'error') {
                <p role="alert">
                  Milestone stage information for {{ t.name }} is unavailable:
                  {{ state.error.title }}
                  @if (state.error.traceId) {
                    (trace {{ state.error.traceId }})
                  }
                  <ix-button variant="secondary" (click)="stageData.retryMilestone(t.id)"
                    >Retry</ix-button
                  >
                </p>
              }
            }
          }
          @if (timelineLoading()) {
            <p role="status">Loading train timeline… Previous timeline data may be out of date.</p>
          }
          @if (timelineError(); as f) {
            <p role="alert">
              Member stage dates and milestone markers unavailable: {{ f.title }}
              @if (f.traceId) {
                (trace {{ f.traceId }})
              }
              <ix-button variant="secondary" (click)="retryTimeline()">Retry</ix-button>
            </p>
          }
          @if (timelineTruncated()) {
            <p role="alert">Some timeline data is omitted. Narrow the date range.</p>
          }
        }

        <div class="toolbar">
          @if (stageNames().length > 0) {
            <fieldset class="stages">
              <legend>Stages</legend>
              @for (name of stageNames(); track name) {
                <span [class]="'chip tone-' + toneOf(name)">
                  <app-checkbox
                    [attr.data-testid]="'stage-filter-' + name"
                    [label]="name"
                    [checked]="selected().includes(name)"
                    (checkedChange)="toggleStage(name, $event.detail)"
                  ></app-checkbox>
                </span>
              }
            </fieldset>
          }
          @if (trainId()) {
            <span class="range" data-testid="date-range">
              <app-icon name="calendar" [size]="18" />
              {{ rangeText() }}
            </span>
          }
          <span class="grow"></span>
          @if (session.canWrite() && projectId()) {
            <ix-button variant="tertiary" data-testid="start-tour" (click)="tour.set(true)"
              >Guided tour</ix-button
            >
            <ix-button variant="secondary" data-testid="new-train" (click)="openCreate()"
              >New release train</ix-button
            >
          }
          @if (session.canWrite() && trainId()) {
            <ix-button data-testid="new-release" icon="plus" (click)="newRelease()"
              >New Release</ix-button
            >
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
        }

        <app-board [entries]="panels()" storageKey="tracersaurus.board.dashboard">
          <div data-board-item="timeline">
            @if (projectId()) {
              <app-train-timeline
                [trains]="trains()"
                [schedule]="sprintSchedule()"
                [windows]="windows()"
                [milestones]="milestones()"
                [stageNames]="projectStageNames()"
                [stageMilestones]="stageMilestones()"
                (rangeChange)="loadTimeline($event)"
                [selectedId]="trainId() ?? undefined"
                (choose)="chooseTrain($event)"
                (menu)="trainRowMenu($event)"
              />
            }
          </div>
          <div data-board-item="releases">
            @if (members().length > 0) {
              <app-release-grid
                [members]="members()"
                [stageNames]="stageNames()"
                [selected]="selected()"
                [trainStart]="window().start"
                [trainEnd]="window().end"
                [schedule]="sprintSchedule()"
                [versionId]="versionId()"
                (choose)="selectVersion($event)"
                (menu)="rowMenu($event)"
              />
            }
          </div>
          <div data-board-item="details">
            @if (detail(); as d) {
              <aside
                class="card side details"
                data-testid="details"
                aria-label="Selected service version"
              >
                <div class="dhead">
                  <app-icon name="cube" [size]="22" class="accent" />
                  <p class="dlabel">Component Version Details</p>
                  <button
                    type="button"
                    class="close"
                    data-testid="details-close"
                    aria-label="Close the details"
                    (click)="selectVersion('')"
                  >
                    <app-icon name="close" [size]="18" />
                  </button>
                </div>
                <h2 class="dtitle">
                  {{ d.serviceName }} – {{ d.version }}
                  @if (d.releasedAt) {
                    <span class="pill ok" data-testid="details-released">Released</span>
                  }
                </h2>
                @if (tagList(d).length > 0) {
                  <p class="pills">
                    @for (tag of tagList(d); track tag) {
                      <span class="pill tag">{{ tag }}</span>
                    }
                  </p>
                }
                <div role="tablist" class="tabs" aria-label="Details">
                  @for (t of tabs; track t.id) {
                    <button
                      type="button"
                      role="tab"
                      [attr.data-testid]="'tab-' + t.id"
                      [attr.aria-selected]="tab() === t.id"
                      (click)="tab.set(t.id)"
                    >
                      {{ t.label }}
                    </button>
                  }
                </div>
                @if (tab() === 'overview') {
                  <h3 class="section">General Information</h3>
                  <dl>
                    <dt>Version</dt>
                    <dd>{{ d.version }}</dd>
                    <dt>Release Train</dt>
                    <dd>{{ trainName() ?? '—' }}</dd>
                    <dt>Stages</dt>
                    <dd>
                      @for (s of d.stages; track s.stageId) {
                        <span
                          class="stage"
                          data-testid="details-stage"
                          [class.soft]="s.rolledBackAt"
                          [attr.title]="note(s) ?? null"
                          >{{ s.stageName }}
                          @if (s.rolledBackAt) {
                            rolled back
                          } @else if (s.actualAt) {
                            <app-icon name="check" [size]="14" class="done" />
                          }
                        </span>
                      }
                    </dd>
                    <dt>Released On</dt>
                    <dd [attr.title]="d.releasedAt ?? null">{{ when(d.releasedAt) }}</dd>
                  </dl>
                }
                @if (sbom(); as b) {
                  <section data-testid="sbom-summary" aria-label="SBOM summary">
                    <div class="sbom-head">
                      <h3 class="section"><app-icon name="doc" [size]="18" /> SBOM Summary</h3>
                      <a
                        class="more"
                        [href]="'/projects/' + d.projectId + '/versions/' + d.id"
                        (click)="openVersion($event, d)"
                        >View full SBOM <app-icon name="arrow" [size]="14"
                      /></a>
                    </div>
                    <dl>
                      <dt>Components</dt>
                      <dd>{{ b.componentCount ?? '—' }}</dd>
                      <dt>Licenses</dt>
                      <dd data-testid="sbom-licenses">
                        {{ b.licenses.length ? b.licenses.join(', ') : '—' }}
                      </dd>
                      <dt>Status</dt>
                      <dd>{{ b.status }}</dd>
                    </dl>
                  </section>
                } @else if (tab() === 'sbom') {
                  <p class="soft" data-testid="no-sbom">This version has no SBOM yet.</p>
                }
                <a
                  class="more"
                  data-testid="details-version-link"
                  [href]="'/projects/' + d.projectId + '/versions/' + d.id"
                  (click)="openVersion($event, d)"
                  >View version{{ d.currentSbomId ? ' and SBOM' : '' }}</a
                >
              </aside>
            }
          </div>
          <div data-board-item="graph">
            @if (members().length > 0) {
              <app-dependency-graph [root]="treeRoot()" />
            }
          </div>
          <div data-board-item="tree">
            @if (members().length > 0) {
              <app-dependency-tree [root]="treeRoot()" />
            }
          </div>
          <div data-board-item="overview">
            @if (projectId()) {
              <app-train-overview
                [trainName]="trainName()"
                [progress]="progress()"
                [status]="status()"
                (viewAll)="viewAllTrains()"
                [related]="related()"
                [error]="trainsError()"
                [trainId]="trainId()"
                (choose)="chooseTrain($event)"
                (menu)="trainMenu($event)"
              />
            }
          </div>
        </app-board>
      }
    </div>
    <app-context-menu />
    <app-modal size="720" data-testid="train-dialog">
      <ix-modal-header>New release train</ix-modal-header>
      <ix-modal-content>
        @if (errors()['form']; as message) {
          <p role="alert" data-testid="error-form">{{ message }}</p>
        }
        <app-input
          data-testid="train-name"
          label="Name"
          [value]="name"
          (valueChange)="name = $event.detail"
          [invalid]="!!errors()['name']"
        ></app-input>
        @if (errors()['name']; as message) {
          <p role="alert" data-testid="error-name">{{ message }}</p>
        }
        <app-input
          data-testid="train-start"
          label="Start date"
          type="date"
          [value]="startDate"
          (valueChange)="startDate = $event.detail"
        ></app-input>
        @if (errors()['startDate']; as message) {
          <p role="alert" data-testid="error-start">{{ message }}</p>
        }
        <app-input
          data-testid="train-end"
          label="End date"
          type="date"
          [value]="endDate"
          (valueChange)="endDate = $event.detail"
        ></app-input>
        @if (errors()['endDate']; as message) {
          <p role="alert" data-testid="error-end">{{ message }}</p>
        }
        <app-textarea
          data-testid="train-description"
          label="Description"
          [value]="description"
          (valueChange)="description = $event.detail"
        ></app-textarea>
      </ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" (click)="dialog().dismissModal()">Cancel</ix-button>
        <ix-button data-testid="save-train" (click)="saveTrain()">Create train</ix-button>
      </ix-modal-footer>
    </app-modal>
  `,
  styles: `
    :host {
      display: block;
      min-height: 100%;
      padding-block-end: 2rem;
      color: var(--cs-heading);
    }
    .head h1 {
      margin: 0;
      font-size: 1.9rem;
      font-weight: 700;
      line-height: 1.2;
    }
    .sub {
      margin: 0.25rem 0 0;
      color: var(--cs-secondary);
    }
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 1rem;
      margin-block: 1.25rem;
    }
    ix-button {
      transition: box-shadow 120ms ease;
      --ix-button--background--primary: #1f6fe0;
      --ix-button--background--primary--hover: #1a5fc4;
      --ix-button--background--primary--active: #164fa5;
      --ix-button--border-color--secondary: #1f6fe0;
      --ix-button--color--secondary: #1f6fe0;
    }
    .chip.tone-0 ix-checkbox {
      --ix-checkbox--background--checked: #3f8cf0;
      --ix-checkbox--border-color--checked: #3f8cf0;
    }
    .chip.tone-1 ix-checkbox {
      --ix-checkbox--background--checked: #f7a53a;
      --ix-checkbox--border-color--checked: #f7a53a;
    }
    .chip.tone-2 ix-checkbox {
      --ix-checkbox--background--checked: #55c27e;
      --ix-checkbox--border-color--checked: #55c27e;
    }
    .chip.tone-3 ix-checkbox {
      --ix-checkbox--background--checked: #8a63d2;
      --ix-checkbox--border-color--checked: #8a63d2;
    }
    .toolbar > * {
      background: var(--cs-container);
      border-radius: 0.7rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
    }
    .toolbar > .grow {
      flex: 1;
      background: none;
      box-shadow: none;
    }
    .pick {
      display: flex;
      align-items: center;
      gap: 0.6rem;
      padding: 0.25rem 0.9rem;
      color: var(--cs-heading);
    }
    .stages {
      display: flex;
      align-items: center;
      gap: 0.9rem;
      border: 0;
      margin: 0;
      padding: 0.35rem 1rem;
    }
    .stages legend {
      float: left;
      padding: 0;
      margin-inline-end: 0.9rem;
      font-weight: 600;
    }
    .chip {
      display: inline-flex;
      align-items: center;
      background: none;
      box-shadow: none;
    }
    .chip::before {
      content: '';
      width: 0.6rem;
      height: 0.6rem;
      border-radius: 50%;
      margin-inline-end: 0.25rem;
      background: #8a63d2;
    }
    .chip.tone-0::before {
      background: #3f8cf0;
    }
    .chip.tone-1::before {
      background: #f7a53a;
    }
    .chip.tone-2::before {
      background: #55c27e;
    }
    .range {
      display: inline-flex;
      align-items: center;
      gap: 0.5rem;
      padding: 0.7rem 1rem;
    }
    .card {
      background: var(--cs-container);
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 1.25rem;
    }
    .details {
      padding: 1.1rem 1.25rem 1.25rem;
    }
    .dhead {
      display: flex;
      align-items: center;
      gap: 0.6rem;
    }
    .dlabel {
      flex: 1;
      margin: 0;
      font-weight: 600;
    }
    .accent {
      color: var(--cs-accent);
    }
    .close {
      all: unset;
      cursor: pointer;
      padding: 0.25rem;
      border-radius: 0.4rem;
      display: inline-flex;
    }
    .close:hover {
      background: var(--cs-raised);
    }
    .dtitle {
      display: flex;
      align-items: center;
      flex-wrap: wrap;
      gap: 0.75rem;
      margin: 1rem 0 0.5rem;
      font-size: 1.5rem;
      font-weight: 700;
    }
    .pill {
      display: inline-block;
      border-radius: 999px;
      padding: 0.1rem 0.75rem;
      font-size: 0.8rem;
      font-weight: 500;
    }
    .pill.ok {
      background: var(--cs-ok-bg);
      color: var(--cs-ok-text);
      border: 1px solid #8fd3a9;
    }
    .pill.tag {
      background: var(--cs-raised);
      color: var(--cs-heading);
      margin-inline-end: 0.5rem;
    }
    .pills {
      margin: 0 0 0.75rem;
    }
    .tabs {
      display: flex;
      gap: 1.5rem;
      border-bottom: 1px solid var(--cs-border);
      margin-block: 0.75rem;
    }
    .tabs button {
      all: unset;
      cursor: pointer;
      padding: 0.6rem 0.1rem;
      color: var(--cs-secondary);
      border-bottom: 3px solid transparent;
    }
    .tabs button[aria-selected='true'] {
      color: var(--cs-accent);
      font-weight: 600;
      border-bottom-color: #1f6fe0;
    }
    .tabs button:focus-visible,
    .close:focus-visible {
      outline: 2px solid #1f6fe0;
    }
    .section {
      display: flex;
      align-items: center;
      gap: 0.5rem;
      margin: 1rem 0 0.5rem;
      font-size: 1.05rem;
      font-weight: 700;
    }
    .sbom-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      margin-top: 1rem;
    }
    .more {
      color: var(--cs-accent);
      text-decoration: none;
      font-size: 0.875rem;
      display: inline-flex;
      align-items: center;
      gap: 0.25rem;
    }
    .more:hover {
      text-decoration: underline;
    }
    dl {
      display: grid;
      grid-template-columns: max-content 1fr;
      gap: 0.5rem 1.5rem;
      margin: 0 0 0.5rem;
    }
    dt {
      color: var(--cs-secondary);
    }
    dd {
      margin: 0;
    }
    .stage {
      display: inline-flex;
      align-items: center;
      gap: 0.2rem;
      margin-inline-end: 1rem;
      text-transform: capitalize;
    }
    .done {
      color: #1c9a56;
    }
    .soft {
      color: var(--cs-secondary);
    }
  `,
})
export class Dashboard implements OnInit, OnDestroy {
  protected readonly note = rolledBackNote;
  protected readonly sprints = new SprintSchedules(inject(SPRINT_API));
  private readonly refreshSprints = () => this.sprints.refresh();
  protected readonly sprintSchedule = computed(() => {
    const id = this.projectId();
    const state = id ? this.sprints.states().get(id) : undefined;
    return state?.status === 'ready' ? state.schedule : undefined;
  });
  private readonly trainsApi = inject(TRAINS_API);
  private readonly settingsApi = inject(SETTINGS_API);
  protected readonly stageData = new TrainStageData({
    stages: (project, signal) => this.settingsApi.stages(project, signal),
    milestones: (train, signal) => this.trainsApi.milestones(train, signal),
  });
  protected readonly projectStageNames = computed(() => {
    const state = this.stageData.stages();
    return state.status === 'ready' ? state.data.map((stage) => stage.name) : [];
  });
  protected readonly stageMilestones = computed(() => {
    if (this.stageData.stages().status !== 'ready') return {};
    return Object.fromEntries(
      [...this.stageData.milestones()].flatMap(([id, state]) =>
        state.status === 'ready' ? [[id, state.data]] : [],
      ),
    );
  });
  protected readonly timelineLoading = signal(false);
  protected readonly timelineError = signal<Failure | null>(null);
  protected readonly timelineTruncated = signal(false);
  private timelineRequest?: AbortController;
  private lastRange?: DateRange;
  private readonly refreshTrainStages = () => {
    this.stageData.refresh();
    this.retryTimeline();
  };
  private readonly depsApi = inject(DEPENDENCIES_API);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private sub?: Subscription;
  protected readonly tour = inject(TourState);
  protected readonly session = inject(SessionService);
  protected readonly projects = inject(ProjectsService);
  protected readonly askAUser = 'Ask a user of your tenant to create one';

  private readonly params = signal(this.route.snapshot.queryParamMap);
  protected readonly versionId = computed(() => this.params().get('version') ?? undefined);

  protected readonly projectsLoaded = signal(false);
  protected readonly trains = signal<TrainInfo[]>([]);
  /** The stage dates of the members of each listed train, for the stage spans of the train panel. */
  protected readonly windows = signal<Record<string, StageWindowLike[]>>({});
  protected readonly milestones = signal<Record<string, { name: string; plannedDate: string }[]>>(
    {},
  );
  protected readonly trainsLoaded = signal(false);
  /** A failed train list does not hide the table of a train named in the URL (REQ-DSH-024). */
  protected readonly trainsError = signal<Failure | null>(null);
  protected readonly members = signal<MemberInfo[]>([]);
  protected readonly membersLoaded = signal(false);
  protected readonly failure = signal<Failure | null>(null);
  protected readonly detail = signal<VersionInfo | undefined>(undefined);
  protected readonly errors = signal<Record<string, string>>({});
  protected readonly tabs = [
    { id: 'overview', label: 'Overview' },
    { id: 'sbom', label: 'SBOM' },
  ] as const;
  protected readonly tab = signal<'overview' | 'sbom'>('overview');
  /** The current SBOM of the selected version, when it has one (REQ-DSH-028). */
  protected readonly sbom = signal<SbomInfo | undefined>(undefined);
  private readonly contextMenu = viewChild.required(ContextMenu);

  protected name = '';
  protected startDate = '';
  protected endDate = '';
  protected description = '';

  /** The boxes of the page with something to show, in their default places (REQ-NAV-004). */
  protected readonly panels = computed<BoardEntry[]>(() => {
    const project = !!this.projectId();
    const members = this.members().length > 0;
    const detail = !!this.detail();
    // As tall as the services need, within limits; a selected version needs room for its facts.
    const rows = detail ? 5 : Math.min(6, Math.max(3, Math.ceil((this.members().length + 4) / 2)));
    const trains = !!this.trainsError() || this.trains().length > 0;
    const box = (id: string, title: string, columnSpan: number, rowSpan: number) => ({
      id,
      title,
      columnSpan,
      rowSpan,
      plain: true,
    });
    return [
      ...(project ? [box('timeline', 'Release trains', 4, 5)] : []),
      ...(members ? [box('releases', 'Releases', detail ? 3 : 4, rows)] : []),
      ...(members && detail ? [box('details', 'Selected service version', 1, rows)] : []),
      ...(members ? [box('graph', 'Dependency graph', 3, 5)] : []),
      ...(project && (members || trains) ? [box('overview', 'Release train overview', 1, 6)] : []),
      ...(members ? [box('tree', 'Dependencies', 3, 3)] : []),
    ];
  });

  protected readonly projectId = computed(() =>
    pickId(this.projects.projects(), this.params().get('project') ?? undefined),
  );
  /** The train in the URL, even when the list does not show it: the API answers 404 then (REQ-DSH-008). */
  protected readonly trainId = computed(() =>
    pickId(this.trains(), this.params().get('train') ?? this.remembered()),
  );
  /** The train this browser last showed in the project, when the list still has it. */
  private readonly remembered = computed(() => {
    const project = this.projectId();
    const id = project ? readRemembered(project) : undefined;
    return this.trains().some((t) => t.id === id) ? id : undefined;
  });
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
  protected readonly status = computed(() =>
    this.trainId()
      ? trainStatus(this.progress(), new Date().toISOString().slice(0, 10))
      : undefined,
  );
  protected readonly related = computed(() => relatedTrains(this.trains(), this.trainId()));
  protected readonly treeRoot = computed(() => {
    const d = this.detail();
    return d ? { id: d.id, label: `${d.serviceName} ${d.version}` } : undefined;
  });

  private loadedProject: string | undefined;
  private loadedTrain: string | undefined;
  private loadedVersion: string | undefined;
  private trainListGeneration = 0;

  async ngOnInit(): Promise<void> {
    window.addEventListener('focus', this.refreshSprints);
    window.addEventListener('focus', this.refreshTrainStages);
    window.addEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    await this.projects.ensure();
    this.projectsLoaded.set(true);
    // Plain subscription instead of `effect`: effects would pull the effect machinery into the first bundle.
    this.sub = this.route.queryParamMap.subscribe((params) => {
      this.params.set(params);
      void this.refresh();
    });
  }

  ngOnDestroy(): void {
    window.removeEventListener('focus', this.refreshSprints);
    window.removeEventListener('focus', this.refreshTrainStages);
    window.removeEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    this.sprints.destroy();
    this.stageData.destroy();
    this.timelineRequest?.abort();
    this.sub?.unsubscribe();
  }

  protected dialog(): Modal {
    return this.host.nativeElement.querySelector('app-modal') as unknown as Modal;
  }

  protected toneOf(stage: string): number {
    return Math.max(0, this.stageNames().indexOf(stage)) % 4;
  }

  /** "Dec 2026 – Jan 2027": the months the train's window touches. */
  protected rangeText(): string {
    const { start, end } = this.window();
    const month = (iso: string) =>
      new Date(`${iso.slice(0, 10)}T00:00:00Z`).toLocaleDateString('en-US', {
        month: 'short',
        year: 'numeric',
        timeZone: 'UTC',
      });
    return `${month(start)} – ${month(end)}`;
  }

  protected tagList(version: VersionInfo): string[] {
    return Object.entries(version.tags ?? {}).map(([k, v]) => (v ? `${k}: ${v}` : k));
  }

  protected when(timestamp: string | undefined): string {
    return timestamp ? formatDateTime(timestamp) : '—';
  }

  protected chooseTrain(value: string | string[]): void {
    const id = Array.isArray(value) ? value[0] : value;
    if (id && id !== this.trainId()) void this.go({ train: id, version: null });
    this.remember(id);
  }

  protected toggleStage(name: string, on: boolean): void {
    const current = this.selected();
    const next = this.stageNames().filter((s) => (s === name ? on : current.includes(s)));
    if (next.length === 0) return; // at least one stage stays on screen
    void this.go({ stages: stagesParam(next, this.stageNames()) ?? null });
  }

  protected selectVersion(id: string): void {
    void this.go({ version: id || null });
  }

  protected viewAllTrains(): void {
    const project = this.projectId();
    if (project) void this.router.navigate(['/projects', project, 'trains']);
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
    this.sprints.sync(project ? [project] : []);
    if (project && project !== this.loadedProject) {
      const switched = this.loadedProject !== undefined;
      this.loadedProject = project;
      this.stageData.sync(project, []);
      this.trains.set([]);
      this.members.set([]);
      this.detail.set(undefined);
      this.failure.set(null);
      this.loadedTrain = undefined;
      this.loadedVersion = undefined;
      // Switching projects keeps the timeline component, so drop the old
      // project's data and ask for its range again. On the first load the
      // component asks itself, and its answer may already be here.
      if (switched) {
        this.windows.set({});
        this.milestones.set({});
        this.timelineError.set(null);
        this.timelineTruncated.set(false);
        this.retryTimeline();
      }
      await this.loadTrains(project);
      if (project !== this.projectId()) return;
      this.stageData.sync(
        project,
        this.trains().map((train) => train.id),
      );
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
    const generation = ++this.trainListGeneration;
    this.trainsLoaded.set(false);
    try {
      const page = await this.trainsApi.trains(project, { includeArchived: false });
      if (project !== this.projectId() || generation !== this.trainListGeneration) return;
      this.trains.set(page.items);
      this.stageData.sync(
        project,
        page.items.map((train) => train.id),
      );
      this.trainsError.set(null);
    } catch (error) {
      if (project !== this.projectId() || generation !== this.trainListGeneration) return;
      this.trains.set([]);
      this.stageData.sync(project, []);
      this.trainsError.set(failureOf(error));
    } finally {
      if (project === this.projectId() && generation === this.trainListGeneration)
        this.trainsLoaded.set(true);
    }
  }

  /**
   * The stage windows and milestones of the trains in the panel's range, in one
   * call. A failure keeps the plain bars: the panel still lists every train.
   */
  protected async loadTimeline(range: DateRange): Promise<void> {
    this.lastRange = range;
    const project = this.projectId();
    if (!project) return;
    this.timelineRequest?.abort();
    const controller = new AbortController();
    this.timelineRequest = controller;
    this.timelineLoading.set(true);
    this.timelineError.set(null);
    try {
      const timeline = await this.trainsApi.timeline(
        project,
        range.from,
        range.to,
        controller.signal,
      );
      if (controller.signal.aborted || this.projectId() !== project) return;
      this.windows.set(Object.fromEntries(timeline.items.map((i) => [i.train.id, i.stageWindows])));
      this.milestones.set(
        Object.fromEntries(timeline.items.map((i) => [i.train.id, i.milestones])),
      );
      this.timelineTruncated.set(timeline.truncated);
    } catch (error) {
      if (controller.signal.aborted || this.projectId() !== project) return;
      this.windows.set({});
      this.milestones.set({});
      this.timelineTruncated.set(false);
      this.timelineError.set(failureOf(error));
    } finally {
      if (!controller.signal.aborted && this.projectId() === project)
        this.timelineLoading.set(false);
    }
  }

  protected retryTimeline(): void {
    if (this.lastRange) void this.loadTimeline(this.lastRange);
  }

  /** Keeps the shown train for the project, so the next visit starts with it. */
  private remember(train: string | undefined): void {
    const project = this.projectId();
    if (!project || !train || !this.trains().some((t) => t.id === train)) return;
    try {
      localStorage.setItem(TRAIN_KEY + project, train);
    } catch {
      // storage unavailable: nothing is remembered
    }
  }

  private async loadMembers(train: string): Promise<void> {
    const project = this.projectId();
    this.remember(train);
    this.membersLoaded.set(false);
    try {
      const members = await this.trainsApi.members(train);
      if (project !== this.projectId() || train !== this.trainId()) return;
      this.members.set(members);
      this.failure.set(null);
    } catch (error) {
      if (project !== this.projectId() || train !== this.trainId()) return;
      this.members.set([]);
      this.failure.set(failureOf(error));
    } finally {
      if (project === this.projectId() && train === this.trainId()) this.membersLoaded.set(true);
    }
  }

  /** The selected version: a member, or a dependency that is fetched. */
  private async loadDetail(version: string | undefined): Promise<void> {
    const project = this.projectId();
    this.sbom.set(undefined);
    if (!version) {
      this.detail.set(undefined);
      return;
    }
    const member = this.members().find((m) => m.id === version);
    const found = member ?? (await this.depsApi.version(version).catch(() => undefined));
    if (project !== this.projectId() || version !== this.versionId()) return;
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
        'a, button, input, textarea, select, table, canvas, ix-select, ix-checkbox, ix-input, ix-textarea, ix-modal, app-dependency-graph, app-dependency-tree, app-train-overview, app-train-timeline, aside',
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

  /** A train row of the train panel: the same menu as a related release (REQ-DSH-031). */
  protected trainRowMenu(event: { event: MouseEvent; id: string }): void {
    event.event.preventDefault();
    this.trainMenu({ trainId: event.id, x: event.event.clientX, y: event.event.clientY });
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

/** Where the browser keeps the last shown train, per project. */
const TRAIN_KEY = 'tracersaurus.dashboard.train.';

function readRemembered(project: string): string | undefined {
  try {
    return localStorage.getItem(TRAIN_KEY + project) ?? undefined;
  } catch {
    return undefined;
  }
}

function failureOf(error: unknown): Failure {
  if (error instanceof ApiError) return { title: error.title, traceId: error.traceId };
  return { title: 'The dashboard could not be loaded.' };
}
