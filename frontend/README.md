# Frontend

This project was generated using [Angular CLI](https://github.com/angular/angular-cli) version 21.2.8.

## Development server

To start a local development server, run:

```bash
ng serve
```

Once the server is running, open your browser and navigate to `http://localhost:4200/`. The application will automatically reload whenever you modify any of the source files.

## Code scaffolding

Angular CLI includes powerful code scaffolding tools. To generate a new component, run:

```bash
ng generate component component-name
```

For a complete list of available schematics (such as `components`, `directives`, or `pipes`), run:

```bash
ng generate --help
```

## Building

To build the project run:

```bash
ng build
```

This will compile your project and store the build artifacts in the `dist/` directory. By default, the production build optimizes your application for performance and speed.

## Running unit tests

To execute unit tests with the [Vitest](https://vitest.dev/) test runner, use the following command:

```bash
ng test
```

## API client

The TypeScript client is generated from `../api/openapi.yaml` (`npm run generate:api`, config in `openapi-ts.config.ts`) into `src/app/api/generated`. The folder is git-ignored and never edited; `npm start`, `npm run build` and `npm test` generate it first. The Docker build gets the contract as a named build context: `docker build --build-context api=api -t tracersaurus-ui frontend`.

## Sign-in

The gateway (APISIX) signs the user in ([ADR 0020](../docs/decisions/0020-gateway-oidc-login.md)): it runs the authorization code flow as a confidential client, keeps the session in an `HttpOnly` cookie and adds the access token to every `/api` request. The UI holds no token. It sends the header `X-Tracersaurus-CSRF: 1` on every API request (the gateway refuses session writes without it), reloads the page once on a 401 so the gateway starts a new sign-in (at most once a minute, then it shows the error state), and signs out by navigating to `/logout`. Against a dev-mode server (`make dev`) there is no gateway and no login; the UI shows a permanent dev-mode banner.

## Checks

* `npm run lint`: ESLint, with the UI-library ban (`tests/eslint-ban.test.mjs`).
* `npm run test:ci`: unit tests.
* `npm run e2e`: Playwright against the built UI. The API and the identity provider are answered by the tests (`e2e/mock-backend.ts`). Install the browser once with `npx playwright install chromium`, or set `PLAYWRIGHT_CHROMIUM_EXECUTABLE` to another Chromium. Every shell state also runs axe (WCAG 2.2 AA).

## Additional Resources

For more information on using the Angular CLI, including detailed command references, visit the [Angular CLI Overview and Command Reference](https://angular.dev/tools/cli) page.
