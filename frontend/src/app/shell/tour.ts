import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  OnDestroy,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { NavigationEnd, Router } from '@angular/router';
import { toSignal } from '@angular/core/rxjs-interop';
import { filter, map } from 'rxjs';
import { SETTINGS_API } from '../api/api';
import { provideSettingsApi } from '../api/settings-api';
import { SPRINT_API, provideSprintApi } from '../api/sprints-api';
import { TRAINS_API, provideTrainsApi } from '../api/trains-api';
import { VERSIONS_API, provideVersionsApi } from '../api/versions-api';
import { ProjectSelection } from './project-selection';
import { TourState } from './tour-state';
import { firstOpen, readProgress, tourSteps, type Progress, type TourReads } from './tour.logic';

const MARK = 'tour-target';
/** How often the mark is set again: lazy pages show their buttons late. */
const MARK_MS = 500;
/** How often the progress is read again, for things created without leaving the page. */
const READ_EVERY = 10;
/** How long after a step is shown the view still follows its target, while the page fills. */
const FOLLOW = 6;

@Component({
  selector: 'app-tour',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideSettingsApi(), provideSprintApi(), provideTrainsApi(), provideVersionsApi()],
  template: `
    <aside class="tour" aria-labelledby="tour-title" data-testid="tour">
      <header>
        <h2 id="tour-title">Guided tour</h2>
        <ix-button variant="tertiary" data-testid="tour-close" (click)="state.set(false)"
          >Close</ix-button
        >
      </header>
      <ol>
        @for (s of steps(); track s.id; let i = $index) {
          <li [class.current]="i === index()">
            <button
              type="button"
              [attr.data-testid]="'tour-step-' + s.id"
              [attr.aria-current]="i === index() ? 'step' : null"
              (click)="go(i)"
            >
              <span class="mark" aria-hidden="true">{{ s.done ? '✓' : i + 1 }}</span>
              {{ s.title }}
              @if (s.done) {
                <span class="sr">, done</span>
              }
            </button>
          </li>
        }
      </ol>
      @if (step(); as s) {
        <p data-testid="tour-text" aria-live="polite">{{ s.text }}</p>
        @if (!s.href) {
          <p data-testid="tour-blocked">Do the earlier steps first.</p>
        }
        <footer>
          <ix-button
            variant="secondary"
            data-testid="tour-back"
            [disabled]="index() === 0"
            (click)="go(index() - 1)"
            >Back</ix-button
          >
          <ix-button data-testid="tour-show" [disabled]="!s.href" (click)="go(index())"
            >Show me</ix-button
          >
          <ix-button
            variant="secondary"
            data-testid="tour-next"
            [disabled]="index() === steps().length - 1"
            (click)="go(index() + 1)"
            >Next</ix-button
          >
        </footer>
      }
    </aside>
  `,
  styles: `
    .tour {
      position: fixed;
      right: 1rem;
      bottom: 1rem;
      z-index: 2000;
      box-sizing: border-box;
      width: min(22rem, calc(100vw - 2rem));
      max-height: calc(100vh - 2rem);
      overflow: auto;
      padding: 1rem;
      background: var(--cs-container);
      color: var(--cs-text);
      border: 1px solid var(--cs-border);
      border-radius: 0.75rem;
      box-shadow: 0 0.5rem 2rem rgb(0 0 0 / 30%);
    }
    header,
    footer {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 0.5rem;
    }
    h2 {
      margin: 0;
      font-size: 1rem;
    }
    ol {
      list-style: none;
      margin: 0.5rem 0;
      padding: 0;
    }
    li button {
      display: flex;
      gap: 0.5rem;
      width: 100%;
      padding: 0.25rem 0.5rem;
      border: 0;
      border-radius: 0.25rem;
      background: none;
      color: inherit;
      font: inherit;
      text-align: left;
      cursor: pointer;
    }
    li.current button {
      background: var(--cs-selected);
      font-weight: 700;
    }
    .mark {
      width: 1.25rem;
      text-align: center;
    }
    .sr {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  `,
})
export class Tour implements OnDestroy {
  protected readonly state = inject(TourState);
  private readonly router = inject(Router);
  private readonly selection = inject(ProjectSelection);
  private readonly settings = inject(SETTINGS_API);
  private readonly sprints = inject(SPRINT_API);
  private readonly trains = inject(TRAINS_API);
  private readonly versions = inject(VERSIONS_API);

  private readonly url = toSignal(
    this.router.events.pipe(
      filter((e) => e instanceof NavigationEnd),
      map(() => this.router.url),
    ),
    { initialValue: this.router.url },
  );
  private readonly progress = signal<Progress | null>(null);
  /** The step the reader chose; `null` follows the first open one. */
  private readonly chosen = signal<number | null>(null);
  protected readonly steps = computed(() => {
    const progress = this.progress();
    return progress ? tourSteps(progress) : [];
  });
  protected readonly index = computed(() => this.chosen() ?? firstOpen(this.steps()));
  protected readonly step = computed(() => this.steps()[this.index()]);

  private ticks = 0;
  private follow = 0;
  private readonly stepId = computed(() => this.step()?.id);
  private reading = 0;
  private readonly timer = setInterval(() => {
    this.mark();
    if (++this.ticks % READ_EVERY === 0) void this.read();
  }, MARK_MS);

  private readonly reads: TourReads = {
    stages: async (p) => (await this.settings.stages(p)).filter((s) => !s.archived).length,
    services: async (p) => (await this.settings.services(p)).filter((s) => !s.archived),
    sprints: async (p) => (await this.sprints.get(p)).schedule.segments.length,
    trains: async (p) => (await this.trains.trains(p, { includeArchived: false })).items.length,
    versions: async (s) => (await this.versions.versions(s, { includeArchived: false })).items,
    released: async (p) =>
      (await this.versions.board(p, { includeArchived: false })).rows.some((r) =>
        r.cells.some((c) => c.latestReleased),
      ),
  };

  constructor() {
    effect(() => {
      this.url();
      untracked(() => void this.read());
    });
    effect(() => {
      this.stepId();
      untracked(() => this.show());
    });
  }

  ngOnDestroy(): void {
    clearInterval(this.timer);
    this.unmark();
  }

  protected go(index: number): void {
    this.chosen.set(index);
    this.show();
    const href = this.steps()[index]?.href;
    if (href) void this.router.navigateByUrl(href);
  }

  private async read(): Promise<void> {
    const reading = ++this.reading;
    const path = this.url().match(/^\/projects\/([^/?#]+)/)?.[1];
    const progress = await readProgress(path ?? this.selection.selected(), this.reads);
    // A later read may have answered first.
    if (reading === this.reading) this.progress.set(progress);
  }

  private show(): void {
    this.follow = FOLLOW;
    this.mark();
  }

  private mark(): void {
    const step = this.step();
    const target = step && document.querySelector(step.target);
    const marked = target?.classList.contains(MARK);
    if (!marked) {
      this.unmark();
      target?.classList.add(MARK);
    }
    // Afterwards the reader scrolls as they like.
    if (target && (!marked || this.follow > 0)) target.scrollIntoView?.({ block: 'center' });
    if (this.follow > 0) this.follow--;
  }

  private unmark(): void {
    document.querySelectorAll(`.${MARK}`).forEach((e) => e.classList.remove(MARK));
  }
}
