import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { homedir } from 'node:os';
import { resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

// Keep build-machine paths out of Rust panic messages in the public module.
const paths = [homedir(), resolve('..')].map((path) => '--remap-path-prefix=' + path + '=/src');
const require = createRequire(import.meta.url);
const build = spawnSync(
  process.execPath,
  [
    require.resolve('wasm-pack/run.js'),
    'build',
    'demo',
    '--release',
    '--target',
    'web',
    '--out-name',
    'dashboard',
    '--no-pack',
    '--locked',
  ],
  {
    stdio: 'inherit',
    env: {
      ...process.env,
      CARGO_ENCODED_RUSTFLAGS: [process.env.CARGO_ENCODED_RUSTFLAGS, ...paths]
        .filter(Boolean)
        .join('\x1f'),
    },
  },
);
if (build.error) throw build.error;
if (build.status !== 0) process.exit(build.status ?? 1);

// Static hosts don't all compress .wasm responses.
const file = 'demo/pkg/dashboard_bg.wasm';
writeFileSync(file + '.gz', gzipSync(readFileSync(file)));
