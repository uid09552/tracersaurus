import { Routes } from '@angular/router';

/**
 * The screens that load on demand. One lazy group keeps the first bundle small
 * (budget 1 MB): the app shell only needs the placeholders and this entry.
 * More specific paths come first.
 */
export const routes: Routes = [
  {
    path: 'projects',
    loadComponent: () => import('./projects/projects').then((m) => m.Projects),
    title: 'Projects',
  },
  {
    path: 'projects/:projectId/services/:serviceId/versions',
    loadComponent: () => import('./versions/version-list').then((m) => m.VersionList),
    title: 'Versions',
  },
  {
    path: 'projects/:projectId/services/:serviceId',
    loadComponent: () => import('./settings/service-detail').then((m) => m.ServiceDetail),
    title: 'Service',
  },
  {
    path: 'projects/:projectId/versions/:versionId',
    loadComponent: () => import('./versions/version-detail').then((m) => m.VersionDetail),
    title: 'Version',
  },
  {
    path: 'projects/:projectId/trains/:trainId',
    loadComponent: () => import('./trains/train-page').then((m) => m.TrainPage),
    title: 'Release train',
  },
  {
    path: 'projects/:projectId/trains',
    loadComponent: () => import('./trains/train-list').then((m) => m.TrainList),
    title: 'Release trains',
  },
  {
    path: 'projects/:projectId/staging',
    loadComponent: () => import('./versions/staging-board').then((m) => m.StagingBoard),
    title: 'Staging board',
  },
  {
    path: 'projects/:projectId',
    loadComponent: () => import('./settings/project-settings').then((m) => m.ProjectSettings),
    title: 'Project settings',
  },
  {
    path: 'search',
    loadComponent: () => import('./packages/package-search').then((m) => m.PackageSearch),
    title: 'Search',
  },
  {
    path: 'calendar',
    loadComponent: () => import('./releases/schedule-calendar').then((m) => m.ScheduleCalendar),
    title: 'Calendar',
  },
  {
    path: 'releases',
    loadComponent: () => import('./releases/schedule-table').then((m) => m.ScheduleTable),
    title: 'Releases',
  },
  {
    path: 'audit',
    loadComponent: () => import('./audit/audit-log').then((m) => m.AuditLog),
    title: 'Audit log',
  },
  {
    path: 'settings',
    loadComponent: () => import('./settings/personal-settings').then((m) => m.PersonalSettings),
    title: 'Settings',
  },
];
