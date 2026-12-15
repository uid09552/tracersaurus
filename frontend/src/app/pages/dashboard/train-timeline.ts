import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnInit,
  computed,
  input,
  output,
  signal,
} from '@angular/core';
import type { TrainInfo } from '../../api/trains-api';
import { Icon } from './icon';
import {
  DateRange,
  StageWindowLike,
  StageSpan,
  Preset,
  barOf,
  dayPosition,
  datePosition,
  daysIn,
  rangeOf,
  spanBar,
  stageSpans,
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
  imports: [Icon],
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
          <ix-select
            data-testid="train-select"
            aria-label="Release train"
            [value]="selectedId() ?? ''"
            (valueChange)="pick($event.detail)"
          >
            @for (t of trains(); track t.id) {
              <ix-select-item [label]="t.name" [value]="t.id" />
            }
          </ix-select>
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
          <div class="table" role="table" aria-label="Release trains by date">
            <div class="row head" role="row">
              <span role="columnheader" class="name">Release Train</span>
              <span role="columnheader" class="state">Status</span>
              <span role="presentation" class="scale">
                @for (m of marks(); track m.date) {
                  <span class="mark" [style.left.%]="m.left">{{ m.label }}</span>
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
                    (click)="choose.emit(t.id)"
                  >
                    {{ t.name }}
                  </button>
                </span>
                <span role="cell" class="state">
                  <span class="pill" [attr.data-state]="stateOf(t)">{{ stateOf(t) }}</span>
                </span>
                <span role="cell" class="scale lane">
                  @if (todayAt() !== undefined) {
                    <span class="today" [style.left.%]="todayAt()"></span>
                  }
                  @for (sp of spansFor(t); track sp.stage) {
                    @if (spanBarOf(sp); as b) {
                      <span
                        [class]="'bar span tone-' + (sp.tone % 4)"
                        [class.planned]="!sp.done"
                        data-testid="train-stage"
                        [attr.data-stage]="sp.stage"
                        [attr.data-done]="sp.done"
                        [style.left.%]="b.left"
                        [style.width.%]="b.width"
                        [attr.title]="sp.stage + ': ' + sp.from + ' – ' + sp.to"
                      >
                        {{ sp.stage }} ({{ shortDate(sp.from) }}–{{ shortDate(sp.to) }})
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
                        [attr.title]="t.startDate + ' – ' + t.endDate"
                      >
                        {{ shortDate(t.startDate) }} – {{ shortDate(t.endDate) }}
                      </span>
                    }
                  }
                  @for (m of milestonesFor(t); track m.name) {
                    <span
                      class="milestone"
                      data-testid="train-milestone"
                      [style.left.%]="m.left"
                      [attr.title]="m.name + ': ' + m.plannedDate"
                    >
                      <span class="flag" aria-hidden="true"></span>
                      <span class="m-date">{{ shortDate(m.plannedDate) }}</span>
                    </span>
                  }
                </span>
              </div>
            }
          </div>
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
      background: #fff;
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 0.9rem 1.1rem;
      color: #1b2a41;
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
      border: 1px solid #d6deeb;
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
      background: #fff;
    }
    .seg.on {
      background: #1f6fe0;
      color: #fff;
    }
    .date {
      font-size: 0.8rem;
      color: #4b5b73;
    }
    .date input {
      margin-inline-start: 0.25rem;
      border: 1px solid #d6deeb;
      border-radius: 0.4rem;
      padding: 0.2rem 0.4rem;
    }
    .text {
      font-size: 0.85rem;
      color: #4b5b73;
    }
    .toggle {
      all: unset;
      cursor: pointer;
      display: inline-flex;
      align-items: center;
      gap: 0.3rem;
      font-size: 0.85rem;
      color: #1f6fe0;
    }
    .none {
      margin: 0.75rem 0 0;
      color: #4b5b73;
    }
    .table {
      margin-top: 0.6rem;
    }
    .row {
      display: grid;
      grid-template-columns: 13rem 7.5rem 1fr;
      align-items: center;
      min-height: 2.4rem;
      border-top: 1px solid #edf0f5;
    }
    .row {
      transition: background-color 120ms ease;
    }
    .row:not(.head):hover {
      background: #f5f8fd;
    }
    .row.selected {
      background: #e8f1ff;
    }
    .row.head {
      font-size: 0.8rem;
      color: #4b5b73;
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
      background: #e9edf4;
      color: #36445a;
    }
    .pill[data-state='On Track'],
    .pill[data-state='Released'] {
      background: #dff3e6;
      color: #1d6b3a;
    }
    .pill[data-state='Planned'] {
      background: #e3eeff;
      color: #1b4f9c;
    }
    .scale {
      position: relative;
      height: 100%;
      min-height: 2rem;
    }
    .mark {
      position: absolute;
      transform: translateX(-50%);
      font-size: 0.75rem;
      white-space: nowrap;
    }
    .lane {
      border-inline-start: 1px solid #edf0f5;
    }
    .bar {
      position: absolute;
      top: 0.35rem;
      bottom: 0.35rem;
      display: flex;
      align-items: center;
      padding-inline: 0.5rem;
      border-radius: 0.4rem;
      font-size: 0.75rem;
      font-weight: 600;
      color: #0b2a4a;
      background: #5ea2f5;
      overflow: hidden;
      white-space: nowrap;
      box-shadow: 0 1px 2px rgb(20 40 80 / 18%);
    }
    .bar.span {
      border-radius: 0.35rem;
      box-shadow: inset 0 1px 0 rgb(255 255 255 / 35%);
      border-inline-end: 1px solid #fff;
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
      background-image: linear-gradient(rgb(255 255 255 / 0.55), rgb(255 255 255 / 0.55));
    }
    .bar[data-state='Released'],
    .bar[data-state='Archived'] {
      background: #8fd4a8;
    }
    .bar[data-state='Planned'] {
      background: #f7c47a;
    }
    .milestone {
      position: absolute;
      top: 0;
      bottom: 0;
      display: flex;
      align-items: center;
      gap: 0.2rem;
      transform: translateX(-0.4rem);
      pointer-events: auto;
    }
    .flag {
      width: 0.8rem;
      height: 0.8rem;
      transform: rotate(45deg);
      background: #1b2a41;
      border: 2px solid #fff;
      box-shadow: 0 0 0 1px #1b2a41;
    }
    .m-date {
      font-size: 0.7rem;
      font-weight: 600;
      background: rgb(255 255 255 / 85%);
      border-radius: 0.3rem;
      padding-inline: 0.2rem;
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
  readonly trains = input<TrainInfo[]>([]);
  readonly selectedId = input<string>();
  readonly today = input<Date>(new Date());
  /** The stage windows of each train by train id, from the timeline: the stages are cut from them. */
  readonly windows = input<Record<string, StageWindowLike[]>>({});
  /** The milestones of each train by train id. */
  readonly milestones = input<Record<string, { name: string; plannedDate: string }[]>>({});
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
  /** A label on each Monday of the range. */
  protected readonly marks = computed(() => {
    const range = this.range();
    const total = daysIn(range);
    const start = Date.parse(`${range.from}T00:00:00Z`);
    const marks: { date: string; label: string; left: number }[] = [];
    for (let i = 0; i < total; i++) {
      const d = new Date(start + i * 86_400_000);
      if (i === 0 || d.getUTCDay() === 1) {
        marks.push({
          date: d.toISOString().slice(0, 10),
          label: this.shortDate(d.toISOString()),
          left: ((i + 0.5) / total) * 100,
        });
      }
    }
    return marks;
  });
  protected readonly rangeLabel = computed(
    () => `${this.shortDate(this.range().from)} – ${this.shortDate(this.range().to)}`,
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

  protected spansFor(t: TrainInfo): StageSpan[] {
    const windows = this.windows()[t.id];
    return windows
      ? stageSpans(windows, t.startDate, this.today().toISOString().slice(0, 10), this.order())
      : [];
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
    return (this.milestones()[t.id] ?? [])
      .map((m) => ({ ...m, left: datePosition(m.plannedDate, this.range()) }))
      .filter((m): m is typeof m & { left: number } => m.left !== undefined);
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
    return new Date(`${date.slice(0, 10)}T00:00:00Z`).toLocaleDateString('en-US', {
      month: 'short',
      day: 'numeric',
      timeZone: 'UTC',
    });
  }
}
