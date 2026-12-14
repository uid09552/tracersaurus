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
import { GraphView, buildGraph, collectDependencies } from './graph.logic';
import type { TreeRoot } from './dependency-tree';

/**
 * The dependency graph of the selected service version (REQ-DSH-025 to 027),
 * drawn with Cytoscape. The library is imported on demand, the first time a
 * version is selected, so it is not part of the first bundle. The dependency
 * tree next to it is the text alternative.
 */
@Component({
  selector: 'app-dependency-graph',
  template: `
    <section class="graph" data-testid="dependency-graph" aria-labelledby="graph-title">
      <div class="head">
        <h2 class="ix-text-h2" id="graph-title">Dependency graph</h2>
        <div class="controls">
          <div role="group" aria-label="Graph view" class="views">
            <button
              type="button"
              data-testid="view-service"
              [attr.aria-pressed]="view() === 'service'"
              (click)="setView('service')"
            >
              Service view
            </button>
            <button
              type="button"
              data-testid="view-component"
              [attr.aria-pressed]="view() === 'component'"
              (click)="setView('component')"
            >
              Component view
            </button>
          </div>
          <button type="button" aria-label="Zoom in" (click)="zoom(1.25)">+</button>
          <button type="button" aria-label="Zoom out" (click)="zoom(0.8)">−</button>
          <button type="button" aria-label="Fit the graph" (click)="fit()">Fit</button>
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
    .head {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
    }
    .controls {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
      align-items: center;
    }
    .views {
      display: flex;
    }
    button {
      all: unset;
      cursor: pointer;
      padding: var(--theme-space-1, 0.25rem) var(--theme-space-3, 0.75rem);
      border: 1px solid var(--si-sys-color-border-3);
    }
    button[aria-pressed='true'] {
      background: var(--si-sys-color-background-2);
      font-weight: bold;
    }
    button:focus-visible {
      outline: 2px solid var(--si-sys-color-text-primary);
    }
    .canvas {
      height: 22rem;
      width: 100%;
      border: 1px solid var(--si-sys-color-border-3);
      margin-top: var(--theme-space-3, 0.75rem);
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
      const deps = await collectDependencies((id) => this.api.list(id), root.id);
      if (this.root()?.id !== root.id) return; // another version was selected meanwhile
      this.deps = deps;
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
        data: { id: n.id, label: n.label, kind: n.kind, selected: n.selected ? 1 : 0 },
      })),
      ...data.edges.map((e) => ({
        group: 'edges' as const,
        data: { id: e.id, source: e.source, target: e.target },
      })),
    ];
    const text = this.token('--si-sys-color-text-primary', 'black');
    const border = this.token('--si-sys-color-border-3', 'gray');
    const accent = this.token('--si-ref-color-data-deep-blue-700', 'blue');
    this.cy = cytoscape({
      container: this.canvas().nativeElement,
      elements,
      minZoom: 0.3,
      maxZoom: 2,
      layout: {
        name: 'breadthfirst',
        directed: true,
        roots: [`sv:${root.id}`],
        padding: 16,
        spacingFactor: 1.2,
      },
      style: [
        {
          selector: 'node',
          style: {
            label: 'data(label)',
            shape: 'round-rectangle',
            width: 'label',
            height: 'label',
            padding: '10px',
            'text-valign': 'center',
            'text-halign': 'center',
            'font-size': 12,
            color: text,
            'background-color': this.token('--si-sys-color-background-1', 'white'),
            'border-width': 1,
            'border-color': border,
          },
        },
        { selector: 'node[selected = 1]', style: { 'border-width': 3, 'border-color': accent } },
        { selector: 'node[kind = "package"]', style: { 'border-style': 'dashed' } },
        {
          selector: 'edge',
          style: {
            width: 1.5,
            'curve-style': 'bezier',
            'line-color': border,
            'target-arrow-color': border,
            'target-arrow-shape': 'triangle',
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
