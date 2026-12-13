// T0.9: the built page must not load fonts or icons from another origin.
// Run after `ng build`: node --test tests/
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

const out = new URL('../dist/frontend/browser/', import.meta.url).pathname;
const read = (name) => readFileSync(join(out, name), 'utf8');
const external = /(?:src|href)\s*=\s*["']https?:\/\/|url\(\s*["']?https?:\/\/|@import\s+["']?https?:\/\//;
const stylesheets = () => readdirSync(out).filter((f) => f.endsWith('.css'));

test('index.html makes no external requests', () => {
  assert.doesNotMatch(read('index.html'), external);
});

test('stylesheets make no external requests', () => {
  assert.ok(stylesheets().length > 0, 'no stylesheet in the build output');
  for (const css of stylesheets()) {
    assert.doesNotMatch(read(css), external, css);
  }
});

test('every font file a stylesheet references is shipped', () => {
  // Siemens iX falls back to system fonts and ships none; any font a later
  // change adds must be shipped with the build, never loaded from elsewhere.
  const urls = stylesheets().flatMap((css) =>
    [...read(css).matchAll(/url\(\s*["']?([^"')]+\.(?:woff2?|ttf|otf))["']?\s*\)/g)].map((m) => m[1]),
  );
  for (const url of urls) {
    assert.ok(existsSync(join(out, url.replace(/^\.?\//, ''))), url);
  }
});

test('the build loads no script from another origin', () => {
  assert.doesNotMatch(read('index.html'), /<script[^>]+src\s*=\s*["']https?:\/\//);
});
