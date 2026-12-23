import { AppSelect } from '../../shared/fields';
import { formatDate, formatDayMonth } from '../../shared/dates';
import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  OnInit,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  viewChild,
  afterRenderEffect,
  untracked,
} from '@angular/core';
import type { TrainInfo } from '../../api/trains-api';
import type { SprintSchedule } from '../../api/generated/types.gen';
import { sprintBands, sprintWeekText } from '../../shared/sprints';
import { Icon } from './icon';
import { focusToday } from '../../shared/focus-today';
import {
  DateRange,
  StageWindowLike,
  StageSpan,
  Preset,
  barOf,
  dayMonth,
  dayPosition,
  datePosition,
  headerOf,
  rangeOf,
  rangeText,
  spanBar,
  stackBubbles,
  stageSpans,
  resolveStageSpans,
  stackStageSpans,
  ResolvedStageSpan,
  trainState,
} from './train-timeline.logic';

/** Where the browser keeps whether the train panel is hidden. */
export const TRAINS_HIDDEN_KEY = 'tracersaurus.dashboard.trains-hidden';

function readHidden(): boolean {
  try {
    return localStorage.getItem(TRAINS_HIDDEN_KEY) === '1';
  } catch {
    return false;
  }
}

/**
 * The release trains of the project as bars on a day scale, with a date range
 * (2, 4, 8 weeks or custom). It replaces the train drop-down; the panel can be
 * hidden, and the browser remembers that (REQ-DSH-034 to 036).
 */
@Component({
  selector: 'app-train-timeline',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppSelect, Icon],
  template: `
    <section class="card" data-testid="train-timeline" aria-label="Release trains">
      <header class="top">
        <h2>
          <app-icon name="train" [size]="20" />
          Release Trains
        </h2>
        @if (!hidden()) {
          <div class="range" role="group" aria-label="Date range">
            @for (p of presets; track p) {
              <button
                type="button"
                class="seg"
                [class.on]="mode() === p"
                [attr.data-testid]="'range-' + p"
                [attr.aria-pressed]="mode() === p"
                (click)="setPreset(p)"
              >
                {{ p }}
              </button>
            }
            <button
              type="button"
              class="seg"
              [class.on]="mode() === 'custom'"
              data-testid="range-custom"
              [attr.aria-pressed]="mode() === 'custom'"
              (click)="mode.set('custom')"
            >
              Custom
            </button>
          </div>
          @if (mode() === 'custom') {
            <label class="date"
              >From
              <input
                type="date"
                data-testid="range-from"
                [value]="custom().from"
                (change)="setCustom('from', $any($event.target).value)"
            /></label>
            <label class="date"
              >To
              <input
                type="date"
                data-testid="range-to"
                [value]="custom().to"
                (change)="setCustom('to', $any($event.target).value)"
            /></label>
          }
          <span class="text" data-testid="train-range-text">{{ rangeLabel() }}</span>
        }
        <span class="grow"></span>
        @if (hidden() && trains().length > 0) {
          <app-select
            data-testid="train-select"
            aria-label="Release train"
            [value]="selectedId() ?? ''"
            (valueChange)="pick($event.detail)"
          >
            @for (t of trains(); track t.id) {
              <ix-select-item [label]="t.name" [value]="t.id" />
            }
          </app-select>
        }
        <button
          type="button"
          class="toggle"
          data-testid="trains-toggle"
          [attr.aria-expanded]="!hidden()"
          (click)="toggle()"
        >
          <app-icon [name]="hidden() ? 'down' : 'close'" [size]="16" />
          {{ hidden() ? 'Show release trains' : 'Hide' }}
        </button>
      </header>

      @if (!hidden()) {
        @if (trains().length === 0) {
          <p class="none" data-testid="train-timeline-empty">No release trains yet.</p>
        } @else {
          <div
            class="timeline-table"
            [class.has-sprints]="schedule()?.segments?.length"
            [style.min-width]="
              schedule()?.segments?.length
                ? 'calc(20.5rem + ' + header().weeks.length * 8 + 'rem)'
                : null
            "
            role="table"
            aria-label="Release trains by date"
          >
            <div class="row dates" role="presentation">
              <span class="lead name"></span><span class="lead state"></span>
              <span class="scale" #scale>
                @if (schedule(); as s) {
                  <span class="sprint-strip" data-testid="train-sprint-strip">
                    @for (w of header().weeks; track w.from) {
                      <span class="sprint-bands" [style.left.%]="w.left" [style.width.%]="w.width">
                        @for (band of sprintBands(s, w.from, w.to); track $index) {
                          <span
                            [class]="band.number === undefined ? 'sprint-band gap' : 'sprint-band'"
                            [attr.data-testid]="
                              band.number === undefined ? null : 'train-sprint-band'
                            "
                            [attr.data-sprint]="band.number"
                            [style.flex-grow]="band.days"
                            [style.background-color]="
                              band.tone === undefined ? null : 'var(--cs-sprint-' + band.tone + ')'
                            "
                            >{{ band.number === undefined ? '' : 'S' + band.number }}</span
                          >
                        }
                      </span>
                    }
                  </span>
                }
                <span class="months">
                  @for (m of header().months; track m.from) {
                    <span
                      class="month"
                      data-testid="train-month"
                      [style.left.%]="m.left"
                      [style.width.%]="m.width"
                      >{{ m.label }}</span
                    >
                  }
                </span>
                <span class="weeks">
                  @for (w of header().weeks; track w.from) {
                    <span
                      class="week"
                      data-testid="train-week"
                      [style.left.%]="w.left"
                      [style.width.%]="w.width"
                    >
                      <strong>{{ w.label }}</strong>
                      <span>{{ w.dates }}</span>
                      @if (schedule(); as s) {
                        @for (label of sprintWeekText(s, w.from, w.to); track label) {
                          <span data-testid="train-week-sprint">{{ label }}</span>
                        }
                      }
                    </span>
                  }
                </span>
              </span>
            </div>
            <div class="row head" role="row">
              <span role="columnheader" class="name">Release Train</span>
              <span role="columnheader" class="state">Status</span>
              <span role="presentation" class="scale">
                @for (w of header().weeks; track w.from) {
                  <span class="mark" [style.left.%]="w.left">{{ shortDate(w.from) }}</span>
                }
                @if (todayAt() !== undefined) {
                  <span class="today-pill" [style.left.%]="todayAt()"
                    >Today · {{ todayText() }}</span
                  >
                }
              </span>
            </div>
            @for (t of trains(); track t.id) {
              <div
                class="row"
                role="row"
                data-testid="train-row"
                [attr.data-train]="t.id"
                [class.selected]="t.id === selectedId()"
                (contextmenu)="menu.emit({ event: $event, id: t.id })"
              >
                <span role="cell" class="name">
                  <app-icon name="train" [size]="18" />
                  <button
                    type="button"
                    data-testid="train-choose"
                    [attr.aria-pressed]="t.id === selectedId()"
                  >
                    {{ t.name }}
                  </button>
                </span>
                <span role="cell" class="state">
                  <span class="pill" [attr.data-state]="stateOf(t)">{{ stateOf(t) }}</span>
                </span>
                @let bubbles = milestonesFor(t);
                @let spans = visibleSpansFor(t);
                <span
                  role="cell"
                  class="scale lane"
                  [style.min-height.px]="laneHeight(bubbles, spans)"
                >
                  @for (w of header().weeks; track w.from) {
                    @if (!$first) {
                      <span class="grid" [style.left.%]="w.left"></span>
                    }
                  }
                  @if (todayAt() !== undefined) {
                    <span class="today" [style.left.%]="todayAt()"></span>
                  }
                  @for (sp of spans; track sp.stage) {
                    @if (spanBarOf(sp); as b) {
                      <span
                        [class]="'bar span tone-' + (sp.tone % 4)"
                        [class.planned]="!sp.done"
                        data-testid="train-stage"
                        [attr.data-stage]="sp.stage"
                        [attr.data-done]="sp.done"
                        [style.left.%]="b.left"
                        [style.width.%]="b.width"
                        [style.bottom.px]="6 + sp.lane * 32"
                        [attr.title]="
                          sp.stage + ': ' + formatDate(sp.from) + ' – ' + formatDate(sp.to)
                        "
                        [attr.aria-label]="stageLabel(sp)"
                        role="img"
                      >
                        {{ spanText(sp, b.width) }}
                      </span>
                    }
                  } @empty {
                    @if (barFor(t); as b) {
                      <span
                        class="bar"
                        data-testid="train-bar"
                        [attr.data-state]="stateOf(t)"
                        [style.left.%]="b.left"
                        [style.width.%]="b.width"
                        [attr.title]="formatDate(t.startDate) + ' – ' + formatDate(t.endDate)"
                      >
                        {{ rangeText(t.startDate, t.endDate) }}
                      </span>
                    }
                  }
                  @if (bubbles.length > 0) {
                    <span class="m-line" [style.top.px]="levels(bubbles) * 28 + 10"></span>
                  }
                  @for (m of bubbles; track m.name) {
                    <span
                      class="milestone"
                      data-testid="train-milestone"
                      [attr.title]="m.name + ': ' + formatDate(m.plannedDate)"
                    >
                      <span
                        class="stem"
                        aria-hidden="true"
                        [style.left.%]="m.left"
                        [style.top.px]="m.level * 28 + 26"
                        [style.height.px]="(levels(bubbles) - m.level) * 28 - 16"
                      ></span>
                      <span
                        class="flag"
                        aria-hidden="true"
                        [style.left.%]="m.left"
                        [style.top.px]="levels(bubbles) * 28 + 10"
                      ></span>
                      <span
                        class="bubble"
                        data-testid="milestone-bubble"
                        [style.left.px]="m.x"
                        [style.width.px]="m.width"
                        [style.top.px]="m.level * 28 + 4"
                        ><span aria-hidden="true">◆</span> {{ m.text }}</span
                      >
                    </span>
                  }
                </span>
              </div>
            }
          </div>
          <details data-testid="train-stage-table">
            <summary>Train stage dates</summary>
            <table>
              <thead>
                <tr>
                  <th>Train</th>
                  <th>Stage</th>
                  <th>From</th>
                  <th>To</th>
                  <th>Source</th>
                </tr>
              </thead>
              <tbody>
                @for (t of trains(); track t.id) {
                  @for (sp of spansFor(t); track sp.stage) {
                    <tr>
                      <td>{{ t.name }}</td>
                      <td>{{ sp.stage }}</td>
                      <td>{{ formatDate(sp.from) }}</td>
                      <td>{{ formatDate(sp.to) }}</td>
                      <td>{{ sp.source }}</td>
                    </tr>
                  }
                }
              </tbody>
            </table>
          </details>
        }
      }
    </section>
  `,
  styles: `
    :host {
      display: block;
      margin-top: 1rem;
      margin-bottom: 1rem;
    }
    .card {
      background: var(--cs-container);
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 0.9rem 1.1rem;
      color: var(--cs-heading);
    }
    .top {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: 0.75rem;
    }
    h2 {
      display: flex;
      align-items: center;
      gap: 0.5rem;
      margin: 0;
      font-size: 1.05rem;
    }
    .grow {
      flex: 1;
    }
    .range {
      display: inline-flex;
      border-radius: 0.5rem;
      overflow: hidden;
      border: 1px solid var(--cs-border);
    }
    .seg {
      all: unset;
      transition:
        background-color 120ms ease,
        color 120ms ease;
      cursor: pointer;
      padding: 0.3rem 0.8rem;
      font-size: 0.85rem;
      font-weight: 600;
      background: var(--cs-container);
    }
    .seg.on {
      background: #1f6fe0;
      color: #fff;
    }
    .date {
      font-size: 0.8rem;
      color: var(--cs-secondary);
    }
    .date input {
      margin-inline-start: 0.25rem;
      border: 1px solid var(--cs-border);
      border-radius: 0.4rem;
      padding: 0.2rem 0.4rem;
    }
    .text {
      font-size: 0.85rem;
      color: var(--cs-secondary);
    }
    .toggle {
      all: unset;
      cursor: pointer;
      display: inline-flex;
      align-items: center;
      gap: 0.3rem;
      font-size: 0.85rem;
      color: var(--cs-accent);
    }
    .none {
      margin: 0.75rem 0 0;
      color: var(--cs-secondary);
    }
    .timeline-table {
      margin-top: 0.6rem;
    }
    .card {
      overflow-x: auto;
    }
    .sprint-strip {
      position: absolute;
      top: 0;
      left: 0;
      right: 0;
      height: 1.4rem;
    }
    .has-sprints .months {
      top: 1.5rem;
    }
    .has-sprints .weeks {
      top: 3.1rem;
    }
    .sprint-strip .sprint-bands {
      position: absolute;
      top: 0;
      display: flex;
      height: 1.4rem;
    }
    .sprint-band {
      flex-basis: 0;
      min-width: 0;
      overflow: hidden;
      text-align: center;
      font-size: 0.75rem;
      font-weight: 700;
      line-height: 1.4rem;
      color: #0f141a;
      border-inline-start: 1px solid #fff;
    }
    .sprint-band.gap {
      background: transparent;
    }
    .has-sprints .row.dates {
      min-height: 8.5rem;
    }
    .has-sprints .week {
      white-space: normal;
      text-align: center;
    }
    .has-sprints .week span[data-testid='train-week-sprint'] {
      font-size: 0.6rem;
      line-height: 1.2;
    }
    .row {
      display: grid;
      grid-template-columns: 13rem 7.5rem 1fr;
      align-items: center;
      min-height: 2.4rem;
      border-top: 1px solid var(--cs-border);
    }
    .row {
      transition: background-color 120ms ease;
    }
    .row:not(.head) {
      cursor: pointer;
    }
    .row:not(.head):hover {
      background: var(--cs-raised);
    }
    .row.selected {
      background: var(--cs-selected);
    }
    /* The train and its state stay while the days scroll (REQ-DSH-046). */
    .row > .name,
    .row > .state,
    .row > .lead {
      position: sticky;
      left: 0;
      z-index: 2;
      align-self: stretch;
      display: flex;
      align-items: center;
      background: var(--cs-container);
    }
    .row > .state {
      left: 13rem;
    }
    .row:not(.head):not(.dates):hover > .name,
    .row:not(.head):not(.dates):hover > .state {
      background: var(--cs-raised);
    }
    .row.selected > .name,
    .row.selected > .state {
      background: var(--cs-selected) !important;
    }
    .row.head {
      font-size: 0.8rem;
      color: var(--cs-secondary);
      border-top: 0;
      min-height: 1.8rem;
    }
    .name {
      display: flex;
      align-items: center;
      gap: 0.5rem;
      padding-inline: 0.5rem;
    }
    .name button {
      all: unset;
      cursor: pointer;
      font-weight: 600;
    }
    .name button:hover {
      text-decoration: underline;
    }
    .pill {
      font-size: 0.75rem;
      border-radius: 999px;
      padding: 0.1rem 0.6rem;
      background: var(--cs-raised);
      color: var(--cs-heading);
    }
    .pill[data-state='On Track'],
    .pill[data-state='Released'] {
      background: var(--cs-ok-bg);
      color: var(--cs-ok-text);
    }
    .pill[data-state='Planned'] {
      background: var(--cs-selected);
      color: var(--cs-accent);
    }
    .scale {
      position: relative;
      height: 100%;
      min-height: 2rem;
    }
    .row.dates {
      border-top: 0;
      min-height: 4.6rem;
    }
    .row.dates:hover {
      background: none;
    }
    .months,
    .weeks {
      position: absolute;
      left: 0;
      right: 0;
    }
    .months {
      top: 0;
      height: 1.6rem;
    }
    .weeks {
      top: 1.6rem;
      bottom: 0;
    }
    .month,
    .week {
      position: absolute;
      top: 0;
      bottom: 0;
      display: flex;
      flex-direction: column;
      align-items: center;
      justify-content: center;
      box-sizing: border-box;
      overflow: hidden;
      white-space: nowrap;
      border-inline-start: 1px solid var(--cs-border);
    }
    .month {
      font-size: 0.7rem;
      font-weight: 600;
      text-transform: uppercase;
      letter-spacing: 0.04em;
      color: var(--cs-secondary);
      border-bottom: 1px solid var(--cs-border);
    }
    .week {
      font-size: 0.7rem;
      color: var(--cs-secondary);
    }
    .week strong {
      font-size: 0.78rem;
      color: var(--cs-heading);
    }
    .mark {
      position: absolute;
      top: 50%;
      transform: translateY(-50%);
      padding-inline-start: 0.35rem;
      font-size: 0.7rem;
      white-space: nowrap;
    }
    .today-pill {
      position: absolute;
      z-index: 2;
      top: 50%;
      transform: translate(-50%, -50%);
      border-radius: 0.35rem;
      background: #1f6fe0;
      color: #fff;
      padding: 0.1rem 0.45rem;
      font-size: 0.7rem;
      font-weight: 600;
      white-space: nowrap;
    }
    .grid {
      position: absolute;
      top: 0;
      bottom: 0;
      border-inline-start: 1px solid var(--cs-border);
    }
    .lane {
      border-inline-start: 1px solid var(--cs-border);
    }
    .bar {
      position: absolute;
      bottom: 0.35rem;
      height: 1.7rem;
      box-sizing: border-box;
      display: flex;
      align-items: center;
      padding-inline: 0.5rem;
      border-radius: 0.4rem;
      font-size: 0.75rem;
      font-weight: 600;
      color: var(--cs-heading);
      background: #5ea2f5;
      overflow: hidden;
      white-space: nowrap;
      box-shadow: 0 1px 2px rgb(20 40 80 / 18%);
    }
    .bar.span {
      border-radius: 0.35rem;
      box-shadow: inset 0 1px 0 rgb(255 255 255 / 35%);
      border-inline-end: 1px solid #fff;
      overflow: visible;
    }
    .bar.tone-0 {
      background-color: #5ea2f5;
    }
    .bar.tone-1 {
      background-color: #f7a53a;
    }
    .bar.tone-2 {
      background-color: #55c27e;
    }
    .bar.tone-3 {
      background-color: #b79cf0;
    }
    .bar.planned {
      background-image: linear-gradient(var(--cs-planned-overlay), var(--cs-planned-overlay));
    }
    .bar[data-state='Released'],
    .bar[data-state='Archived'] {
      background: var(--cs-released-bar);
    }
    .bar[data-state='Planned'] {
      background: var(--cs-planned-bar);
    }
    .milestone {
      display: contents;
    }
    .m-line {
      position: absolute;
      left: 0;
      right: 0;
      border-top: 1px dashed var(--cs-border);
    }
    .stem {
      position: absolute;
      border-inline-start: 2px solid #1b2a41;
      transform: translateX(-1px);
    }
    .flag {
      position: absolute;
      z-index: 1;
      box-sizing: border-box;
      width: 0.7rem;
      height: 0.7rem;
      transform: translate(-50%, -50%) rotate(45deg);
      background: var(--cs-raised);
      border: 2px solid #1b2a41;
    }
    .bubble {
      position: absolute;
      z-index: 1;
      box-sizing: border-box;
      height: 22px;
      line-height: 22px;
      padding-inline: 0.5rem;
      border-radius: 0.35rem;
      background: #1b2a41;
      color: #fff;
      font-size: 0.7rem;
      font-weight: 600;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
      box-shadow: 0 1px 3px rgb(20 40 80 / 25%);
    }
    .today {
      position: absolute;
      top: 0;
      bottom: 0;
      width: 2px;
      background: #1f6fe0;
    }
    button:focus-visible {
      outline: 2px solid #1f6fe0;
      outline-offset: 2px;
    }
  `,
})
export class TrainTimeline implements OnInit {
  protected readonly sprintWeekText = sprintWeekText;
  protected readonly sprintBands = sprintBands;
  readonly schedule = input<SprintSchedule>();
  protected readonly formatDate = formatDate;
  readonly trains = input<TrainInfo[]>([]);
  readonly selectedId = input<string>();
  readonly today = input<Date>(new Date());
  /** The stage windows of each train by train id, from the timeline: the stages are cut from them. */
  readonly windows = input<Record<string, StageWindowLike[]>>({});
  /** The milestones of each train by train id. */
  readonly milestones = input<Record<string, { name: string; plannedDate: string }[]>>({});
  readonly stageNames = input<string[]>([]);
  readonly stageMilestones = input<Record<string, { name: string; plannedDate: string }[]>>({});
  /** The range changed: the dashboard loads the timeline for it. */
  readonly rangeChange = output<DateRange>();
  readonly choose = output<string>();
  readonly menu = output<{ event: MouseEvent; id: string }>();

  protected readonly presets: Preset[] = ['2W', '4W', '8W'];
  protected readonly hidden = signal(readHidden());
  protected readonly mode = signal<Preset | 'custom'>('4W');
  protected readonly custom = signal<DateRange>(rangeOf('4W', new Date()));

  protected readonly range = computed<DateRange>(() => {
    const m = this.mode();
    return m === 'custom' ? this.custom() : rangeOf(m, this.today());
  });
  protected readonly todayAt = computed(() => dayPosition(this.today(), this.range()));
  protected readonly header = computed(() => headerOf(this.range()));
  protected readonly todayText = computed(() => dayMonth(this.today().toISOString()));
  protected readonly rangeText = rangeText;

  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private focused = '';

  private readonly scale = viewChild<ElementRef<HTMLElement>>('scale');
  /** Width of the date scale in pixels: how many bubbles fit side by side depends on it. */
  private readonly laneWidth = signal(800);

  constructor() {
    // A click anywhere on the row of a train chooses it. The name button is the keyboard way.
    this.host.nativeElement.addEventListener('click', (event) => {
      const row = (event.target as Element | null)?.closest<HTMLElement>(
        '[data-testid="train-row"]',
      );
      if (row?.dataset['train']) this.choose.emit(row.dataset['train']);
    });
    // Each new date range starts at today (REQ-DSH-046). The sprint strip makes
    // the table wider than its card, so it takes part in the key.
    afterRenderEffect(() => {
      const range = this.range();
      const key = `${range.from} ${range.to} ${this.schedule()?.segments?.length ?? 0}`;
      if (this.hidden() || this.trains().length === 0) return;
      untracked(() => {
        if (this.focused === key) return;
        const root = this.host.nativeElement;
        const scroller = root.querySelector<HTMLElement>('.card');
        const marker = root.querySelector('.today-pill');
        if (!scroller || !marker) return;
        focusToday(scroller, marker, root.querySelector('.row.head .state'));
        this.focused = key;
      });
    });
    effect((onCleanup) => {
      const element = this.scale()?.nativeElement;
      if (!element || typeof ResizeObserver === 'undefined') return;
      const observer = new ResizeObserver(([entry]) => {
        if (entry.contentRect.width > 0) this.laneWidth.set(entry.contentRect.width);
      });
      observer.observe(element);
      onCleanup(() => observer.disconnect());
    });
  }

  protected spanText(span: StageSpan, width: number): string {
    const text = `${span.stage} · ${rangeText(span.from, span.to)}`;
    // About 6.5 px a character at this font size, plus the padding of the bar.
    return text.length * 6.5 + 16 <= (width / 100) * this.laneWidth() ? text : span.stage;
  }

  protected levels(bubbles: { level: number }[]): number {
    return bubbles.reduce((most, b) => Math.max(most, b.level + 1), 0);
  }

  protected laneHeight(bubbles: { level: number }[], spans: { lane: number }[]): number {
    const lanes = spans.reduce((most, span) => Math.max(most, span.lane + 1), 1);
    return (bubbles.length > 0 ? this.levels(bubbles) * 28 + 54 : 38) + (lanes - 1) * 32;
  }
  protected readonly rangeLabel = computed(
    () => `${formatDate(this.range().from)} – ${formatDate(this.range().to)}`,
  );

  protected pick(value: string | string[]): void {
    const id = Array.isArray(value) ? value[0] : value;
    if (id && id !== this.selectedId()) this.choose.emit(id);
  }

  ngOnInit(): void {
    this.rangeChange.emit(this.range());
  }

  protected toggle(): void {
    const next = !this.hidden();
    this.hidden.set(next);
    try {
      localStorage.setItem(TRAINS_HIDDEN_KEY, next ? '1' : '0');
    } catch {
      // storage unavailable (private mode): the choice lasts for this page only
    }
  }

  protected setPreset(p: Preset): void {
    this.mode.set(p);
    this.custom.set(rangeOf(p, this.today()));
    this.rangeChange.emit(this.range());
  }

  protected setCustom(which: 'from' | 'to', value: string): void {
    if (!value) return;
    const next = { ...this.custom(), [which]: value };
    if (next.to < next.from) return;
    this.custom.set(next);
    this.rangeChange.emit(this.range());
  }

  protected spansFor(t: TrainInfo): ResolvedStageSpan[] {
    const today = this.today().toISOString().slice(0, 10);
    const members = stageSpans(this.windows()[t.id] ?? [], t.startDate, today, this.order());
    return resolveStageSpans(this.stageNames(), members, this.stageMilestones()[t.id] ?? [], today);
  }

  protected visibleSpansFor(t: TrainInfo): (ResolvedStageSpan & { lane: number })[] {
    const spans = this.spansFor(t).filter((span) => this.spanBarOf(span));
    const lanes = stackStageSpans(spans);
    return spans.map((span, i) => ({ ...span, lane: lanes[i] }));
  }

  protected stageLabel(span: ResolvedStageSpan): string {
    return `${span.stage}: ${formatDate(span.from)} – ${formatDate(span.to)} (${span.source})`;
  }

  /** All stage names of the listed trains, in stage order: a stage keeps its color. */
  private readonly order = computed(() => {
    const names: string[] = [];
    for (const list of Object.values(this.windows())) {
      for (const w of list) if (!names.includes(w.stageName)) names.push(w.stageName);
    }
    return names;
  });

  protected milestonesFor(t: TrainInfo) {
    const lane = this.laneWidth();
    const shown = (this.milestones()[t.id] ?? []).flatMap((m) => {
      const left = datePosition(m.plannedDate, this.range());
      if (left === undefined) return [];
      const text = `${dayMonth(m.plannedDate)} · ${m.name}`;
      return [{ ...m, left, text, width: Math.min(text.length * 6.5 + 32, 240, lane) }];
    });
    const placed = stackBubbles(shown, lane);
    return shown.map((m, i) => ({ ...m, ...placed[i] }));
  }

  protected spanBarOf(span: StageSpan) {
    return spanBar(span, this.range());
  }

  protected barFor(t: TrainInfo) {
    return barOf(t, this.range());
  }

  protected stateOf(t: TrainInfo): string {
    return trainState(t, this.today());
  }

  protected shortDate(date: string): string {
    return formatDayMonth(date);
  }
}
