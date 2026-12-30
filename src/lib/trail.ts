import { app } from './app.svelte';
import type { TreeNode } from './tree';

interface Place {
  dir: TreeNode | null;
  file: TreeNode | null;
  menu: TreeNode | null;
  mode: 'browse' | 'search';
}

// someone who holds an arrow key in a list goes past many files, and only the last one counts
const FAST = 400;

// what was open before, for the back and forward buttons of the browser and the mouse
class Trail {
  private readonly id = Math.random().toString(36).slice(2);
  private places: Place[] = [{ dir: null, file: null, menu: null, mode: 'browse' }];
  private at = 0;
  private last = 0;

  start(): () => void {
    history.replaceState({ trail: this.id, at: 0 }, '');
    const go = (e: PopStateEvent) => this.go(e.state);
    window.addEventListener('popstate', go);
    return () => window.removeEventListener('popstate', go);
  }

  note(place: Place) {
    const now = this.places[this.at];
    if ((Object.keys(place) as (keyof Place)[]).every((k) => place[k] === now[k])) return;
    const fast = Date.now() - this.last < FAST;
    this.last = Date.now();
    // the empty page at the start is no place to go back to
    const first = !this.at && !now.dir && !now.file;
    if (first || (fast && this.at)) {
      this.places[this.at] = place;
      return;
    }
    this.places.splice(++this.at, Infinity, place);
    history.pushState({ trail: this.id, at: this.at }, '');
  }

  private go(state: { trail?: string; at?: number } | null) {
    // from before the page was reloaded
    if (state?.trail !== this.id || !this.places[state.at!]) return;
    const step = state.at! < this.at ? -1 : 1;
    this.at = state.at!;
    const place = this.places[this.at];
    const isOpen = (n: TreeNode | null) => !n || app.roots.some((r) => app.isInside(n, r));
    if (isOpen(place.dir) && isOpen(place.file) && isOpen(place.menu)) {
      this.last = 0;
      app.restore(place);
    } else if (this.places[this.at + step]) history.go(step);
  }
}

export const trail = new Trail();
