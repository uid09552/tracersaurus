import { Component, inject } from '@angular/core';
import { Router, RouterOutlet } from '@angular/router';
import {
  IxApplication,
  IxApplicationHeader,
  IxAvatar,
  IxContent,
  IxDropdown,
  IxDropdownItem,
  IxMenu,
  IxMenuItem,
} from '@siemens/ix-angular/standalone';
import { NAV } from './shell/nav';

/** The cockpit: side menu on the left, header with the profile menu on the right. */
@Component({
  selector: 'app-root',
  imports: [
    RouterOutlet,
    IxApplication,
    IxApplicationHeader,
    IxAvatar,
    IxContent,
    IxDropdown,
    IxDropdownItem,
    IxMenu,
    IxMenuItem,
  ],
  templateUrl: './app.html',
  styleUrl: './app.scss',
})
export class App {
  private readonly router = inject(Router);
  protected readonly nav = NAV;

  protected isActive(path: string): boolean {
    return this.router.isActive(path, {
      paths: path === '/' ? 'exact' : 'subset',
      queryParams: 'ignored',
      fragment: 'ignored',
      matrixParams: 'ignored',
    });
  }

  protected go(path: string): void {
    void this.router.navigateByUrl(path);
  }

  /** Sign-out is a placeholder until OIDC login lands (T1.10). */
  protected logout(): void {
    void this.router.navigateByUrl('/signed-out');
  }
}
