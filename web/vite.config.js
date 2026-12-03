import { defineConfig } from 'vitest/config';
import { viteSingleFile } from 'vite-plugin-singlefile';

// Build output goes to ../static/dist and is embedded into the Rust binary
// (constitution I: single binary, zero runtime dependencies; Node is a
// build-time only dependency). viteSingleFile inlines JS/CSS so that
// src/server.rs can keep using a single include_str!.
export default defineConfig({
  build: {
    outDir: '../static/dist',
    emptyOutDir: true,
    cssCodeSplit: false,
    reportCompressedSize: false,
  },
  plugins: [viteSingleFile()],
  test: {
    environment: 'node',
    include: ['src/**/*.test.js'],
  },
});
