import { Routes } from '@angular/router';
import { Page } from './pages/page';

/**
 * The menu order is the order of `NAV` in `shell/nav.ts`. The screens are in
 * `pages/pages.routes.ts`, one lazy group, to keep the first bundle small.
 */
export const routes: Routes = [
  {
    path: '',
    pathMatch: 'full',
    loadComponent: () => import('./pages/dashboard/dashboard').then((m) => m.Dashboard),
    title: 'Dashboard',
  },
  {
    path: 'services',
    loadComponent: () => import('./pages/services/services-table').then((m) => m.ServicesTable),
    title: 'Services',
  },
  { path: 'profile', component: Page, title: 'User Profile' },
  // Served by the gateway without a session (ADR 0020); the app does not call the API here.
  { path: 'signed-out', component: Page, title: 'Signed out' },
  { path: '', loadChildren: () => import('./pages/pages.routes').then((m) => m.routes) },
  // Last: what nothing above matches keeps its address (REQ-NAV-007).
  {
    path: '**',
    loadComponent: () => import('./pages/not-found').then((m) => m.NotFound),
    title: 'Page not found',
  },
];
