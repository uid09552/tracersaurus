// ESLint for the UI (task T1.10). Components come from Siemens iX only
// (DESIGN.md, ADR 0016): `@siemens/ix-angular/standalone`, never the whole
// library and never another component library.
import angular from 'angular-eslint';
import tseslint from 'typescript-eslint';

const bannedLibraries = [
  '@angular/material',
  '@angular/material/*',
  '@angular/cdk',
  '@angular/cdk/*',
  'primeng',
  'primeng/*',
  'ng-zorro-antd',
  'ng-zorro-antd/*',
  '@ng-bootstrap/*',
  'ngx-bootstrap',
  'ngx-bootstrap/*',
  '@taiga-ui/*',
  '@clr/*',
  '@coreui/*',
  '@nebular/*',
  '@progress/*',
  'devextreme-angular',
  'devextreme-angular/*',
  '@ionic/*',
  '@ngneat/*',
  'bootstrap',
];

export default tseslint.config(
  { ignores: ['dist/**', 'src/app/api/generated/**', 'node_modules/**'] },
  {
    files: ['**/*.ts'],
    extends: [...tseslint.configs.recommended, ...angular.configs.tsRecommended],
    processor: angular.processInlineTemplates,
    rules: {
      '@angular-eslint/directive-selector': [
        'error',
        { type: 'attribute', prefix: 'app', style: 'camelCase' },
      ],
      '@angular-eslint/component-selector': [
        'error',
        { type: 'element', prefix: 'app', style: 'kebab-case' },
      ],
      'no-restricted-imports': [
        'error',
        {
          paths: [
            {
              name: '@siemens/ix-angular',
              message: 'Import from @siemens/ix-angular/standalone (DESIGN.md, Imports).',
            },
          ],
          patterns: [
            {
              group: bannedLibraries,
              message: 'Components come from Siemens iX only (DESIGN.md, ADR 0016).',
            },
          ],
        },
      ],
    },
  },
  {
    files: ['**/*.html'],
    extends: [...angular.configs.templateRecommended, ...angular.configs.templateAccessibility],
  },
);
