import { Routes } from '@angular/router';

/**
 * Versions, the version page and the staging board (T4.6), below
 * `projects/:projectId`. One lazy group keeps the first bundle small.
 */
export const routes: Routes = [
  {
    path: 'services/:serviceId/versions',
    loadComponent: () => import('./version-list').then((m) => m.VersionList),
    title: 'Versions',
  },
  {
    path: 'versions/:versionId',
    loadComponent: () => import('./version-detail').then((m) => m.VersionDetail),
    title: 'Version',
  },
  {
    path: 'staging',
    loadComponent: () => import('./staging-board').then((m) => m.StagingBoard),
    title: 'Staging board',
  },
];
