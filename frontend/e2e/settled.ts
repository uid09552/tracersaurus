import type { Page } from '@playwright/test';

/**
 * Waits until dialogs and menus have finished fading in. A contrast check during the fade
 * measures half transparent colors. Endless animations (spinners) are left out.
 */
export async function settled(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const finite = document
      .getAnimations()
      .filter((a) => a.effect?.getComputedTiming().endTime !== Infinity);
    // A canceled animation (its element is gone) rejects: that is settled, too.
    await Promise.allSettled(finite.map((a) => a.finished));
  });
}
