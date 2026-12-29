import { app } from './app.svelte';
import { extract } from './extract.svelte';
import { modelExport } from './modelexport.svelte';

// a window with running work stays open, because it has the button to stop it
export function closeDialog() {
  const busy = (app.dialog === 'extract' && extract.running) || (app.dialog === 'models' && modelExport.running);
  if (!busy) app.closeDialog();
}
