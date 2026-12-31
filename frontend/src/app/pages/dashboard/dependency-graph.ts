import {
  Component,
  ElementRef,
  OnChanges,
  OnDestroy,
  SimpleChanges,
  computed,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import type { Core, ElementDefinition } from 'cytoscape';
import { ApiError } from '../../api/api';
import { DEPENDENCIES_API, DependencyInfo } from '../../api/dependencies-api';
import { Icon } from './icon';
import { GraphView, buildGraph, collectDependencies, layoutGraph } from './graph.logic';
import type { TreeRoot } from './dependency-tree';

/**
 * The dependency graph of the selected service version (REQ-DSH-025 to 027),
 * drawn with Cytoscape. The library is imported on demand, the first time a
 * version is selected, so it is not part of the first bundle. The dependency
 * tree next to it is the text alternative.
 */
@Component({
  selector: 'app-dependency-graph',
  imports: [Icon],
  template: `
    <section class="graph" data-testid="dependency-graph" aria-labelledby="graph-title">
      <div class="head">
        <h2 id="graph-title">
          <app-icon name="graph" [size]="22" class="accent" /> Dependency Graph
        </h2>
        <div class="controls">
          <div role="group" aria-label="Graph view" class="views">
            <button
              type="button"
              data-testid="view-service"
              [attr.aria-pressed]="view() === 'service'"
              (click)="setView('service')"
            >
              Service View
            </button>
            <button
              type="button"
              data-testid="view-component"
              [attr.aria-pressed]="view() === 'component'"
              (click)="setView('component')"
            >
              Component View
            </button>
          </div>
          <button type="button" class="icon" aria-label="Zoom in" (click)="zoom(1.25)">
            <app-icon name="zoomIn" [size]="20" />
          </button>
          <button type="button" class="icon" aria-label="Zoom out" (click)="zoom(0.8)">
            <app-icon name="zoomOut" [size]="20" />
          </button>
          <button type="button" class="icon" aria-label="Fit the graph" (click)="fit()">
            <app-icon name="fit" [size]="20" />
          </button>
        </div>
      </div>
      @if (!root()) {
        <p data-testid="graph-hint">Select a service to see its dependency graph</p>
      }
      @if (error(); as e) {
        <p role="alert" data-testid="graph-error">{{ e.title }}</p>
        @if (e.traceId) {
          <p data-testid="graph-error-trace-id">
            Trace ID: <code>{{ e.traceId }}</code>
          </p>
        }
        <button type="button" data-testid="graph-retry" (click)="retry()">Retry</button>
      }
      <div
        #canvas
        class="canvas"
        data-testid="graph"
        role="img"
        aria-label="Dependency graph. The dependency tree lists the same dependencies as text."
        [hidden]="!root()"
        [attr.data-view]="view()"
        [attr.data-nodes]="nodeLabels()"
        [attr.data-edges]="edgeLabels()"
        [attr.data-selected]="selectedLabel()"
      ></div>
    </section>
  `,
  styles: `
    .graph {
      background: var(--cs-container);
      border-radius: 0.9rem;
      box-shadow:
        0 2px 10px rgb(20 40 80 / 8%),
        0 0 1px rgb(20 40 80 / 12%);
      padding: 1.25rem;
      color: var(--cs-heading);
      margin-bottom: 1.25rem;
    }
    h2 {
      display: flex;
      align-items: center;
      gap: 0.6rem;
      margin: 0;
      font-size: 1.15rem;
      font-weight: 700;
    }
    .accent {
      color: var(--cs-accent);
    }
    .head {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: center;
      gap: 0.75rem;
    }
    .controls {
      display: flex;
      gap: 0.5rem;
      align-items: center;
    }
    .views {
      display: flex;
      border: 1px solid var(--cs-border);
      border-radius: 0.5rem;
      overflow: hidden;
      margin-inline-end: 0.75rem;
    }
    button {
      all: unset;
      cursor: pointer;
      padding: 0.4rem 0.9rem;
      font-size: 0.85rem;
      color: var(--cs-heading);
    }
    [data-testid='graph-retry'] {
      text-decoration: underline;
      padding-inline: 0;
    }
    button.icon {
      padding: 0.35rem;
      border-radius: 0.4rem;
      display: inline-flex;
      color: var(--cs-secondary);
    }
    button.icon:hover {
      background: var(--cs-raised);
    }
    .views button[aria-pressed='true'] {
      background: #1f6fe0;
      color: #fff;
      font-weight: 500;
    }
    button:focus-visible {
      outline: 2px solid #1f6fe0;
      outline-offset: 2px;
    }
    .canvas {
      height: 22rem;
      width: 100%;
      margin-top: 0.75rem;
    }
  `,
})
export class DependencyGraph implements OnChanges, OnDestroy {
  private readonly api = inject(DEPENDENCIES_API);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly canvas = viewChild.required<ElementRef<HTMLElement>>('canvas');

  /** The selected service version, the root of the graph. */
  readonly root = input<TreeRoot>();

  protected readonly view = signal<GraphView>('service');
  protected readonly error = signal<{ title: string; traceId?: string } | null>(null);
  private readonly labels = signal<{ nodes: string[]; edges: string[]; selected: string }>({
    nodes: [],
    edges: [],
    selected: '',
  });
  protected readonly nodeLabels = computed(() => this.labels().nodes.join('|'));
  protected readonly edgeLabels = computed(() => this.labels().edges.join('|'));
  protected readonly selectedLabel = computed(() => this.labels().selected);

  private deps = new Map<string, DependencyInfo[]>();
  private cy?: Core;

  ngOnChanges(changes: SimpleChanges): void {
    const change = changes['root'];
    if (!change || change.previousValue?.id === change.currentValue?.id) return;
    void this.load(change.currentValue as TreeRoot | undefined);
  }

  ngOnDestroy(): void {
    this.cy?.destroy();
  }

  protected setView(view: GraphView): void {
    this.view.set(view);
    void this.draw();
  }

  protected retry(): void {
    void this.load(this.root());
  }

  protected zoom(factor: number): void {
    if (this.cy) this.cy.zoom({ level: this.cy.zoom() * factor, renderedPosition: this.center() });
  }

  protected fit(): void {
    this.cy?.fit(undefined, 16);
  }

  private center() {
    const el = this.canvas().nativeElement;
    return { x: el.clientWidth / 2, y: el.clientHeight / 2 };
  }

  private async load(root: TreeRoot | undefined): Promise<void> {
    this.error.set(null);
    this.deps = new Map();
    if (!root) {
      this.labels.set({ nodes: [], edges: [], selected: '' });
      this.cy?.destroy();
      this.cy = undefined;
      return;
    }
    try {
      const { deps, failure } = await collectDependencies((id) => this.api.list(id), root.id);
      if (this.root()?.id !== root.id) return; // another version was selected meanwhile
      this.deps = deps;
      if (failure) {
        const e = failure instanceof ApiError ? failure : undefined;
        this.error.set({
          title: `The graph is incomplete: ${e?.title ?? 'a request failed'}`,
          traceId: e?.traceId,
        });
      }
      await this.draw();
    } catch (e) {
      this.error.set(
        e instanceof ApiError
          ? { title: e.title, traceId: e.traceId }
          : { title: 'The graph could not be loaded.' },
      );
    }
  }

  private async draw(): Promise<void> {
    const root = this.root();
    if (!root || this.deps.size === 0) return;
    const data = buildGraph(root, this.deps, this.view());
    const label = new Map(data.nodes.map((n) => [n.id, n.label]));
    this.labels.set({
      nodes: data.nodes.map((n) => n.label).sort(),
      edges: data.edges.map((e) => `${label.get(e.source)}>${label.get(e.target)}`).sort(),
      selected: data.nodes.find((n) => n.selected)?.label ?? '',
    });
    const cytoscape = (await import('cytoscape')).default;
    if (this.root()?.id !== root.id) return;
    this.cy?.destroy();
    const elements: ElementDefinition[] = [
      ...data.nodes.map((n) => ({
        group: 'nodes' as const,
        data: {
          id: n.id,
          label: n.label,
          display: n.label.replace(/ (\S+)$/, '\nv$1'),
          kind: n.kind,
          selected: n.selected ? 1 : 0,
        },
      })),
      ...data.edges.map((e) => ({
        group: 'edges' as const,
        data: { id: e.id, source: e.source, target: e.target },
      })),
    ];
    const positions = layoutGraph(data);
    const text = this.token('--si-sys-color-text-primary', 'black');
    const accent = '#1f6fe0';
    this.cy = cytoscape({
      container: this.canvas().nativeElement,
      elements,
      minZoom: 0.3,
      maxZoom: 1,
      layout: {
        name: 'preset',
        padding: 16,
        fit: true,
        positions: (node: { id(): string }) => positions.get(node.id()) ?? { x: 0, y: 0 },
      } as never,
      style: [
        {
          selector: 'node',
          style: {
            label: 'data(display)',
            shape: 'round-rectangle',
            width: 150,
            height: 46,
            'text-wrap': 'wrap',
            'text-valign': 'center',
            'text-halign': 'center',
            'font-size': 12,
            'line-height': 1.3,
            color: text,
            'background-color': '#eaf3ff',
            'border-width': 1.5,
            'border-color': '#9cc2f5',
            'corner-radius': '10',
            'underlay-color': '#1f3a68',
            'underlay-opacity': 0.09,
            'underlay-padding': 4,
            'underlay-shape': 'round-rectangle',
          },
        },
        {
          selector: 'node[selected = 1]',
          style: { 'border-width': 3, 'border-color': accent, 'background-color': '#dcebff' },
        },
        {
          selector: 'node[kind = "package"]',
          style: { 'border-style': 'dashed', 'background-color': '#ffffff' },
        },
        {
          selector: 'edge',
          style: {
            width: 1.25,
            'curve-style': 'taxi',
            'taxi-direction': 'horizontal',
            'taxi-radius': 28,
            'taxi-turn': '50%',
            'line-color': '#b4c2d8',
            'target-arrow-color': '#b4c2d8',
            'target-arrow-shape': 'triangle',
            'arrow-scale': 0.7,
          },
        },
      ],
    });
  }

  /** A theme token as a color Cytoscape can use. */
  private token(name: string, fallback: string): string {
    return getComputedStyle(this.host.nativeElement).getPropertyValue(name).trim() || fallback;
  }
}
