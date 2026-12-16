import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  Input,
  OnChanges,
  SimpleChanges,
  inject,
  signal,
} from '@angular/core';
import { ApiError } from '../../api/api';
import { DEPENDENCIES_API, provideDependenciesApi } from '../../api/dependencies-api';
import { TreeNode, collapse, insertChildren, nodeFrom } from './dependency-tree.logic';

export interface TreeRoot {
  id: string;
  label: string;
}

/**
 * The dependency tree of the selected service version (REQ-DSH-009 to 012).
 * Each node expands one level at a time, from `listDependencies`.
 */
@Component({
  selector: 'app-dependency-tree',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideDependenciesApi()],
  template: `
    <section class="tree" data-testid="dependency-tree" aria-labelledby="tree-title">
      <h2 class="ix-text-h2" id="tree-title">Dependencies</h2>
      @if (!root) {
        <p data-testid="tree-hint">Select a service to see its dependencies</p>
      } @else if (rootError(); as e) {
        <p role="alert" data-testid="tree-error">{{ e.title }}</p>
        @if (e.traceId) {
          <p data-testid="tree-error-trace-id">
            Trace ID: <code>{{ e.traceId }}</code>
          </p>
        }
      } @else if (loaded() && nodes().length <= 1) {
        <ix-empty-state data-testid="tree-empty" header="No dependencies"></ix-empty-state>
      } @else {
        <ul class="nodes">
          @for (n of nodes(); track n.key) {
            <li
              data-testid="tree-node"
              [attr.data-label]="n.label"
              [attr.data-depth]="n.depth"
              [attr.data-cycle]="n.cycle"
              [attr.data-kind]="n.kind"
              [style.--depth]="n.depth"
            >
              @if (n.expandable) {
                <button
                  type="button"
                  data-testid="tree-toggle"
                  [attr.aria-expanded]="n.expanded"
                  [attr.aria-label]="(n.expanded ? 'Collapse ' : 'Expand ') + n.label"
                  (click)="toggle(n)"
                >
                  {{ n.expanded ? '▾' : '▸' }}
                </button>
              } @else {
                <span class="spacer"></span>
              }
              <span>{{ n.label }}</span>
              @if (n.origin) {
                <span class="origin" data-testid="tree-origin">{{ n.origin }}</span>
              }
              @if (n.resolved) {
                <span
                  class="origin"
                  data-testid="tree-resolved"
                  title="A package that is a registered service version"
                  >service</span
                >
              }
              @if (n.unresolved) {
                <span
                  class="origin"
                  data-testid="tree-unresolved"
                  title="Looks like one of your services, but matches no single service version"
                  >unresolved</span
                >
              }
              @if (n.cycle) {
                <em>already shown</em>
              }
            </li>
          }
        </ul>
        @if (nodeError(); as e) {
          <p role="alert" data-testid="tree-node-error">
            {{ e.title }}
            @if (e.traceId) {
              <span>
                Trace ID: <code>{{ e.traceId }}</code></span
              >
            }
          </p>
        }
      }
    </section>
  `,
  styles: `
    .tree {
      margin-block: var(--theme-space-4, 1rem);
    }
    .nodes {
      list-style: none;
      margin: 0;
      padding: 0;
    }
    li {
      display: flex;
      align-items: center;
      gap: var(--theme-space-2, 0.5rem);
      padding-block: var(--theme-space-1, 0.25rem);
      padding-inline-start: calc(var(--depth, 0) * 1.5rem);
    }
    button {
      all: unset;
      cursor: pointer;
      width: 1.5rem;
      text-align: center;
    }
    button:focus-visible {
      outline: 2px solid var(--theme-color-primary);
    }
    .spacer {
      display: inline-block;
      width: 1.5rem;
    }
    .origin {
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-border-radius-s, 4px);
      padding-inline: var(--theme-space-2, 0.5rem);
      font-size: var(--theme-font-size-small, 0.875rem);
    }
  `,
})
export class DependencyTree implements OnChanges {
  private readonly api = inject(DEPENDENCIES_API);

  /** The selected service version, the root of the tree. */
  @Input() root?: TreeRoot;

  protected readonly nodes = signal<TreeNode[]>([]);
  protected readonly loaded = signal(false);
  protected readonly rootError = signal<{ title: string; traceId?: string } | null>(null);
  protected readonly nodeError = signal<{ title: string; traceId?: string } | null>(null);

  ngOnChanges(changes: SimpleChanges): void {
    const change = changes['root'];
    if (!change || change.previousValue?.id === change.currentValue?.id) return;
    void this.loadRoot(change.currentValue as TreeRoot | undefined);
  }

  protected async toggle(node: TreeNode): Promise<void> {
    if (node.expanded) {
      this.nodes.update((list) => collapse(list, node.key));
      return;
    }
    this.nodeError.set(null);
    const owner = node.kind === 'service' ? node.refId : node.ownerVersionId;
    try {
      const items =
        node.kind === 'service'
          ? await this.api.list(node.refId)
          : await this.api.list(node.ownerVersionId, node.refId);
      const children = items.map((d) => nodeFrom(d, owner, node.path, node.depth + 1, node.key));
      this.nodes.update((list) => insertChildren(list, node.key, children));
    } catch (error) {
      this.nodeError.set(failureOf(error));
    }
  }

  private async loadRoot(root: TreeRoot | undefined): Promise<void> {
    this.nodes.set([]);
    this.loaded.set(false);
    this.rootError.set(null);
    this.nodeError.set(null);
    if (!root) return;
    try {
      const items = await this.api.list(root.id);
      if (this.root?.id !== root.id) return; // another version was selected meanwhile
      const top: TreeNode = {
        key: 'root',
        label: root.label,
        kind: 'service',
        refId: root.id,
        ownerVersionId: root.id,
        depth: 0,
        path: [root.id],
        expandable: false,
        cycle: false,
        expanded: true,
        resolved: false,
        unresolved: false,
      };
      this.nodes.set([top, ...items.map((d) => nodeFrom(d, root.id, [root.id], 1, 'root'))]);
    } catch (error) {
      if (this.root?.id === root.id) this.rootError.set(failureOf(error));
    } finally {
      if (this.root?.id === root.id) this.loaded.set(true);
    }
  }
}

function failureOf(error: unknown): { title: string; traceId?: string } {
  if (error instanceof ApiError) return { title: error.title, traceId: error.traceId };
  return { title: 'The dependencies could not be loaded.' };
}
