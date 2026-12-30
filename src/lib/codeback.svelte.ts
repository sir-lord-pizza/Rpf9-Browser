import { app } from './app.svelte';
import type { TreeNode } from './tree';

const MOST = 100;

// the places in the code that a link was followed from
class CodeBack {
  places = $state.raw<{ node: TreeNode; pos: number }[]>([]);

  leave(node: TreeNode, pos: number) {
    this.places = [...this.places.slice(-MOST + 1), { node, pos }];
  }

  go() {
    let { places } = this;
    let last = places[places.length - 1];
    places = places.slice(0, -1);
    while (last && !app.roots.some((r) => app.isInside(last!.node, r))) {
      last = places[places.length - 1];
      places = places.slice(0, -1);
    }
    this.places = places;
    if (last) app.openAt(last.node, { pos: last.pos });
  }
}

export const codeBack = new CodeBack();
