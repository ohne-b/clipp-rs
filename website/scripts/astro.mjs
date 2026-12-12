import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';

// Use the local CLI with telemetry off on all platforms.
process.env.ASTRO_TELEMETRY_DISABLED = '1';
const require = createRequire(import.meta.url);
const root = dirname(require.resolve('astro/package.json'));
await import(pathToFileURL(join(root, 'bin/astro.mjs')).href);
