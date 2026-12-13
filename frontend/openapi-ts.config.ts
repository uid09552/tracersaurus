import { defineConfig } from '@hey-api/openapi-ts';

// The API client is generated from the contract and never edited or committed
// (src/app/api/generated is git-ignored). `npm run generate:api` runs before
// every build and test.
export default defineConfig({
  input: '../api/openapi.yaml',
  output: 'src/app/api/generated',
  plugins: ['@hey-api/client-fetch', '@hey-api/typescript', '@hey-api/sdk'],
});
