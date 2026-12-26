import { AppCheckbox, AppInput, AppSelect } from '../../shared/fields';
import {
  afterNextRender,
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnDestroy,
  OnInit,
  computed,
  effect,
  inject,
  signal,
  untracked,
  viewChild,
} from '@angular/core';
import { NgTemplateOutlet } from '@angular/common';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import {
  SCHEDULE_API,
  ScheduleEntryInfo,
  provideScheduleApi,
  type CalendarTrain,
  type TimelineResult,
} from '../../api/schedule-api';
import { ErrorState } from '../../states/error-state';
import { Icon } from '../dashboard/icon';
import { rolledBackNote, statusLabel } from '../versions/versions.logic';
import { ContextMenu } from '../dashboard/context-menu';
import { SessionService } from '../../auth/session.service';
import { CalendarEditor, type CalendarTarget } from './calendar-editor';
import { menuFor } from './calendar-menu.logic';
import { TrainPanel } from './train-panel';
import { SPRINT_API, provideSprintApi } from '../../api/sprints-api';
import { SprintSchedules } from '../../api/sprint-schedules';
import { SprintStatus } from '../../shared/sprint-status';
import { sprintAt } from '../../shared/sprints';
import { formatDate } from '../../shared/dates';
import { AppModal } from '../../shared/modal';
import { ProjectsService } from '../../shell/projects.service';
import {
  dayTree,
  isoWeek,
  layoutOf,
  rowLimits,
  weekLanes,
  weekSprints,
} from './calendar-weeks.logic';
import {
  csvOf,
  filterEntries,
  monthOptions,
  stageOrder,
  trainPhase,
  trainsByVersion,
} from './release-view.logic';
import {
  CalendarParams,
  View,
  cellsFor,
  DayMilestone,
  groupByDay,
  milestonesByDay,
  paramsFor,
  rangeFor,
  readParams,
  shift,
  tableQuery,
  titleOf,
  todayOf,
} from './calendar.logic';

/** Rows of bars above the days of a week; the week view has room for more. */
const MAX_ROWS = { month: { sprints: 2, lanes: 2 }, week: { sprints: 4, lanes: 6 } };
/** Projects whose sprints are read. */
const MAX_SPRINT_PROJECTS = 20;
/** Space kept free below the grid. */
const BOTTOM = 40;
/** Trains whose members are read for the labels and the train filter. */
const MAX_MEMBER_TRAINS = 30;
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const FILTERS = ['q', 'state', 'late', 'includeArchived', 'train', 'stages', 'panel'];
/** Filters that only change what is drawn: no new request for them. */
const LOCAL = ['stages', 'panel'];
/** Pages read for one range (200 entries each) before the view says it is cut. */
const MAX_PAGES = 5;

/**
 * The release calendar (T5.2, REQ-SCH-005, ADR 0019): the schedule as weeks, each with its
 * sprints and release trains above the days. Plain table markup with theme tokens, no calendar
 * library. The grid takes the height the window has left, so the page does not scroll.
 * The view, the day and the filters live in the URL. The table view (T5.3) is
 * the text alternative and gets the same range and filters.
 */
@Component({
  selector: 'app-schedule-calendar',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideScheduleApi(), provideSprintApi()],
  imports: [
    NgTemplateOutlet,
    AppCheckbox,
    AppInput,
    AppModal,
    AppSelect,
    CalendarEditor,
    ContextMenu,
    ErrorState,
    Icon,
    SprintStatus,
    TrainPanel,
  ],
  template: `
    <header class="head">
      <h1 class="ix-text-h1" data-testid="page-title">Release calendar</h1>
      <div class="nav" role="group" aria-label="Choose the period">
        <ix-button
          variant="secondary"
          data-testid="calendar-previous"
          aria-label="Previous period"
          (click)="move(-1)"
          ><app-icon name="back"
        /></ix-button>
        <h2 class="title" data-testid="calendar-title" aria-live="polite">{{ title() }}</h2>
        <ix-button
          variant="secondary"
          data-testid="calendar-next"
          aria-label="Next period"
          (click)="move(1)"
          ><app-icon name="arrow"
        /></ix-button>
        <ix-button variant="secondary" data-testid="calendar-today" (click)="goToday()"
          >Today</ix-button
        >
      </div>
      <div class="nav" role="group" aria-label="View">
        <ix-button
          [variant]="params().view === 'month' ? 'primary' : 'secondary'"
          data-testid="view-month"
          [attr.aria-pressed]="params().view === 'month'"
          (click)="setView('month')"
          >Month</ix-button
        >
        <ix-button
          [variant]="params().view === 'week' ? 'primary' : 'secondary'"
          data-testid="view-week"
          [attr.aria-pressed]="params().view === 'week'"
          (click)="setView('week')"
          >Week</ix-button
        >
      </div>
    </header>

    <form
      class="bar"
      role="search"
      aria-label="Filter the calendar"
      (submit)="$event.preventDefault()"
    >
      <app-input
        class="search"
        data-testid="calendar-filter-q"
        aria-label="Search"
        placeholder="Search service, project, version or stage"
        [value]="filter('q')"
        (valueChange)="search($event.detail)"
      ></app-input>
      <details class="filters" data-testid="calendar-filters">
        <summary>
          Filters
          @if (active() > 0) {
            <span class="count" data-testid="calendar-filter-count">{{ active() }}</span>
          }
        </summary>
        <div class="filter-panel">
          <app-select
            data-testid="calendar-filter-month"
            label="Time range"
            [value]="params().date.slice(0, 7)"
            (valueChange)="pickMonth($event.detail)"
          >
            @for (m of months(); track m.value) {
              <ix-select-item [label]="m.label" [value]="m.value" />
            }
          </app-select>
          <app-select
            data-testid="calendar-filter-train"
            label="Release train"
            [value]="filter('train') || 'any'"
            (valueChange)="pick('train', $event.detail)"
          >
            <ix-select-item label="All" value="any" />
            @for (t of allTrains(); track t.id) {
              <ix-select-item [label]="t.name" [value]="t.id" />
            }
          </app-select>
          <app-select
            data-testid="calendar-filter-stages"
            label="Stage"
            mode="multiple"
            i18nPlaceholder="All stages"
            [value]="chosenStages()"
            (valueChange)="pickStages($event.detail)"
          >
            @for (name of stageNames(); track name) {
              <ix-select-item [label]="name" [value]="name" />
            }
          </app-select>
          <app-select
            data-testid="calendar-filter-state"
            label="State"
            [value]="filter('state') || 'any'"
            (valueChange)="pick('state', $event.detail)"
          >
            <ix-select-item label="Any" value="any" />
            <ix-select-item label="Not planned" value="notPlanned" />
            <ix-select-item label="Planned" value="planned" />
            <ix-select-item label="Released" value="released" />
            <ix-select-item label="Skipped" value="skipped" />
          </app-select>
          <app-select
            data-testid="calendar-filter-late"
            label="Late"
            [value]="filter('late') || 'any'"
            (valueChange)="pick('late', $event.detail)"
          >
            <ix-select-item label="Any" value="any" />
            <ix-select-item label="Late only" value="true" />
            <ix-select-item label="Not late" value="false" />
          </app-select>
          <app-checkbox
            data-testid="calendar-filter-archived"
            label="Include withdrawn versions"
            [checked]="filter('includeArchived') === 'true'"
            (checkedChange)="pick('includeArchived', $event.detail ? 'true' : 'any')"
          ></app-checkbox>
        </div>
      </details>
      <ul class="legend" aria-label="Legend">
        @for (name of legend(); track name) {
          <li><span [class]="'swatch tone-' + tone(name)" aria-hidden="true"></span>{{ name }}</li>
        }
        <li><span aria-hidden="true">✓</span> released</li>
        <li><span aria-hidden="true">○</span> planned</li>
        <li><span class="late-mark" aria-hidden="true">!</span> late</li>
        <li><span aria-hidden="true">◆</span> milestone</li>
        @if (session.canWrite()) {
          <li data-testid="edit-hint">Right-click to edit</li>
        }
      </ul>
      <a
        data-testid="calendar-table-link"
        class="link"
        [href]="tableHref()"
        (click)="toTable($event)"
        >Show as table</a
      >
      <ix-button
        variant="secondary"
        data-testid="calendar-export"
        [disabled]="loading() || !!error()"
        (click)="exportCsv()"
        >Export</ix-button
      >
    </form>

    <app-sprint-status [states]="failedSprints()" (retry)="sprints.retry($event)" />
    @if (cut()) {
      <p role="status" class="soft" data-testid="calendar-cut">
        Not all entries are shown. Narrow the filters or use the table.
      </p>
    }
    @if (milestonesError(); as m) {
      <p role="alert" class="soft" data-testid="calendar-milestones-error">
        Release trains and milestones could not be loaded: {{ m.title
        }}{{ m.traceId ? ' (trace ' + m.traceId + ')' : '' }}
      </p>
    }
    @if (membersError(); as m) {
      <p role="alert" class="soft" data-testid="calendar-members-error">
        Release train members could not be loaded: {{ m.title
        }}{{ m.traceId ? ' (trace ' + m.traceId + ')' : '' }}
      </p>
    }

    <div #area class="layout" [class.with-panel]="panelId()" [style.--area]="height() + 'px'">
      @if (error(); as e) {
        <app-error-state [title]="e.title" [traceId]="e.traceId" />
      } @else {
        <div class="frame">
          <table class="grid" data-testid="calendar-grid" [attr.aria-busy]="loading()">
            <caption class="visually-hidden">
              {{
                title()
              }}
              : release trains, sprints and stage dates, one row group per week
            </caption>
            <thead>
              <tr [style.height.px]="layout().head">
                <th scope="col" class="week">CW</th>
                @for (name of weekdays; track name) {
                  <th scope="col">{{ name }}</th>
                }
              </tr>
            </thead>
            @for (w of weeks(); track w.from) {
              <tbody data-testid="calendar-week" [attr.data-week]="w.number">
                @for (row of w.sprints; track $index; let first = $first) {
                  <tr class="band-row" [style.height.px]="layout().sprint">
                    @if (first) {
                      <th
                        scope="rowgroup"
                        class="week"
                        [attr.rowspan]="w.sprints.length + w.lanes.length + 1"
                      >
                        <ng-container
                          [ngTemplateOutlet]="weekHead"
                          [ngTemplateOutletContext]="{ $implicit: w }"
                        />
                      </th>
                    }
                    @for (band of row.bands; track $index) {
                      <td
                        class="sprint"
                        [attr.colspan]="band.days"
                        [attr.data-testid]="band.number === undefined ? null : 'calendar-sprint'"
                        [style.background-color]="
                          band.tone === undefined ? null : 'var(--cs-sprint-' + band.tone + ')'
                        "
                        [title]="
                          band.number === undefined
                            ? ''
                            : 'Sprint ' + band.number + ' · ' + row.projects.join(', ')
                        "
                      >
                        @if (band.number !== undefined) {
                          Sprint {{ band.number }}
                          @if (w.sprints.length > 1) {
                            · {{ row.projects.join(', ') }}
                          }
                        }
                      </td>
                    }
                  </tr>
                }
                @for (lane of w.lanes; track $index; let first = $first; let last = $last) {
                  <tr class="band-row" [style.height.px]="layout().lane">
                    @if (first && w.sprints.length === 0) {
                      <th scope="rowgroup" class="week" [attr.rowspan]="w.lanes.length + 1">
                        <ng-container
                          [ngTemplateOutlet]="weekHead"
                          [ngTemplateOutletContext]="{ $implicit: w }"
                        />
                      </th>
                    }
                    @for (s of lane; track $index) {
                      <td class="lane" [attr.colspan]="s.days">
                        @if (s.train; as t) {
                          <button
                            type="button"
                            class="train"
                            data-testid="train-bar"
                            [class.starts]="s.starts"
                            [class.ends]="s.ends"
                            [class.selected]="selected() === 'train:' + t.id"
                            [attr.aria-pressed]="t.id === panelId()"
                            [title]="trainTitle(t)"
                            (focus)="selected.set('train:' + t.id)"
                            (click)="openPanel(t.id)"
                            (contextmenu)="menu($event, { kind: 'train', train: t })"
                          >
                            {{ t.name }}
                          </button>
                        }
                      </td>
                    }
                  </tr>
                }
                <tr [style.height.px]="layout().day">
                  @if (w.sprints.length === 0 && w.lanes.length === 0) {
                    <th scope="rowgroup" class="week">
                      <ng-container
                        [ngTemplateOutlet]="weekHead"
                        [ngTemplateOutletContext]="{ $implicit: w }"
                      />
                    </th>
                  }
                  @for (c of w.cells; track c.iso) {
                    <td
                      class="day"
                      data-testid="calendar-cell"
                      [attr.data-date]="c.iso"
                      [attr.data-today]="c.today"
                      [attr.data-in-month]="c.inMonth"
                      [class.today]="c.today"
                      [class.outside]="!c.inMonth"
                      [class.busy]="total(c.iso) > 0"
                    >
                      <div class="cell" [style.height.px]="layout().day - 1">
                        @if (total(c.iso) > 0 || session.canWrite()) {
                          <!-- The button covers the whole day, below its entries. -->
                          <button
                            type="button"
                            class="date"
                            data-testid="cell-open"
                            [class.selected]="selected() === 'day:' + c.iso"
                            [attr.aria-haspopup]="total(c.iso) > 0 ? 'dialog' : 'menu'"
                            (focus)="selected.set('day:' + c.iso)"
                            (click)="
                              total(c.iso) > 0 ? openDay(c.iso) : menu($event, dayTarget(c.iso))
                            "
                            (contextmenu)="menu($event, dayTarget(c.iso))"
                          >
                            <span class="number" aria-hidden="true">{{ c.day }}</span><span
                              class="visually-hidden"
                              >{{ longDate(c.iso) }}, {{ total(c.iso) }} entries</span
                            >
                            @if (hidden(c.iso) > 0) {
                              <span class="more" data-testid="cell-more"
                                >+{{ hidden(c.iso)
                                }}<span class="visually-hidden"> more</span></span
                              >
                            }
                          </button>
                        } @else {
                          <span class="date"
                            ><span class="number" aria-hidden="true">{{ c.day }}</span
                            ><span class="visually-hidden">{{ longDate(c.iso) }}</span></span
                          >
                        }
                        <div class="chips">
                          @for (m of shownMilestones(c.iso); track m.id) {
                            <button
                              type="button"
                              class="chip milestone"
                              data-testid="calendar-milestone"
                              [attr.data-state]="m.state"
                              [class.late]="m.late"
                              [class.selected]="selected() === 'milestone:' + m.id"
                              (focus)="selected.set('milestone:' + m.id)"
                              (click)="openDay(c.iso)"
                              (contextmenu)="menu($event, { kind: 'milestone', milestone: m })"
                            >
                              <span class="mark" aria-hidden="true">{{ m.late ? '!' : '◆' }}</span>
                              <span class="text">{{ m.name }}</span>
                              <span class="visually-hidden"
                                >, milestone of {{ m.trainName }},
                                {{ m.state === 'reached' ? 'Reached' : 'Open' }}
                                {{ m.late ? ', Late' : '' }}
                              </span>
                            </button>
                          }
                          @for (e of shown(c.iso); track e.serviceVersionId + e.stageId) {
                            <button
                              type="button"
                              [class]="'chip tone-' + tone(e.stageName)"
                              data-testid="calendar-entry"
                              [attr.data-kind]="e.state === 'released' ? 'released' : 'planned'"
                              [class.rolled-back]="e.rolledBackAt"
                              [attr.title]="note(e) ?? null"
                              [class.late]="e.late"
                              [class.selected]="selected() === entryKey(e)"
                              (focus)="selected.set(entryKey(e))"
                              (click)="openDay(c.iso)"
                              (contextmenu)="menu($event, entryTarget(e))"
                            >
                              <span class="mark" aria-hidden="true">{{ mark(e) }}</span>
                              <span class="text">{{ e.serviceName }}</span><span class="version"
                                >&nbsp;{{ e.version }}</span
                              >
                              @if (e.rolledBackAt) {
                                <span aria-hidden="true">&nbsp;· rolled back</span>
                              }
                              <span class="visually-hidden"
                                >, {{ e.stageName }}, {{ label(e) }}
                                {{ e.late ? ', Late' : '' }}
                                {{
                                  trainLabel(e.serviceVersionId)
                                    ? ', ' + trainLabel(e.serviceVersionId)
                                    : ''
                                }}
                              </span>
                            </button>
                          }
                        </div>
                      </div>
                    </td>
                  }
                </tr>
              </tbody>
            }
          </table>
        </div>
      }
      @if (panelId(); as id) {
        <app-train-panel
          class="panel"
          [trainId]="id"
          [today]="today"
          [revision]="revision()"
          (closed)="closePanel()"
        />
      }
    </div>

    <ng-template #weekHead let-w>
      <span class="visually-hidden">Calendar week </span>{{ w.number }}
      @if (w.hidden > 0) {
        <span
          class="more"
          data-testid="week-more-trains"
          [title]="w.hidden + ' more release trains'"
          >+{{ w.hidden }}<span class="visually-hidden"> more release trains</span></span
        >
      }
    </ng-template>

    <app-context-menu />
    <app-calendar-editor [known]="allTrains()" (changed)="refresh()" />

    <app-modal #dayDialog data-testid="day-dialog">
      <ix-modal-header>{{ longDate(day()) }}</ix-modal-header>
      <ix-modal-content>
        @if (daySprints().length > 0) {
          <p class="soft" data-testid="day-sprints">{{ daySprints().join(' · ') }}</p>
        }
        @if (milestonesOn(day()).length > 0) {
          <h3>Milestones</h3>
          <ul class="plain">
            @for (m of milestonesOn(day()); track m.id) {
              <li>
                <span aria-hidden="true">◆ </span
                ><a
                  data-testid="day-milestone"
                  [href]="'/projects/' + m.projectId + '/trains/' + m.trainId"
                  (click)="leave($event, ['/projects', m.projectId, 'trains', m.trainId])"
                  (contextmenu)="menu($event, { kind: 'milestone', milestone: m })"
                  >{{ m.name }}</a
                >
                <span class="soft">
                  {{ m.trainName }} · {{ m.state === 'reached' ? 'Reached' : 'Open' }}</span
                >
                @if (m.late) {
                  <strong class="flag"> Late</strong>
                }
              </li>
            }
          </ul>
        }
        @for (p of tree(); track p.id) {
          <details open class="tree" data-testid="day-project">
            <summary>
              <app-icon name="doc" /> {{ p.name }}
              <span class="soft">Project</span>
            </summary>
            <ul>
              @for (s of p.services; track s.id) {
                <li data-testid="day-service">
                  <span class="service"><app-icon name="cube" /> {{ s.name }}</span>
                  <ul>
                    @for (v of s.versions; track v.id) {
                      <li>
                        <a
                          data-testid="day-version"
                          [href]="'/projects/' + p.id + '/versions/' + v.id"
                          (click)="leave($event, ['/projects', p.id, 'versions', v.id])"
                          >{{ v.version }}</a
                        >
                        @for (e of v.stages; track e.stageId) {
                          <button
                            type="button"
                            [class]="'pill tone-' + tone(e.stageName)"
                            data-testid="day-stage"
                            [class.rolled-back]="e.rolledBackAt"
                            [attr.title]="note(e) ?? null"
                            aria-haspopup="menu"
                            (click)="menu($event, entryTarget(e))"
                            (contextmenu)="menu($event, entryTarget(e))"
                          >
                            <span aria-hidden="true">{{ mark(e) }}</span> {{ e.stageName }} ·
                            {{ label(e) }}{{ e.late ? ' · Late' : '' }}
                            <span aria-hidden="true">▾</span>
                          </button>
                        }
                        @if (trainLabel(v.id); as name) {
                          <span class="soft"><app-icon name="train" /> {{ name }}</span>
                        }
                      </li>
                    }
                  </ul>
                </li>
              }
            </ul>
          </details>
        }
      </ix-modal-content>
    </app-modal>
  `,
  styles: `
    :host {
      display: block;
    }
    .head,
    .bar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 0.5rem 1rem;
      margin-block-end: 0.5rem;
    }
    .head h1 {
      flex: 1;
      margin: 0;
    }
    .nav {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 0.25rem;
    }
    .title {
      min-width: 9.5rem;
      margin: 0;
      font-size: 1rem;
      font-weight: 700;
      text-align: center;
    }
    .search {
      width: min(19rem, 100%);
    }
    .filters {
      position: relative;
    }
    .filters summary {
      padding: 0.25rem 0.75rem;
      border: 1px solid var(--cs-input-border);
      border-radius: 8px;
      font-weight: 600;
      cursor: pointer;
    }
    .count {
      display: inline-block;
      min-width: 1.25rem;
      border-radius: 10px;
      background: var(--cs-accent);
      color: var(--cs-on-accent);
      font-size: 0.75rem;
      line-height: 1.25rem;
      text-align: center;
    }
    .filter-panel {
      position: absolute;
      z-index: 10;
      display: grid;
      gap: 0.5rem;
      width: 16rem;
      margin-block-start: 0.25rem;
      padding: 1rem;
      border: 1px solid var(--cs-border);
      border-radius: 12px;
      background: var(--cs-container);
      box-shadow: 0 8px 24px rgb(0 7 22 / 0.2);
    }
    .legend {
      display: flex;
      flex: 1;
      flex-wrap: wrap;
      gap: 0 0.75rem;
      margin: 0;
      padding: 0;
      color: var(--cs-secondary);
      font-size: 0.75rem;
      list-style: none;
    }
    .swatch {
      display: inline-block;
      width: 0.625rem;
      height: 0.625rem;
      margin-inline-end: 0.25rem;
      border-radius: 3px;
      background: var(--tone-bar);
    }
    .late-mark,
    .flag {
      color: var(--cs-err-text);
      font-weight: 700;
    }
    .layout {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: 0.75rem;
      align-items: start;
    }
    .layout.with-panel {
      grid-template-columns: minmax(0, 1fr) 19rem;
    }
    .panel {
      display: block;
      max-height: var(--area);
      overflow-y: auto;
    }
    @media (max-width: 64rem) {
      .layout.with-panel {
        grid-template-columns: minmax(0, 1fr);
      }
      .panel {
        order: -1;
        max-height: none;
      }
    }
    .frame {
      border: 1px solid var(--cs-border);
      border-radius: 12px;
      background: var(--cs-container);
      overflow: hidden;
    }
    .grid {
      width: 100%;
      table-layout: fixed;
      border-spacing: 0;
      border-collapse: separate;
    }
    th,
    td {
      box-sizing: border-box;
      padding: 0;
      overflow: hidden;
    }
    thead th {
      background: var(--cs-raised);
      font-size: 0.75rem;
      font-weight: 600;
      text-align: center;
    }
    th.week {
      width: 2.5rem;
      background: var(--cs-raised);
      color: var(--cs-secondary);
      font-size: 0.75rem;
      text-align: center;
    }
    /* One line above each week and one before each day. */
    tbody tr:first-child > * {
      border-block-start: 1px solid var(--cs-border);
    }
    .day {
      border-inline-start: 1px solid var(--cs-border-soft);
      vertical-align: top;
    }
    .sprint {
      color: #0f141a;
      font-size: 0.6875rem;
      font-weight: 700;
      line-height: 1;
      text-align: center;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .train {
      display: block;
      box-sizing: border-box;
      width: 100%;
      height: 22px;
      padding: 0 0.5rem;
      overflow: hidden;
      border: 0;
      background: var(--cs-accent);
      color: var(--cs-on-accent);
      font: inherit;
      font-size: 0.75rem;
      font-weight: 600;
      line-height: 22px;
      text-align: start;
      text-overflow: ellipsis;
      white-space: nowrap;
      cursor: pointer;
    }
    .train.starts {
      border-start-start-radius: 9px;
      border-end-start-radius: 9px;
    }
    .train.ends {
      border-start-end-radius: 9px;
      border-end-end-radius: 9px;
    }
    .train:hover,
    .train[aria-pressed='true'] {
      text-decoration: underline;
    }
    .cell {
      display: flex;
      box-sizing: border-box;
      gap: 0.25rem;
      width: 100%;
      padding: 2px;
      overflow: hidden;
      border: 0;
      background: transparent;
      color: inherit;
      font: inherit;
      text-align: start;
    }
    .day {
      position: relative;
    }
    .busy {
      background: var(--cs-selected);
    }
    button.date {
      padding: 0;
      border: 0;
      background: transparent;
      color: inherit;
      font-family: inherit;
      cursor: pointer;
    }
    button.date::after {
      position: absolute;
      inset: 0;
      content: '';
    }
    button.date:hover::after {
      box-shadow: inset 0 0 0 1px var(--cs-accent);
    }
    button.date:focus-visible {
      outline: none;
    }
    button.date.selected::after,
    .chip.selected,
    .train.selected {
      outline: 2px solid var(--cs-accent-hover);
      outline-offset: -2px;
    }
    .train.selected {
      outline-color: var(--cs-heading);
    }
    .date {
      display: flex;
      flex: none;
      flex-direction: column;
      width: 1.375rem;
      font-size: 0.75rem;
      font-weight: 600;
      line-height: 18px;
      text-align: center;
    }
    .outside .date {
      color: var(--cs-secondary);
      font-weight: 400;
    }
    .today .number {
      border-radius: 9px;
      background: var(--cs-accent);
      color: var(--cs-on-accent);
    }
    .week .more {
      display: block;
    }
    .more {
      color: var(--cs-accent);
    }
    .chips {
      display: flex;
      flex: 1;
      flex-direction: column;
      gap: 1px;
      min-width: 0;
    }
    .chip {
      position: relative;
      display: flex;
      flex: none;
      box-sizing: border-box;
      height: 23px;
      padding: 0;
      padding-inline-end: 0.25rem;
      overflow: hidden;
      border: 0;
      border-inline-start: 3px solid var(--tone-bar);
      border-radius: 4px;
      background: var(--tone-bg);
      color: var(--tone-text);
      font: inherit;
      font-size: 0.75rem;
      line-height: 23px;
      text-align: start;
      white-space: nowrap;
      cursor: pointer;
    }
    .chip .text {
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    /* A long service name is cut, never its version. */
    .chip .version {
      flex: none;
      max-width: 70%;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    .mark {
      flex: none;
      width: 0.875rem;
      text-align: center;
    }
    .chip.late .mark {
      background: var(--cs-err-text);
      color: var(--cs-container);
      font-weight: 700;
    }
    .chip.late {
      border-inline-start-color: var(--cs-err-text);
    }
    .milestone {
      --tone-bar: var(--cs-heading);
      --tone-bg: transparent;
      --tone-text: var(--cs-heading);
      font-weight: 600;
    }
    .tree {
      margin-block-start: 0.75rem;
    }
    .tree summary {
      font-weight: 700;
      cursor: pointer;
    }
    .tree ul {
      margin: 0;
      padding-inline-start: 1.25rem;
      border-inline-start: 1px solid var(--cs-border);
      margin-inline-start: 0.375rem;
      list-style: none;
    }
    .tree li {
      padding-block: 0.25rem;
    }
    .service {
      font-weight: 600;
    }
    .plain {
      margin: 0;
      padding: 0;
      list-style: none;
    }
    .chip.rolled-back,
    .pill.rolled-back {
      color: var(--si-sys-color-text-weak);
    }
    .pill {
      border: 0;
      font: inherit;
      cursor: pointer;
      display: inline-block;
      margin-inline-start: 0.5rem;
      padding: 0 0.5rem;
      border-radius: 1rem;
      background: var(--tone-bg);
      color: var(--tone-text);
      font-size: 0.8125rem;
      font-weight: 600;
    }
    .tone-0 {
      --tone-bar: var(--si-ref-color-data-blue-500);
      --tone-bg: var(--si-ref-color-data-blue-100);
      --tone-text: var(--si-ref-color-data-blue-900);
    }
    .tone-1 {
      --tone-bar: var(--si-ref-color-data-orange-500);
      --tone-bg: var(--si-ref-color-data-orange-100);
      --tone-text: var(--si-ref-color-data-orange-900);
    }
    .tone-2 {
      --tone-bar: var(--si-ref-color-data-green-500);
      --tone-bg: var(--si-ref-color-data-green-100);
      --tone-text: var(--si-ref-color-data-green-900);
    }
    .tone-3 {
      --tone-bar: var(--si-ref-color-data-purple-500);
      --tone-bg: var(--si-ref-color-data-purple-100);
      --tone-text: var(--si-ref-color-data-purple-900);
    }
    .soft {
      color: var(--cs-secondary);
      font-weight: 400;
    }
    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    /* On a phone a day is too narrow for text: the mark and the color stay. */
    @media (max-width: 40rem) {
      th.week {
        width: 1.75rem;
      }
      .cell {
        flex-direction: column;
        gap: 0;
      }
      .date {
        flex-direction: row;
        gap: 0.25rem;
        width: auto;
      }
      .chips {
        flex-flow: row wrap;
      }
      .chip {
        padding: 0;
      }
      .chip .text,
      .chip .version {
        display: none;
      }
    }
  `,
})
export class ScheduleCalendar implements OnInit, OnDestroy {
  protected readonly sprints = new SprintSchedules(inject(SPRINT_API));
  private readonly refreshSprints = () => this.sprints.refresh();
  private readonly api = inject(SCHEDULE_API);
  private readonly projects = inject(ProjectsService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly session = inject(SessionService);
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);

  protected readonly weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  protected readonly params = signal<CalendarParams>(readParams(new URLSearchParams(), new Date()));
  private readonly query = signal(new URLSearchParams());
  protected readonly items = signal<ScheduleEntryInfo[]>([]);
  protected readonly loading = signal(true);
  protected readonly cut = signal(false);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly milestonesError = signal<ApiError | null>(null);
  private readonly milestones = signal<Map<string, DayMilestone[]>>(new Map());
  protected readonly label = statusLabel;
  protected readonly note = rolledBackNote;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private load = 0;

  protected readonly title = computed(() => titleOf(this.params()));
  protected readonly today = todayOf(new Date());
  private readonly gridTrains = signal<TimelineResult['items']>([]);
  private readonly memberIds = signal<Map<string, string[]>>(new Map());
  protected readonly membersError = signal<ApiError | null>(null);
  protected readonly panelId = computed(() => {
    const id = this.query().get('panel') ?? '';
    return ID.test(id) ? id : '';
  });
  protected readonly months = computed(() => monthOptions(this.params().date));
  protected readonly chosenStages = computed(() =>
    (this.query().get('stages') ?? '').split(',').filter(Boolean),
  );
  private readonly order = computed(() =>
    stageOrder(
      this.gridTrains().map((t) => t.stageWindows),
      this.items().map((e) => e.stageName),
    ),
  );
  protected readonly stageNames = computed(() => [
    ...new Set([...this.order(), ...this.chosenStages()]),
  ]);
  protected readonly allTrains = computed(() => {
    const trains: CalendarTrain[] = this.gridTrains().map((t) => t.train);
    return trains.sort((a, b) => a.name.localeCompare(b.name));
  });
  private readonly trainsOf = computed(() =>
    trainsByVersion(
      this.gridTrains().map(({ train }) => ({
        train,
        memberIds: this.memberIds().get(train.id) ?? [],
      })),
    ),
  );
  private readonly visible = computed(() => {
    const train = this.query().get('train');
    return filterEntries(this.items(), {
      stages: this.chosenStages(),
      members: train ? new Set(this.memberIds().get(train) ?? []) : null,
    });
  });
  private readonly byDay = computed(() => groupByDay(this.visible()));
  /** The schedules that are there, with the name of their project. */
  private readonly schedules = computed(() =>
    [...this.sprints.states()].flatMap(([id, load]) =>
      load.status === 'ready' ? [{ project: this.projectName(id), schedule: load.schedule }] : [],
    ),
  );
  protected readonly failedSprints = computed(
    () => new Map([...this.sprints.states()].filter(([, load]) => load.status === 'error')),
  );
  protected readonly weeks = computed(() => {
    const { view } = this.params();
    const chosen = this.query().get('train');
    const trains = this.allTrains().filter((t) => !chosen || t.id === chosen);
    const cells = cellsFor(this.params(), new Date());
    const wanted = MAX_ROWS[view];
    const weeks = Array.from({ length: cells.length / 7 }, (_, i) => {
      const days = cells.slice(i * 7, i * 7 + 7);
      const [from, to] = [days[0].iso, days[6].iso];
      const sprints = weekSprints(this.schedules(), from, to, wanted.sprints);
      return { from, to, cells: days, number: isoWeek(from), sprints };
    });
    const most = Math.max(...weeks.map((w) => w.sprints.length));
    const limits = rowLimits(this.height(), weeks.length, most, wanted);
    return weeks.map((w) => ({
      ...w,
      sprints: w.sprints.slice(0, limits.sprints),
      ...weekLanes(trains, w.from, w.to, limits.lanes),
    }));
  });
  private readonly area = viewChild.required<ElementRef<HTMLElement>>('area');
  private readonly dayDialog = viewChild.required<AppModal>('dayDialog');
  protected readonly height = signal(600);
  protected readonly layout = computed(() =>
    layoutOf(
      this.height(),
      this.weeks().map((w) => w.lanes.length),
      this.weeks().map((w) => w.sprints.length),
    ),
  );
  private readonly contextMenu = viewChild.required(ContextMenu);
  private readonly editor = viewChild.required(CalendarEditor);
  /** What was picked last, by kind and ID: it is outlined. */
  protected readonly selected = signal('');
  /** Counts the changes made here, so the train panel reads its train again. */
  protected readonly revision = signal(0);
  /** The day the dialog shows. */
  protected readonly day = signal('');
  protected readonly tree = computed(() => dayTree(this.byDay().get(this.day()) ?? []));
  protected readonly daySprints = computed(() => {
    const day = this.day();
    if (!day) return [];
    return this.schedules().flatMap(({ project, schedule }) => {
      const number = sprintAt(schedule, day);
      return number === undefined ? [] : [`${project}: Sprint ${number}`];
    });
  });
  /** The stages that can be seen, with their color. */
  protected readonly legend = computed(() => {
    const seen = new Set(this.visible().map((e) => e.stageName));
    return this.order().filter((name) => seen.has(name));
  });
  protected readonly active = computed(
    () =>
      ['train', 'stages', 'state', 'late', 'includeArchived'].filter((k) => this.query().get(k))
        .length,
  );
  private observer: ResizeObserver | undefined;
  private readonly fit = () => {
    const top = this.area().nativeElement.getBoundingClientRect().top + window.scrollY;
    // The border of the frame is not part of the rows.
    this.height.set(Math.floor(window.innerHeight - top - BOTTOM - 2));
  };

  constructor() {
    effect(() => {
      const projects = new Set([
        ...this.gridTrains().map((t) => t.train.projectId),
        ...this.items().map((e) => e.projectId),
      ]);
      untracked(() => this.sprints.sync([...projects].slice(0, MAX_SPRINT_PROJECTS)));
    });
    // What is above the grid (messages, wrapped controls) changes the room for it.
    afterNextRender(() => {
      this.observer = new ResizeObserver(this.fit);
      this.observer.observe(document.body);
      this.observer.observe(this.host.nativeElement);
      window.addEventListener('resize', this.fit);
      this.fit();
    });
  }

  async ngOnInit(): Promise<void> {
    window.addEventListener('focus', this.refreshSprints);
    window.addEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    const map = this.route.snapshot.queryParamMap;
    const query = new URLSearchParams();
    for (const key of FILTERS) {
      const value = map.get(key);
      if (value) query.set(key, value);
    }
    this.query.set(query);
    this.params.set(readParams(this.route.snapshot.queryParamMap, new Date()));
    await this.reload();
  }

  ngOnDestroy(): void {
    window.removeEventListener('focus', this.refreshSprints);
    window.removeEventListener('tracersaurus:sprint-changed', this.refreshSprints);
    window.removeEventListener('resize', this.fit);
    this.observer?.disconnect();
    clearTimeout(this.timer);
    this.sprints.destroy();
  }

  protected filter(name: string): string {
    return this.query().get(name) ?? '';
  }

  private projectName(id: string): string {
    return (
      this.projects.projects().find((p) => p.id === id)?.name ??
      this.items().find((e) => e.projectId === id)?.projectName ??
      'Project'
    );
  }

  protected total(day: string): number {
    return (this.byDay().get(day)?.length ?? 0) + this.milestonesOn(day).length;
  }

  protected shownMilestones(day: string): DayMilestone[] {
    return this.milestonesOn(day).slice(0, this.layout().entries);
  }

  protected shown(day: string): ScheduleEntryInfo[] {
    const room = Math.max(0, this.layout().entries - this.milestonesOn(day).length);
    return (this.byDay().get(day) ?? []).slice(0, room);
  }

  protected hidden(day: string): number {
    return Math.max(0, this.total(day) - this.layout().entries);
  }

  protected mark(e: ScheduleEntryInfo): string {
    if (e.late) return '!';
    if (e.rolledBackAt) return '↩';
    return e.state === 'released' ? '✓' : '○';
  }

  protected longDate(iso: string): string {
    if (!iso) return '';
    return new Intl.DateTimeFormat('en-GB', { timeZone: 'UTC', dateStyle: 'full' }).format(
      Date.parse(`${iso}T00:00:00Z`),
    );
  }

  protected trainTitle(t: CalendarTrain): string {
    return `${t.name}: ${formatDate(t.startDate)} – ${formatDate(t.endDate)}, ${trainPhase(t, this.today)}`;
  }

  protected entryKey(e: ScheduleEntryInfo): string {
    return `entry:${e.serviceVersionId}:${e.stageId}`;
  }

  protected entryTarget(e: ScheduleEntryInfo): CalendarTarget {
    return { kind: 'entry', entry: e, trains: this.trainsOf().get(e.serviceVersionId) ?? [] };
  }

  protected dayTarget(day: string): CalendarTarget {
    const trains = this.allTrains().filter(
      (t) => !t.archived && t.startDate <= day && t.endDate >= day,
    );
    return { kind: 'day', day, entries: this.total(day), trains };
  }

  private keyOf(target: CalendarTarget): string {
    switch (target.kind) {
      case 'day':
        return `day:${target.day}`;
      case 'train':
        return `train:${target.train.id}`;
      case 'entry':
        return this.entryKey(target.entry);
      case 'milestone':
        return `milestone:${target.milestone.id}`;
    }
  }

  /** The menu of a day, bar or entry (REQ-SCH-013), by right click, menu key or Shift+F10. */
  protected menu(event: MouseEvent, target: CalendarTarget): void {
    const items = menuFor(target, this.session.canWrite());
    if (items.length === 0) return;
    event.preventDefault();
    const source = event.currentTarget as HTMLElement;
    const box = source.getBoundingClientRect();
    // From the keyboard there is no pointer position.
    const [x, y] =
      event.clientX || event.clientY ? [event.clientX, event.clientY] : [box.left, box.bottom];
    this.selected.set(this.keyOf(target));
    // The dialog keeps the focus inside, the menu is outside: close it first.
    void this.dayDialog()
      .dismissModal()
      .then(() => this.contextMenu().open(x, y, items, (id) => this.choose(id, target)));
  }

  private choose(id: string, target: CalendarTarget): void {
    if (id === 'open-day' && target.kind === 'day') this.openDay(target.day);
    else if (id === 'panel' && target.kind === 'train') this.openPanel(target.train.id);
    else if (id === 'open-train' && target.kind === 'train') {
      void this.router.navigate(['/projects', target.train.projectId, 'trains', target.train.id]);
    } else if (id === 'open-train' && target.kind === 'milestone') {
      const m = target.milestone;
      void this.router.navigate(['/projects', m.projectId, 'trains', m.trainId]);
    } else if (id === 'open-version' && target.kind === 'entry') {
      const e = target.entry;
      void this.router.navigate(['/projects', e.projectId, 'versions', e.serviceVersionId]);
    } else void this.editor().run(id, target);
  }

  protected refresh(): void {
    this.revision.update((n) => n + 1);
    void this.reload();
  }

  protected openDay(day: string): void {
    this.day.set(day);
    void this.dayDialog().showModal();
  }

  /** Follows a link of the dialog; a click with a modifier key keeps the browser's behavior. */
  protected leave(event: MouseEvent, path: string[]): void {
    if (event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    void this.dayDialog().dismissModal();
    void this.router.navigate(path);
  }

  protected milestonesOn(day: string): DayMilestone[] {
    if (this.chosenStages().length > 0) return [];
    const train = this.query().get('train');
    const all = this.milestones().get(day) ?? [];
    return train ? all.filter((m) => m.trainId === train) : all;
  }

  protected tone(stage: string): number {
    return Math.max(0, this.order().indexOf(stage)) % 4;
  }

  protected trainLabel(versionId: string): string {
    const trains = this.trainsOf().get(versionId) ?? [];
    if (trains.length === 0) return '';
    return trains.length === 1 ? trains[0].name : `${trains[0].name} +${trains.length - 1}`;
  }

  protected pickMonth(value: string | string[]): void {
    const month = Array.isArray(value) ? value[0] : value;
    if (!month || month === this.params().date.slice(0, 7)) return;
    void this.go({ ...this.params(), date: `${month}-01` });
  }

  protected pickStages(value: string | string[]): void {
    void this.setFilter('stages', (Array.isArray(value) ? value : [value]).join(','));
  }

  protected openPanel(id: string): void {
    void this.setFilter('panel', id);
  }

  protected closePanel(): void {
    void this.setFilter('panel', '');
  }

  protected exportCsv(): void {
    const { from, to } = rangeFor(this.params());
    const url = URL.createObjectURL(
      new Blob([csvOf(this.visible(), this.trainsOf())], { type: 'text/csv' }),
    );
    const link = document.createElement('a');
    link.href = url;
    link.download = `releases-${from}-${to}.csv`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url));
  }

  protected tableHref(): string {
    return `/releases?${tableQuery(rangeFor(this.params()), this.query())}`;
  }

  protected toTable(event: Event): void {
    event.preventDefault();
    void this.router.navigateByUrl(this.tableHref());
  }

  protected move(direction: -1 | 1): void {
    void this.go({ ...shift(this.params(), direction) });
  }

  protected goToday(): void {
    void this.go({ ...this.params(), date: todayOf(new Date()) });
  }

  protected setView(view: View): void {
    if (view !== this.params().view) void this.go({ ...this.params(), view });
  }

  protected search(text: string): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.setFilter('q', text.length >= 2 ? text : ''), 200);
  }

  protected pick(name: string, value: string | string[]): void {
    const v = Array.isArray(value) ? value[0] : value;
    void this.setFilter(name, v === 'any' ? '' : v);
  }

  private async setFilter(name: string, value: string): Promise<void> {
    const next = new URLSearchParams(this.query());
    if (value) next.set(name, value);
    else next.delete(name);
    if (next.toString() === this.query().toString()) return;
    this.query.set(next);
    await this.navigate();
    if (!LOCAL.includes(name)) await this.reload();
  }

  private async go(params: CalendarParams): Promise<void> {
    this.params.set(params);
    await this.navigate();
    await this.reload();
  }

  private async navigate(): Promise<void> {
    const filters = Object.fromEntries(FILTERS.map((k) => [k, this.query().get(k) || null]));
    await this.router.navigate([], {
      queryParams: { ...paramsFor(this.params(), new Date()), ...filters },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  /** Reads every page of the range, up to `MAX_PAGES`; a newer request makes an older one stop. */
  private async reload(): Promise<void> {
    const ticket = ++this.load;
    const { from, to } = rangeFor(this.params());
    const f = this.query();
    this.loading.set(true);
    void this.loadMilestones(ticket, from, to);
    try {
      const all: ScheduleEntryInfo[] = [];
      let cursor: string | undefined;
      let pages = 0;
      do {
        const page = await this.api.search({
          from,
          to,
          q: (f.get('q') ?? '').length >= 2 ? (f.get('q') ?? undefined) : undefined,
          state: f.get('state') ?? undefined,
          late: f.get('late') ? f.get('late') === 'true' : undefined,
          includeArchived: f.get('includeArchived') === 'true',
          sort: 'date',
          cursor,
          limit: 200,
        });
        if (ticket !== this.load) return;
        all.push(...page.items);
        cursor = page.nextCursor;
        pages += 1;
      } while (cursor && pages < MAX_PAGES);
      this.items.set(all);
      this.cut.set(Boolean(cursor));
      this.error.set(null);
    } catch (e) {
      if (ticket !== this.load) return;
      this.items.set([]);
      this.cut.set(false);
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    } finally {
      if (ticket === this.load) this.loading.set(false);
    }
  }

  /** The milestones of the range; a failure is reported next to the grid and never hides the entries. */
  private async loadMilestones(ticket: number, from: string, to: string): Promise<void> {
    const f = this.query();
    try {
      const timeline = await this.api.timeline(from, to, f.get('includeArchived') === 'true');
      if (ticket !== this.load) return;
      this.gridTrains.set(timeline.items);
      void this.loadMembers(ticket, timeline.items);
      this.milestones.set(
        milestonesByDay(
          timeline.items,
          { from, to },
          { q: f.get('q') ?? '', late: f.get('late') ?? '', state: f.get('state') ?? '' },
        ),
      );
      this.milestonesError.set(null);
    } catch (e) {
      if (ticket !== this.load) return;
      this.milestones.set(new Map());
      this.gridTrains.set([]);
      this.milestonesError.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  /** Who is in which train of the range, for the entry labels and the train filter. */
  private async loadMembers(ticket: number, trains: TimelineResult['items']): Promise<void> {
    const ids = trains.slice(0, MAX_MEMBER_TRAINS).map((t) => t.train.id);
    const chosen = this.query().get('train');
    if (chosen && ID.test(chosen) && !ids.includes(chosen)) ids.push(chosen);
    const found = new Map<string, string[]>();
    let failure: ApiError | null = null;
    for (let i = 0; i < ids.length; i += 6) {
      await Promise.all(
        ids.slice(i, i + 6).map(async (id) => {
          try {
            found.set(
              id,
              (await this.api.members(id)).map((m) => m.id),
            );
          } catch (e) {
            failure = e instanceof ApiError ? e : new ApiError(0, 'Request failed');
          }
        }),
      );
      if (ticket !== this.load) return;
    }
    this.memberIds.set(found);
    this.membersError.set(failure);
  }
}
