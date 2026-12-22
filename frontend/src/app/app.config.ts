import { ApplicationConfig, provideBrowserGlobalErrorListeners } from '@angular/core';
import { RouteReuseStrategy, provideRouter } from '@angular/router';

import { provideApi } from './api/api';
import { provideCommandSearchApi } from './api/command-search-api';
import { routes } from './app.routes';
import { provideIx } from './shell/ix';
import { PageReuse } from './shell/page-reuse';

// No sign-in step: the gateway runs the OIDC login before the page loads (ADR 0020).

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideRouter(routes),
    { provide: RouteReuseStrategy, useClass: PageReuse },
    provideIx(),
    provideApi(),
    provideCommandSearchApi(),
  ],
};
