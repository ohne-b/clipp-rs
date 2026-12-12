import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://ohne-b.github.io',
  base: '/clipp-rs/',
  output: 'static',
  build: { format: 'file' },
  devToolbar: { enabled: false },
  server: { host: '127.0.0.1', port: 4322 },
  vite: { server: { fs: { allow: ['.', '../assets'] } } },
});
