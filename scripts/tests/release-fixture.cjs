// Offline responses for the GitHub CLI and checkout queried by sign-release.ps1.
const fs = require('node:fs');
const cp = require('node:child_process');
const { syncBuiltinESMExports } = require('node:module');
const original = cp.execFileSync;
cp.execFileSync = function (bin, args, options) {
  const fixture = JSON.parse(fs.readFileSync(process.env.CLIPP_TEST_VALIDATION));
  const { commit, version, run, archive, zip, dirty } = fixture;
  if (bin === 'git' && args[0] === 'rev-parse') return commit;
  if (bin === 'git' && args[0] === 'status') return dirty || '';
  if (bin === 'cargo' && args[0] === 'metadata') return JSON.stringify({ workspace_members: ['fixture'], packages: [{ id: 'fixture', version }] });
  if (bin !== 'gh') return original.call(this, bin, args, options);
  const prefix = 'repos/ohne-b/clipp-rs/';
  if (args[0] !== 'api' || args[1] !== '--hostname' || args[2] !== 'github.com' || !args[3].startsWith(prefix))
    throw Error('Unexpected GitHub command in offline signing test');
  const path = args[3].slice(prefix.length);
  if (path === 'git/ref/heads/main') return JSON.stringify({ object: { sha: commit } });
  if (path === `actions/workflows/validation.yml/runs?branch=main&head_sha=${commit}&per_page=100&page=1`) return JSON.stringify([run]);
  if (path === `actions/runs/${run.id}/artifacts?per_page=100&page=1`) return JSON.stringify([archive]);
  if (path === 'releases?per_page=100&page=1' || path === 'git/matching-refs/tags/v' + version) return '[]';
  if (path === `actions/artifacts/${archive.id}/zip`) {
    fs.writeFileSync(options.stdio[1], fs.readFileSync(zip));
    if (fixture.supersede) {
      fixture.run.run_attempt++;
      fs.writeFileSync(process.env.CLIPP_TEST_VALIDATION, JSON.stringify(fixture));
    }
    return;
  }
  throw Error('Unexpected GitHub API read in offline signing test: ' + path);
};
syncBuiltinESMExports();
