import { provideAppInitializer } from '@angular/core';
import { addIcons } from '@siemens/ix-icons';
import {
  iconArrowRight,
  iconCalendar,
  iconCogwheel,
  iconHistory,
  iconHome,
  iconLogOut,
  iconPlus,
  iconPen,
  iconProject,
  iconRocket,
  iconSearch,
  iconUser,
} from '@siemens/ix-icons/icons';
import { defineCustomElements as defineIconElements } from '@siemens/ix-icons/loader';
import { defineCustomElements as defineIxElements } from '@siemens/ix/loader';

export const ICONS = {
  iconArrowRight,
  iconCalendar,
  iconCogwheel,
  iconHistory,
  iconHome,
  iconLogOut,
  iconPlus,
  iconPen,
  iconProject,
  iconRocket,
  iconSearch,
  iconUser,
};

/**
 * Registers the Siemens iX web components (DESIGN.md). The same two calls as
 * `IxModule.forRoot()`, without importing the module: that would put every iX
 * component wrapper into the first bundle. Components load on demand. Icons are
 * bundled one by one and never fetched at runtime, so the page makes no
 * request to another origin.
 */
export function provideIx() {
  return provideAppInitializer(() => {
    defineIconElements();
    defineIxElements();
    addIcons(ICONS);
  });
}
