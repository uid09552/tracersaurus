import { NgComponentOutlet } from '@angular/common';
import { Component, OnInit, Type, inject, signal } from '@angular/core';
import { Router, RouterOutlet } from '@angular/router';
import {
  IxApplication,
  IxApplicationHeader,
  IxAvatar,
  IxContent,
  IxDropdownItem,
  IxMenu,
  IxMenuCategory,
  IxMenuItem,
} from '@siemens/ix-angular/standalone';
import { AuthService } from './auth/auth.service';
import { SessionService } from './auth/session.service';
import { ErrorState } from './states/error-state';
import { ProjectsService } from './shell/projects.service';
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
    IxDropdownItem,
    IxMenu,
    IxMenuCategory,
    IxMenuItem,
    NgComponentOutlet,
    ErrorState,
  ],
  templateUrl: './app.html',
  styleUrl: './app.scss',
})
export class App implements OnInit {
  private readonly router = inject(Router);
  private readonly auth = inject(AuthService);
  protected readonly session = inject(SessionService);
  protected readonly projectList = inject(ProjectsService);
  protected readonly nav = NAV;

  /**
   * The iX wrappers for the switcher and the banner are loaded on demand: they
   * would push the first bundle over its size budget (angular.json).
   */
  protected readonly projectSwitcher = signal<Type<unknown> | null>(null);
  protected readonly devBanner = signal<Type<unknown> | null>(null);

  async ngOnInit(): Promise<void> {
    if (this.session.state() === 'loading') await this.session.load();
    if (this.session.state() !== 'ready') return;
    const [{ ProjectSwitcher }, { DevBanner }] = await Promise.all([
      import('./shell/project-switcher'),
      import('./shell/dev-banner'),
      this.projectList.load(),
    ]);
    this.projectSwitcher.set(ProjectSwitcher);
    if (this.session.devMode()) this.devBanner.set(DevBanner);
  }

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

  /** With login configured the identity provider ends the session and returns to the Signed-out page. */
  protected logout(): void {
    if (this.auth.enabled) {
      void this.auth.logout();
    } else {
      void this.router.navigateByUrl('/signed-out');
    }
  }
}
