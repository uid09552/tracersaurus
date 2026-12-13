// The UI-library ban (DESIGN.md, task T1.10): ESLint rejects a component
// library other than Siemens iX, and the whole-library iX import, and accepts
// the standalone iX import. The code is linted as if it lived in src/app.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ESLint } from 'eslint';

const eslint = new ESLint({ overrideConfigFile: 'eslint.config.mjs' });

async function banned(code) {
  const [result] = await eslint.lintText(code, { filePath: 'src/app/fixture.ts' });
  return result.messages.filter((m) => m.ruleId === 'no-restricted-imports').length;
}

test('rejects another component library', async () => {
  assert.equal(
    await banned(
      "import { MatButton } from '@angular/material/button';\nexport const x = MatButton;\n",
    ),
    1,
  );
});

test('rejects the Angular CDK, PrimeNG and ng-zorro too', async () => {
  for (const lib of ['@angular/cdk/overlay', 'primeng/button', 'ng-zorro-antd/button']) {
    assert.equal(await banned(`import * as lib from '${lib}';\nexport const x = lib;\n`), 1, lib);
  }
});

test('rejects the whole-library iX import', async () => {
  assert.equal(
    await banned("import { IxModule } from '@siemens/ix-angular';\nexport const x = IxModule;\n"),
    1,
  );
});

test('accepts the standalone iX import', async () => {
  assert.equal(
    await banned(
      "import { IxButton } from '@siemens/ix-angular/standalone';\nexport const x = IxButton;\n",
    ),
    0,
  );
});
