import { Routes } from '@angular/router';
import { Page } from './pages/page';

/** The menu order is the order of `NAV` in `shell/nav.ts`. */
export const routes: Routes = [
  { path: '', pathMatch: 'full', component: Page, title: 'Dashboard' },
  {
    path: 'projects',
    loadComponent: () => import('./pages/projects/projects').then((m) => m.Projects),
    title: 'Projects',
  },
  {
    path: 'projects/:projectId',
    loadComponent: () => import('./pages/settings/project-settings').then((m) => m.ProjectSettings),
    title: 'Project settings',
  },
  {
    path: 'projects/:projectId/services/:serviceId',
    loadComponent: () => import('./pages/settings/service-detail').then((m) => m.ServiceDetail),
    title: 'Service',
  },
  {
    path: 'projects/:projectId',
    loadChildren: () => import('./pages/versions/versions.routes').then((m) => m.routes),
  },
  { path: 'releases', component: Page, title: 'Releases' },
  { path: 'services', component: Page, title: 'Services' },
  { path: 'profile', component: Page, title: 'User Profile' },
  {
    path: 'settings',
    loadComponent: () =>
      import('./pages/settings/personal-settings').then((m) => m.PersonalSettings),
    title: 'Settings',
  },
  { path: 'auth/callback', component: Page, title: 'Signing in' },
  { path: 'signed-out', component: Page, title: 'Signed out' },
];
