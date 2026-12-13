import { CUSTOM_ELEMENTS_SCHEMA, Component } from '@angular/core';

/**
 * Permanent and not dismissible: authorization is off (DESIGN.md, Dev mode).
 * The iX web component is used directly, like in the project switcher, to keep
 * the Angular wrapper out of the first bundle.
 */
@Component({
  selector: 'app-dev-banner',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <ix-message-bar type="warning" [persistent]="true" data-testid="dev-banner">
      Dev mode: authorization is disabled
    </ix-message-bar>
  `,
})
export class DevBanner {}
