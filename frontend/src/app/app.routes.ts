import { Routes } from '@angular/router';
import { Page } from './pages/page';

/** The menu order is the order of `NAV` in `shell/nav.ts`. */
export const routes: Routes = [
  { path: '', pathMatch: 'full', component: Page, title: 'Dashboard' },
  { path: 'projects', component: Page, title: 'Projects' },
  { path: 'releases', component: Page, title: 'Releases' },
  { path: 'services', component: Page, title: 'Services' },
  { path: 'profile', component: Page, title: 'User Profile' },
  { path: 'settings', component: Page, title: 'Settings' },
  { path: 'auth/callback', component: Page, title: 'Signing in' },
  { path: 'signed-out', component: Page, title: 'Signed out' },
];
