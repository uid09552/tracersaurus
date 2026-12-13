import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { App } from './app';
import { routes } from './app.routes';
import { provideIx } from './shell/ix';

const q = (el: Element, id: string) => el.querySelector(`[data-testid="${id}"]`);
const prop = (el: Element, name: string) => (el as unknown as Record<string, unknown>)[name];
const all = (el: Element, sel: string) => Array.from(el.querySelectorAll(sel));

describe('Cockpit shell', () => {
  beforeEach(async () => {
    await TestBed.configureTestingModule({
      imports: [App],
      providers: [provideRouter(routes), provideIx()],
    }).compileComponents();
  });

  async function render(url = '/') {
    const harness = await RouterTestingHarness.create();
    const fixture = TestBed.createComponent(App);
    await harness.navigateByUrl(url);
    fixture.detectChanges();
    await fixture.whenStable();
    return { fixture, el: fixture.nativeElement as HTMLElement, harness };
  }

  it('shows the product name in the header', async () => {
    const { el } = await render();
    expect(prop(q(el, 'app-title')!, 'name')).toBe('Tracersaurus');
  });

  it('has a side menu with the main sections, in order', async () => {
    const { el } = await render();
    const labels = all(el, '[data-testid="side-menu"] ix-menu-item').map((i) => prop(i, 'label'));
    expect(labels).toEqual(['Dashboard', 'Projects', 'Releases', 'Services']);
  });

  it('marks the menu item of the current page as active', async () => {
    const { el } = await render('/releases');
    const active = all(el, '[data-testid="side-menu"] ix-menu-item').filter(
      (i) => prop(i, 'active') === true,
    );
    expect(active.map((i) => prop(i, 'label'))).toEqual(['Releases']);
  });

  it('has a profile menu on the right with profile, settings and logout', async () => {
    const { el } = await render();
    const items = all(el, '[data-testid="profile-menu"] ix-dropdown-item');
    expect(items.map((i) => i.getAttribute('data-testid'))).toEqual([
      'menu-user-profile',
      'menu-settings',
      'menu-logout',
    ]);
    expect(items.map((i) => prop(i, 'label'))).toEqual(['User Profile', 'Settings', 'Logout']);
  });

  it('the profile menu is in the header, after the title', async () => {
    const { el } = await render();
    const header = el.querySelector('ix-application-header');
    expect(header?.contains(q(el, 'profile-menu'))).toBe(true);
    expect(header?.contains(q(el, 'side-menu'))).toBe(false);
  });

  it('profile and settings items open their pages', async () => {
    const { el, harness } = await render();
    (q(el, 'menu-user-profile') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/profile');
    (q(el, 'menu-settings') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/settings');
  });

  it('logout leads to the signed-out page', async () => {
    const { el, harness } = await render();
    (q(el, 'menu-logout') as HTMLElement).click();
    await harness.fixture.whenStable();
    expect(TestBed.inject(Router).url).toBe('/signed-out');
  });

  it('every page has a heading', async () => {
    const harness = await RouterTestingHarness.create();
    for (const [url, heading] of [
      ['/', 'Dashboard'],
      ['/projects', 'Projects'],
      ['/releases', 'Releases'],
      ['/services', 'Services'],
      ['/profile', 'User Profile'],
      ['/settings', 'Settings'],
      ['/signed-out', 'Signed out'],
    ]) {
      await harness.navigateByUrl(url);
      expect(harness.routeNativeElement?.querySelector('h1')?.textContent?.trim()).toBe(heading);
    }
  });
});
