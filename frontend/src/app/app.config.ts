import { ApplicationConfig, provideBrowserGlobalErrorListeners } from '@angular/core';
import { provideRouter } from '@angular/router';

import { provideApi } from './api/api';
import { routes } from './app.routes';
import { provideIx } from './shell/ix';

// No sign-in step: the gateway runs the OIDC login before the page loads (ADR 0020).

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideRouter(routes),
    provideIx(),
    provideApi(),
  ],
};
