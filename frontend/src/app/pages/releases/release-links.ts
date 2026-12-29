import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';
import type { ReleaseLink } from '../../api/generated/types.gen';
import { linkDetail, linkState, originLabel } from './release.logic';

export interface DirectedLink {
  direction: 'Upstream' | 'Downstream';
  link: ReleaseLink;
}

/**
 * The releases around one, each with state, stage and date: a list in the side panel, a table
 * under the graph (its text alternative). A name shows that release in the graph.
 */
@Component({
  selector: 'app-release-links',
  imports: [RouterLink],
  template: `
    @if (layout() === 'table') {
      <div class="scroll" tabindex="0" role="region" aria-label="Links as table">
        <table class="table" data-testid="graph-links-table">
          <thead>
            <tr>
              <th scope="col">Direction</th>
              <th scope="col">Release</th>
              <th scope="col">Project</th>
              <th scope="col">State</th>
              <th scope="col">Stage and date</th>
              <th scope="col">Origin</th>
            </tr>
          </thead>
          <tbody>
            @for (r of rows(); track r.key) {
              <tr>
                <td>{{ r.direction }}</td>
                <td>
                  <a
                    [routerLink]="[]"
                    [queryParams]="{ tab: 'graph', release: r.id }"
                    queryParamsHandling="merge"
                    >{{ r.name }}</a
                  >
                </td>
                <td>{{ r.project }}</td>
                <td>
                  <span class="state-badge state-{{ r.state.kind }}"
                    ><span aria-hidden="true">{{ r.state.symbol }}</span
                    >{{ r.state.label }}</span
                  >
                </td>
                <td>{{ r.detail || '—' }}</td>
                <td>{{ r.origin }}</td>
              </tr>
            }
          </tbody>
        </table>
      </div>
    } @else {
      <ul>
        @for (r of rows(); track r.key) {
          <li data-testid="link-row">
            <div class="what">
              <a
                [routerLink]="[]"
                [queryParams]="{ tab: 'graph', release: r.id }"
                queryParamsHandling="merge"
                >{{ r.name }}</a
              >
              <div class="weak">{{ r.project }}{{ r.detail ? ' · ' + r.detail : '' }}</div>
              <div class="weak">{{ r.origin }}</div>
            </div>
            <span class="state-badge state-{{ r.state.kind }}"
              ><span aria-hidden="true">{{ r.state.symbol }}</span
              >{{ r.state.label }}</span
            >
          </li>
        } @empty {
          <li class="weak">None</li>
        }
      </ul>
    }
  `,
  styles: `
    :host {
      display: block;
      min-width: 0;
    }
    .scroll {
      overflow-x: auto;
    }
    ul {
      margin: 0;
      padding: 0;
      list-style: none;
    }
    ul li {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: flex-start;
      gap: 8px;
      padding-block: 8px;
      border-bottom: 1px solid var(--cs-border-soft);
    }
    .what {
      flex: 1 1 8rem;
      min-width: 0;
      overflow-wrap: anywhere;
    }
    a {
      font-weight: 700;
    }
  `,
})
export class ReleaseLinks {
  readonly links = input.required<readonly DirectedLink[]>();
  readonly today = input.required<string>();
  /** The release these are around, by name: the one a downstream link waits for. */
  readonly openRelease = input.required<string>();
  readonly layout = input<'list' | 'table'>('list');

  protected readonly rows = computed(() =>
    this.links().map(({ direction, link }) => ({
      key: direction + link.serviceVersion.serviceVersionId,
      direction,
      id: link.serviceVersion.serviceVersionId,
      name: `${link.serviceVersion.serviceName} ${link.serviceVersion.version}`,
      project: link.projectName,
      state: linkState(link),
      detail: linkDetail(
        link,
        this.today(),
        direction === 'Downstream' ? this.openRelease() : undefined,
      ),
      origin: originLabel(link.sources),
    })),
  );
}
