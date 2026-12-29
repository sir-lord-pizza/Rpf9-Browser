import { defineConfig } from 'vite';

export default defineConfig({
  publicDir: false,
  ssr: { noExternal: true, target: 'node' },
  build: {
    ssr: 'mcp/server.ts',
    target: 'node20',
    outDir: 'dist/mcp',
    emptyOutDir: true,
    minify: true,
    rollupOptions: { output: { entryFileNames: 'rpf9-mcp.mjs', inlineDynamicImports: true } },
  },
});
