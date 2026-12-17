import { ICONS } from './ix';
import { NAV } from './nav';

describe('registered iX icons', () => {
  // addIcons registers `iconLogOut` under the name `log-out`.
  const names = Object.keys(ICONS).map((key) =>
    key
      .replace(/^icon/, '')
      .replace(/(?<!^)([A-Z])/g, '-$1')
      .toLowerCase(),
  );

  for (const item of NAV) {
    it(`has the icon of the menu item ${item.label}`, () => {
      expect(names).toContain(item.icon);
    });
  }
});
