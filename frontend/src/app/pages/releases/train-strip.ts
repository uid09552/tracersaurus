import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  ElementRef,
  input,
  output,
  viewChild,
} from '@angular/core';
import { formatDate } from '../../shared/dates';
import { Icon } from '../dashboard/icon';
import { type TrainLike, trainPhase } from './release-view.logic';
import type { SprintLoad } from '../../api/sprint-schedules';
import { sprintAt } from '../../shared/sprints';

export interface StripTrain extends TrainLike {
  projectId: string;
  milestones: { id: string; name: string; state: string; late: boolean; plannedDate: string }[];
}

/** The release trains around the shown month, with their milestones as progress points (REQ-SCH-008). */
@Component({
  selector: 'app-train-strip',
  imports: [Icon],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <section aria-labelledby="train-strip-heading">
      <header>
        <app-icon name="train" [size]="22" />
        <h2 id="train-strip-heading">Release Trains</h2>
        <ix-button variant="secondary" aria-label="Earlier release trains" (click)="scroll(-1)"
          ><app-icon name="back"
        /></ix-button>
        <ix-button variant="secondary" aria-label="Later release trains" (click)="scroll(1)"
          ><app-icon name="arrow"
        /></ix-button>
      </header>
      <ul #list>
        @for (t of trains(); track t.id) {
          <li>
            <button
              type="button"
              data-testid="train-card"
              [class.selected]="t.id === selected()"
              [attr.aria-pressed]="t.id === selected()"
              (click)="choose.emit(t.id)"
            >
              <span class="top">
                <strong>{{ t.name }}</strong>
                <span class="phase" [attr.data-phase]="phase(t)">{{ phase(t) }}</span>
              </span>
              <span class="dates">
                <span
                  >{{ date(t.startDate) }}
                  @if (sprint(t.projectId, t.startDate); as number) {
                    <span class="sprint">Sprint {{ number }}</span>
                  }
                </span>
                <span aria-hidden="true">–</span>
                <span
                  >{{ date(t.endDate) }}
                  @if (sprint(t.projectId, t.endDate); as number) {
                    <span class="sprint">Sprint {{ number }}</span>
                  }
                </span>
              </span>
              <span class="track">
                @for (m of t.milestones; track m.id) {
                  <span
                    class="point"
                    data-testid="train-point"
                    [class.reached]="m.state === 'reached'"
                    [class.late]="m.late"
                    [title]="describe(m)"
                    >{{ m.state === 'reached' ? '✓' : m.late ? '!' : '' }}</span
                  >
                }
              </span>
            </button>
          </li>
        }
      </ul>
    </section>
  `,
  styles: `
    section {
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      padding: var(--theme-space-2, 0.5rem);
    }
    header {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
    }
    h2 {
      flex: 1;
      margin: 0;
      font-size: inherit;
      font-weight: 600;
    }
    ul {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
      margin: var(--theme-space-2, 0.5rem) 0 0;
      padding: 0;
      list-style: none;
      overflow-x: auto;
      scroll-behavior: smooth;
    }
    li {
      flex: 1 0 15rem;
      display: flex;
    }
    button {
      flex: 1;
      display: flex;
      flex-direction: column;
      gap: var(--theme-space-1, 0.25rem);
      padding: var(--theme-space-2, 0.5rem);
      border: 1px solid transparent;
      border-radius: var(--theme-space-2, 0.5rem);
      background: transparent;
      color: inherit;
      font: inherit;
      text-align: start;
      cursor: pointer;
    }
    button:hover,
    button.selected {
      background: var(--si-sys-color-background-2);
    }
    button.selected {
      border-color: var(--si-sys-color-border-3);
    }
    button:focus-visible {
      outline: 2px solid var(--si-sys-color-focus-border, currentColor);
    }
    .top {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
    }
    .phase {
      padding: 0 var(--theme-space-2, 0.5rem);
      border-radius: var(--theme-space-4, 1rem);
      background: var(--si-sys-color-background-2);
    }
    .dates {
      display: flex;
      gap: var(--theme-space-1, 0.25rem);
    }
    .sprint {
      display: block;
    }
    .phase[data-phase='In progress'] {
      background: var(--si-ref-color-data-blue-100);
      color: var(--si-ref-color-data-blue-900);
    }
    .track {
      position: relative;
      display: flex;
      align-items: center;
      justify-content: space-between;
      min-height: 1.25rem;
    }
    .track:has(.point)::before {
      content: '';
      position: absolute;
      inset-inline: 0.5rem;
      border-top: 2px solid var(--si-sys-color-border-3);
    }
    .point {
      position: relative;
      display: grid;
      place-items: center;
      width: 1rem;
      height: 1rem;
      border-radius: 50%;
      border: 2px solid var(--si-ref-color-data-blue-500);
      background: var(--si-sys-color-background-1);
      font-size: 0.625rem;
      line-height: 1;
    }
    .point.reached {
      background: var(--si-ref-color-data-blue-700);
      border-color: var(--si-ref-color-data-blue-700);
      color: var(--si-sys-color-text-on-accent);
    }
    .point.late {
      border-color: var(--si-ref-color-data-red-700);
      color: var(--si-ref-color-data-red-700);
    }
    .point.reached.late {
      background: var(--si-ref-color-data-red-700);
      color: var(--si-sys-color-text-on-accent);
    }
  `,
})
export class TrainStrip {
  readonly trains = input.required<StripTrain[]>();
  readonly schedules = input.required<ReadonlyMap<string, SprintLoad>>();
  readonly today = input.required<string>();
  readonly selected = input('');
  readonly choose = output<string>();
  private readonly list = viewChild<ElementRef<HTMLElement>>('list');
  protected readonly date = formatDate;

  protected sprint(project: string, date: string): number | undefined {
    const state = this.schedules().get(project);
    return state?.status === 'ready' ? sprintAt(state.schedule, date) : undefined;
  }

  protected phase(t: StripTrain) {
    return trainPhase(t, this.today());
  }

  protected describe(m: StripTrain['milestones'][number]): string {
    const state = m.state === 'reached' ? 'Reached' : 'Open';
    return `${m.name}, planned ${formatDate(m.plannedDate)}, ${state}${m.late ? ', late' : ''}`;
  }

  protected scroll(direction: -1 | 1): void {
    const el = this.list()?.nativeElement;
    el?.scrollBy({ left: direction * el.clientWidth * 0.8 });
  }
}
