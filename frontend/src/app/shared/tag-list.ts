import { Component, computed, input } from '@angular/core';
import { tagViews } from './tags';

/** The tags of a release; a tag whose value is a web address is a link (REQ-REL-007). */
@Component({
  selector: 'app-tag-list',
  template: `
    <ul class="tag-chips" aria-label="Tags">
      @for (t of views(); track t.key) {
        <li>
          @if (t.href) {
            <a class="tag-chip" [href]="t.href" target="_blank" rel="noopener noreferrer">{{
              t.label
            }}</a>
          } @else {
            <span class="tag-chip">{{ t.label }}</span>
          }
        </li>
      }
    </ul>
  `,
})
export class TagList {
  readonly tags = input.required<Record<string, string>>();
  protected readonly views = computed(() => tagViews(this.tags()));
}
