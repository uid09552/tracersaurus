import {
  ApplicationConfig,
  inject,
  provideAppInitializer,
  provideBrowserGlobalErrorListeners,
} from '@angular/core';
import { provideRouter } from '@angular/router';

import { provideApi } from './api/api';
import { routes } from './app.routes';
import { AuthService } from './auth/auth.service';
import { provideIx } from './shell/ix';

/**
 * Sign-in runs before the first API call and before the router reads the URL:
 * on the callback route it finishes the login and rewrites the address to the
 * page the user came from; without a session it redirects to the identity provider.
 */
function provideSignIn() {
  return provideAppInitializer(async () => {
    const auth = inject(AuthService);
    const wanted = window.location.pathname + window.location.search;
    const next = await auth.start(wanted);
    if (next !== wanted) window.history.replaceState(null, '', next);
  });
}

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideRouter(routes),
    provideIx(),
    provideApi(),
    provideSignIn(),
  ],
};
