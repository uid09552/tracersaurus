import { defineConfig, devices } from '@playwright/test';

// End-to-end tests against the built UI. The API and the identity provider are
// answered by the tests themselves (e2e/mock-backend.ts), so no server is needed.
export default defineConfig({
  testDir: 'e2e',
  fullyParallel: true,
  retries: 0,
  reporter: [['list']],
  use: { baseURL: 'http://localhost:4300', trace: 'off' },
  webServer: {
    command: 'node scripts/serve-dist.mjs 4300',
    url: 'http://localhost:4300',
    reuseExistingServer: false,
  },
  projects: [
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        // CI installs the matching browser (`npx playwright install chromium`).
        // Where only another Chromium exists, point this variable at it.
        launchOptions: {
          executablePath: process.env['PLAYWRIGHT_CHROMIUM_EXECUTABLE'] || undefined,
        },
      },
    },
  ],
});
