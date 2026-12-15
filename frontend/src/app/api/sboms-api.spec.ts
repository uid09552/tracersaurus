import { describe, expect, it } from 'vitest';
import { mediaTypeOf } from './sboms-api';

describe('mediaTypeOf', () => {
  it('sends CycloneDX documents as CycloneDX', () => {
    expect(mediaTypeOf('bom.json', '{"bomFormat":"CycloneDX"}')).toBe(
      'application/vnd.cyclonedx+json',
    );
  });

  it('recognises SPDX by its version field or its file name', () => {
    expect(mediaTypeOf('bom.json', '{"spdxVersion":"SPDX-2.3"}')).toBe('application/spdx+json');
    expect(mediaTypeOf('app.spdx.json', '{}')).toBe('application/spdx+json');
  });
});
