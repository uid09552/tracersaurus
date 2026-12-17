import { CUSTOM_ELEMENTS_SCHEMA, Component, computed, effect, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router } from '@angular/router';
import { ApiError } from '../../api/api';
import { ErrorState } from '../../states/error-state';
import { FlowGraph } from './flow-graph';
import {
  DEPENDENCIES_API,
  SCHEDULE_API,
  loadExplore,
  provideDependenciesApi,
  provideScheduleApi,
} from './explore-api';
import {
  MONTHS,
  buildGraph,
  detailsOf,
  monthsOf,
  rangeFor,
  type ExploreData,
  type GraphNode,
  type Months,
  type NodeKind,
} from './explore.logic';

const KIND_LABEL: Record<NodeKind, string> = {
  release: 'Release',
  stage: 'Stage',
  service: 'Service',
  'sub-service': 'Sub-service',
  component: 'Component',
};

/**
 * The explore tab of the search page (REQ-PKG-006, REQ-PKG-007): releases of the
 * last 3, 6 or 12 months, their services with version, the stages of those, and
 * the dependencies below them.
 */
@Component({
  selector: 'app-explore',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideScheduleApi(), provideDependenciesApi()],
  imports: [FlowGraph, ErrorState],
  template: `
    <div class="bar">
      <div class="ranges" role="group" aria-label="Time range">
        @for (m of ranges; track m) {
          <button
            type="button"
            [attr.data-testid]="'explore-range-' + m"
            [attr.aria-pressed]="months() === m"
            (click)="setMonths(m)"
          >
            {{ m }} months
          </button>
        }
      </div>
      <ul class="legend" aria-label="Legend">
        @for (k of kinds; track k) {
          <li>
            <span
              class="dot"
              aria-hidden="true"
              [style.background]="'var(--explore-' + k + ')'"
            ></span
            >{{ kindLabel[k] }}
          </li>
        }
      </ul>
    </div>

    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else if (data(); as d) {
      @if (d.releases.length === 0) {
        <ix-empty-state
          data-testid="explore-empty"
          header="No releases in this time range"
          subHeader="No release train ran in this period. Choose a longer range."
        ></ix-empty-state>
      } @else {
        @if (truncated()) {
          <p class="soft" role="status" data-testid="explore-truncated">
            The graph is incomplete: this range holds more than can be shown at once. Choose a
            shorter range.
          </p>
        }
        <div class="stage" [class.with-details]="selectedNode()">
          @if (selectedNode(); as n) {
            <aside data-testid="explore-details" aria-live="polite">
              <p class="soft">{{ kindLabel[n.kind] }}</p>
              <h2 class="ix-text-h3">{{ n.label }}</h2>
              @if (details().length > 0) {
                <dl>
                  @for (row of details(); track $index) {
                    <dt>{{ row.term }}</dt>
                    <dd>{{ row.value }}</dd>
                  }
                </dl>
              }
              @if (connections(n).length > 0) {
                <h3>Connected to</h3>
                <ul>
                  @for (c of connections(n); track c.id) {
                    <li>
                      {{ c.label }} <span class="soft">({{ kindLabel[c.kind] }})</span>
                    </li>
                  }
                </ul>
              }
              @if (expandLabel(n); as text) {
                <ix-button data-testid="explore-expand" [disabled]="busy()" (click)="toggle(n)">{{
                  text
                }}</ix-button>
              }
              @if (message(); as text) {
                <p role="status">{{ text }}</p>
              }
              @if (n.href) {
                <a [href]="n.href" (click)="go($event, n.href)">Open</a>
              }
              <ix-button
                variant="secondary"
                data-testid="explore-close"
                (click)="selectedId.set(null)"
                >Close</ix-button
              >
            </aside>
          }
          <app-flow-graph
            label="Releases, services, stages and dependencies. The same data is in the table below."
            [graph]="graph()"
            [selected]="selectedId()"
            (pick)="selectedId.set($event)"
          />
        </div>
        <details>
          <summary data-testid="explore-as-table">Show as table</summary>
          <table class="table">
            <caption class="visually-hidden">
              Nodes of the graph and what they connect to
            </caption>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Type</th>
                <th scope="col">Connected to</th>
              </tr>
            </thead>
            <tbody>
              @for (n of graph().nodes; track n.id) {
                <tr data-testid="explore-row">
                  <td>
                    <button type="button" class="name" (click)="selectedId.set(n.id)">
                      {{ n.label }}
                    </button>
                  </td>
                  <td>{{ kindLabel[n.kind] }}</td>
                  <td>{{ names(n) }}</td>
                </tr>
              }
            </tbody>
          </table>
        </details>
      }
    } @else {
      <p class="soft" role="status">Loading…</p>
    }
  `,
  styles: `
    :host {
      display: block;
      --explore-release: var(--si-ref-color-data-deep-blue-700);
      --explore-service: var(--si-ref-color-data-turquoise-700);
      --explore-sub-service: var(--si-ref-color-data-purple-500);
      --explore-stage: var(--si-ref-color-data-orange-500);
      --explore-component: var(--si-ref-color-data-green-500);
    }
    .bar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-4, 1rem);
    }
    .ranges {
      display: flex;
      gap: var(--theme-space-1, 0.25rem);
    }
    .ranges button {
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      color: inherit;
      font: inherit;
      font-weight: 600;
      cursor: pointer;
    }
    .ranges button[aria-pressed='true'] {
      border-color: transparent;
      background: var(--si-sys-color-background-accent);
      color: var(--si-sys-color-text-on-accent);
    }
    .ranges button:focus-visible {
      outline: 2px solid var(--si-sys-color-border-accent);
      outline-offset: 2px;
    }
    .legend {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-4, 1rem);
      margin: 0;
      padding: 0;
      list-style: none;
    }
    .legend li {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
    }
    .dot {
      width: 0.75rem;
      height: 0.75rem;
      border-radius: 50%;
    }
    .stage {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: var(--theme-space-3, 0.75rem);
      align-items: start;
    }
    .stage.with-details {
      grid-template-columns: 19rem minmax(0, 1fr);
    }
    @media (max-width: 64rem) {
      .stage.with-details {
        grid-template-columns: minmax(0, 1fr);
      }
    }
    aside {
      display: flex;
      flex-direction: column;
      align-items: flex-start;
      gap: var(--theme-space-3, 0.75rem);
      padding: var(--theme-space-4, 1rem);
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
      overflow-wrap: anywhere;
    }
    aside h2,
    aside h3,
    aside p,
    aside ul {
      margin: 0;
    }
    dl {
      margin: 0;
    }
    dt {
      color: var(--si-sys-color-text-weak);
    }
    dd {
      margin: 0 0 var(--theme-space-2, 0.5rem);
    }
    aside h3 {
      font-size: inherit;
      font-weight: 600;
    }
    aside ul {
      padding-inline-start: var(--theme-space-4, 1rem);
      max-height: 16rem;
      overflow-y: auto;
    }
    details {
      margin-block: var(--theme-space-4, 1rem);
    }
    summary {
      cursor: pointer;
    }
    .name {
      all: unset;
      cursor: pointer;
      color: var(--si-sys-color-text-accent);
    }
    .name:focus-visible {
      outline: 2px solid var(--si-sys-color-border-accent);
    }
    .soft {
      color: var(--si-sys-color-text-weak);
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
export class Explore {
  private readonly schedule = inject(SCHEDULE_API);
  private readonly deps = inject(DEPENDENCIES_API);
  private readonly router = inject(Router);
  private readonly params = toSignal(inject(ActivatedRoute).queryParamMap, { requireSync: true });

  protected readonly ranges = MONTHS;
  protected readonly kinds = Object.keys(KIND_LABEL) as NodeKind[];
  protected readonly kindLabel = KIND_LABEL;
  protected readonly months = computed(() => monthsOf(this.params().get('months')));
  protected readonly data = signal<ExploreData | null>(null);
  protected readonly truncated = signal(false);
  protected readonly error = signal<ApiError | null>(null);
  protected readonly expanded = signal<ReadonlySet<string>>(new Set());
  protected readonly selectedId = signal<string | null>(null);
  protected readonly busy = signal(false);
  protected readonly message = signal('');

  protected readonly graph = computed(() => {
    const d = this.data();
    return d ? buildGraph(d, this.expanded()) : { nodes: [], links: [] };
  });
  protected readonly selectedNode = computed(() =>
    this.graph().nodes.find((n) => n.id === this.selectedId()),
  );
  protected readonly details = computed(() => {
    const node = this.selectedNode();
    const data = this.data();
    return node && data ? detailsOf(node, data) : [];
  });

  constructor() {
    effect((onCleanup) => {
      const range = rangeFor(this.months(), new Date().toISOString().slice(0, 10));
      let stale = false;
      onCleanup(() => (stale = true));
      this.data.set(null);
      this.error.set(null);
      this.expanded.set(new Set());
      this.selectedId.set(null);
      loadExplore(range, this.schedule, (id) => this.deps.list(id)).then(
        (result) => {
          if (stale) return;
          this.truncated.set(result.truncated);
          this.data.set(result.data);
        },
        (e: unknown) => {
          if (!stale) this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
        },
      );
    });
  }

  protected setMonths(months: Months): void {
    void this.router.navigate([], {
      queryParams: { months: months === 3 ? null : months },
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  protected connections(node: GraphNode): GraphNode[] {
    const { nodes, links } = this.graph();
    const ids = new Set(
      links.flatMap((l) =>
        l.source === node.id ? [l.target] : l.target === node.id ? [l.source] : [],
      ),
    );
    return nodes.filter((n) => ids.has(n.id));
  }

  protected names(node: GraphNode): string {
    return this.connections(node)
      .map((n) => n.label)
      .join(', ');
  }

  protected expandLabel(node: GraphNode): string {
    const open = this.expanded().has(node.id);
    if (node.kind === 'service' || node.kind === 'sub-service') {
      return open ? 'Hide components' : 'Show components';
    }
    if (node.kind === 'component') return open ? 'Hide sub-components' : 'Show sub-components';
    return '';
  }

  protected async toggle(node: GraphNode): Promise<void> {
    this.message.set('');
    if (this.expanded().has(node.id)) {
      this.expanded.update((all) => new Set([...all].filter((id) => id !== node.id)));
      return;
    }
    const data = this.data();
    if (!data || !node.versionId) return;
    const [cache, key] = node.packageId
      ? [data.children, node.packageId]
      : [data.dependencies, node.versionId];
    let found = cache.get(key);
    if (!found) {
      this.busy.set(true);
      try {
        found = await this.deps.list(node.versionId, node.packageId);
      } catch (e) {
        this.message.set(e instanceof ApiError ? e.title : 'Request failed');
        return;
      } finally {
        this.busy.set(false);
      }
      // A new object, so the graph is rebuilt with what was just loaded.
      const next = {
        ...data,
        dependencies: new Map(data.dependencies),
        children: new Map(data.children),
      };
      (node.packageId ? next.children : next.dependencies).set(key, found);
      this.data.set(next);
    }
    if (!found.some((d) => d.target.kind === 'package'))
      this.message.set('No components recorded.');
    this.expanded.update((all) => new Set([...all, node.id]));
  }

  protected go(event: Event, href: string): void {
    event.preventDefault();
    void this.router.navigateByUrl(href);
  }
}
