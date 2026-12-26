import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, closeSync, copyFileSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';

export const repo = 'ohne-b/clipp-rs';
const url = `https://github.com/${repo}`;
const platform = 'windows-x86_64-nsis';
const root = dirname(dirname(fileURLToPath(import.meta.url)));
const read = file => readFileSync(file, 'utf8');
const readJson = file => JSON.parse(read(file));
const writeJson = (file, value) => writeFileSync(file, JSON.stringify(value, null, 2) + '\n');
const digest = file => createHash('sha256').update(readFileSync(file)).digest('hex');
const run = (bin, args, cwd = root) => execFileSync(bin, args, { cwd, encoding: 'utf8', windowsHide: true }).trim();
const fail = message => { throw new Error(message); };

export function packageVersion(version) {
  const match = /^(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})(?:-(alpha|beta|rc)\.(0|[1-9]\d{0,4}))?$/.exec(version);
  if (!match || match[0] !== version || match.slice(1, 4).some(n => Number(n) > 65535) || Number(match[5]) >= 20000)
    fail('Use MAJOR.MINOR.PATCH with optional -alpha.N, -beta.N or -rc.N. Components must fit 16 bits and N must be below 20000.');
  const revision = match[4] ? { alpha: 0, beta: 20000, rc: 40000 }[match[4]] + Number(match[5]) : 65535;
  return [...match.slice(1, 4), revision].join('.');
}

export function compareVersions(left, right) {
  const a = packageVersion(left).split('.').map(Number);
  const b = packageVersion(right).split('.').map(Number);
  return a.map((n, i) => n - b[i]).find(n => n !== 0) || 0;
}

export function publicationFlags(version) {
  packageVersion(version);
  const prerelease = version.includes('-');
  return { draft: false, prerelease, make_latest: String(!prerelease) };
}

function setupName(version) {
  packageVersion(version);
  return `clipp-rs-${version}-windows-x64-setup.exe`;
}

function bytes64(value, size) {
  if (typeof value !== 'string') fail('Missing base64 data.');
  const bytes = Buffer.from(value, 'base64');
  if (bytes.length !== size || bytes.toString('base64') !== value) fail('Malformed base64 data.');
  return bytes;
}

export function publicKey() {
  const key = process.env.CLIPP_UPDATE_PUBLIC_KEY?.trim() || read(join(root, 'assets/update-key.pub')).trim();
  if (bytes64(key, 42).subarray(0, 2).toString() !== 'Ed') fail('Invalid clipp-rs Minisign public key.');
  return key;
}

function signatureText(file, comment) {
  if (statSync(file).size > 3072) fail('Signature is too large.');
  return checkSignature(read(file), comment);
}

function checkSignature(text, comment) {
  const lines = text.replace(/\r?\n$/, '').split(/\r?\n/);
  if (lines.length !== 4 || !/^untrusted comment: [^\r\n]*$/.test(lines[0]) ||
      bytes64(lines[1], 74).subarray(0, 2).toString() !== 'ED' || lines[2] !== 'trusted comment: ' + comment)
    fail('Signature purpose, version or Minisign algorithm mismatch.');
  bytes64(lines[3], 64);
  return text;
}

function manifest(signature, version, date) {
  const setup = setupName(version);
  if (typeof date !== 'string' || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(date) ||
      !Number.isFinite(Date.parse(date)) || new Date(date).toISOString() !== date.replace('Z', '.000Z'))
    fail('Invalid release timestamp.');
  checkSignature(signature, 'desktop:' + version);
  return {
    schemaVersion: 2, version,
    notes: `[Check release notes on GitHub](${url}/releases/tag/v${version})`,
    pub_date: date,
    platforms: { [platform]: {
      url: `${url}/releases/download/v${version}/${setup}`, signature: Buffer.from(signature).toString('base64')
    } }
  };
}

function linuxPackages(version) {
  packageVersion(version);
  return ['AppImage', 'deb'].map(ext => ({
    name: 'clipp-rs-' + version + '-linux-x64.' + ext,
    platform: 'linux-x86_64-' + ext.toLowerCase()
  }));
}

function linuxRecord(directory, version) {
  return Object.fromEntries(linuxPackages(version).map(({ name }) => {
    const file = join(directory, name);
    checkSize(file);
    return [name, digest(file)];
  }));
}

// The installed Windows alpha still requires its original exact platform set.
function desktopManifest(legacy, signatures) {
  const { version } = legacy;
  const platforms = { ...legacy.platforms };
  for (const { name, platform } of linuxPackages(version)) {
    const signature = checkSignature(signatures[platform], platform + ':' + version);
    platforms[platform] = {
      url: url + '/releases/download/v' + version + '/' + name,
      signature: Buffer.from(signature).toString('base64')
    };
  }
  return { ...legacy, platforms };
}

function assetNames(version, desktop) {
  const names = [setupName(version), 'latest.json'];
  if (desktop) names.push(...linuxPackages(version).map(p => p.name), 'latest-v2.json');
  return names;
}

function hasDesktopManifest(directory) {
  return readdirSync(directory).includes('latest-v2.json');
}

function checksums(directory, version) {
  return assetNames(version, hasDesktopManifest(directory)).map(name => digest(join(directory, name)) + '  ' + name + '\n').join('');
}

function checkSize(file) {
  const size = statSync(file).size;
  if (size === 0 || size > 512 * 1024 * 1024) fail('Setup must be nonempty and at most 512 MiB.');
}

function parseManifest(source) {
  const data = JSON.parse(source);
  // Every colon outside a JSON string is an object member. JSON.parse drops
  // duplicate members, even when their names use different escape sequences.
  const members = text => text.replace(/"(?:[^"\\]|\\.)*"/g, '').split(':').length - 1;
  if (members(source) !== members(JSON.stringify(data))) fail('Duplicate manifest key.');
  return data;
}

export function verifyAssets(directory, version, setupHash) {
  const desktop = hasDesktopManifest(directory);
  const names = [...assetNames(version, desktop), 'SHA256SUMS'].sort();
  if (!isDeepStrictEqual(readdirSync(directory).sort(), names)) fail('Unexpected release asset set.');
  const setup = join(directory, setupName(version));
  checkSize(setup);
  if (digest(setup) !== setupHash) fail('Setup differs from the tested build.');
  if (statSync(join(directory, 'latest.json')).size > 65536) fail('Manifest is too large.');
  const data = parseManifest(read(join(directory, 'latest.json')));
  const encoded = data.platforms?.[platform]?.signature;
  if (typeof encoded !== 'string' || encoded.length > 4096) fail('Missing or oversized installer signature.');
  const signature = Buffer.from(encoded, 'base64').toString('utf8');
  if (!isDeepStrictEqual(data, manifest(signature, version, data.pub_date))) fail('Manifest differs from the signed setup metadata.');
  if (desktop) {
    linuxRecord(directory, version);
    const file = join(directory, 'latest-v2.json');
    if (statSync(file).size > 65536) fail('Desktop manifest is too large.');
    const current = parseManifest(read(file));
    const signatures = {};
    for (const { platform } of linuxPackages(version)) {
      const encoded = current.platforms?.[platform]?.signature;
      if (typeof encoded !== 'string' || encoded.length > 4096) fail('Missing or oversized Linux signature.');
      signatures[platform] = Buffer.from(encoded, 'base64').toString('utf8');
    }
    if (!isDeepStrictEqual(current, desktopManifest(data, signatures))) fail('Desktop manifest differs from the signed metadata.');
  }
  if (read(join(directory, 'SHA256SUMS')) !== checksums(directory, version)) fail('Release checksum mismatch.');
  return signature;
}

export function resourceFor(source, version) {
  const numeric = packageVersion(version).replaceAll('.', ',');
  for (const field of ['FILEVERSION', 'PRODUCTVERSION', 'FileVersion', 'ProductVersion']) {
    const isNumeric = field === field.toUpperCase();
    const pattern = isNumeric ? new RegExp(`^(${field} +)[\\d,]+(?=\\r?$)`, 'gm') :
      new RegExp(`^( *VALUE "${field}", ")[^"]+(?="\\r?$)`, 'gm');
    if ([...source.matchAll(pattern)].length !== 1) fail(`Expected one Windows resource field ${field}.`);
    source = source.replace(pattern, (_, prefix) => prefix + (isNumeric ? numeric : version));
  }
  return source;
}

export function workspaceVersion(cwd = root) {
  const metadata = JSON.parse(run('cargo', ['metadata', '--locked', '--offline', '--no-deps', '--format-version', '1'], cwd));
  const versions = new Set(metadata.packages.filter(p => metadata.workspace_members.includes(p.id)).map(p => p.version));
  if (versions.size !== 1) fail('Cargo workspace package versions differ.');
  const [version] = versions;
  const resource = read(join(cwd, 'assets/clipp.rc'));
  if (resource !== resourceFor(resource, version)) fail('Windows resources differ from the Cargo version.');
  return version;
}

const releaseHeading = version => `## [v${version}](${url}/releases/tag/v${version})`;
const unreleasedHeading = /^ {0,3}##[ \t]+Unreleased[ \t]*\r?$/gm;
const issueFooter = `Please [open an issue](${url}/issues/new) to report bugs or request features.`;

export function notesFor(version, source) {
  packageVersion(version);
  const sections = source.replaceAll('\r\n', '\n').split(/^ {0,3}##[ \t]+/m).slice(1);
  const entries = sections.filter(section => !/^Unreleased[ \t]*(?:\n|$)/.test(section)).map(section => {
    const [heading, ...lines] = section.split('\n');
    const match = /^\[v([^\]]+)\]/.exec(heading);
    const title = heading.trimEnd().replace(/[ \t]+/g, ' ');
    if (!match || !title.startsWith(releaseHeading(match[1]).slice(3) + ' ') || !/ \d{4}-\d\d-\d\d$/.test(title))
      fail('Use a linked version and ISO date for every changelog release heading.');
    packageVersion(match[1]);
    return { version: match[1], notes: lines.join('\n').trim() };
  });
  for (let i = 1; i < entries.length; i++) {
    if (compareVersions(entries[i - 1].version, entries[i].version) <= 0) fail('Changelog versions must descend without duplicates.');
  }
  if (entries[0]?.version !== version) fail('The newest changelog entry must match the release.');
  const notes = entries[0].notes;
  const lines = notes.split('\n').map(line => line.trim());
  if (notes.length > 16000 || !lines.some(line => line && !/^#{1,6}(?:\s|$)/.test(line)))
    fail('Write release notes with content of at most 16000 characters.');
  if (lines.some(line => line === issueFooter || line.startsWith(`Changelog: ${url}/compare/`) || line.startsWith(`Changelog: ${url}/commits/`)))
    fail('Omit the generated release footers.');
  const previous = entries.slice(1).find(entry => version.includes('-') || !entry.version.includes('-'));
  const change = previous ? `compare/v${previous.version}...v${version}` : `commits/v${version}`;
  return `${notes}\n\nChangelog: ${url}/${change}\n\n${issueFooter}\n`;
}

export function prepare(next, cwd = root) {
  const current = workspaceVersion(cwd);
  const changePath = join(cwd, 'CHANGELOG.md');
  const log = read(changePath);
  const order = compareVersions(next, current);
  if (order < 0 || (order === 0 && /^ {0,3}##[ \t]+\[v/m.test(log))) fail('The next release must advance the workspace version.');
  if ([...log.matchAll(unreleasedHeading)].length !== 1) fail('Expected one Unreleased changelog section.');
  const day = new Date().toISOString().slice(0, 10);
  const changedLog = log.replace(unreleasedHeading, `## Unreleased\n\n${releaseHeading(next)} ${day}`);
  notesFor(next, changedLog);
  const cargo = join(cwd, 'Cargo.toml');
  const lock = join(cwd, 'Cargo.lock');
  const resource = join(cwd, 'assets/clipp.rc');
  const originals = [cargo, lock, resource, changePath].map(file => [file, readFileSync(file)]);
  try {
    const source = read(cargo);
    const changed = source.replace(/(\[workspace\.package\][^\[]*?^version\s*=\s*")[^"]+"/m, (_, prefix) => prefix + next + '"');
    writeFileSync(cargo, changed);
    writeFileSync(resource, resourceFor(read(resource), next));
    if (order) run('cargo', ['update', '--workspace', '--offline'], cwd);
    if (workspaceVersion(cwd) !== next) fail('Workspace version update failed.');
    writeFileSync(changePath, changedLog);
  } catch (error) {
    for (const [file, bytes] of originals) writeFileSync(file, bytes);
    throw error;
  }
}

function buildInfo(directory, version, commit) {
  if (!/^[a-f0-9]{40}$/.test(commit)) fail('Expected a full tested Git commit.');
  const file = join(directory, setupName(version));
  checkSize(file);
  return { version, packageVersion: packageVersion(version), commit, publicKey: publicKey(), setup: basename(file), sha256: digest(file) };
}

export function checkBuildRecord(built, source, compiledKey, tested) {
  if (compiledKey !== source.publicKey || built.commit !== source.commit || built.version !== source.version ||
      built.setup !== source.setup || built.setupSha256 !== source.sha256 || built.updatePublicKey !== compiledKey)
    fail('The installer build record differs from the clean commit, compiled key or setup bytes.');
  if (tested.passed !== true || tested.version !== source.version || tested.setup_sha256 !== source.sha256)
    fail('The installer did not pass transaction QA with this exact version and SHA-256.');
}

function localSource(commit) {
  if (run('git', ['rev-parse', 'HEAD']) !== commit || run('git', ['status', '--porcelain']))
    fail('Release staging requires a clean checkout of the exact tested commit.');
  const version = workspaceVersion();
  const built = readJson(join(root, 'dist/build.json'));
  const source = buildInfo(join(root, 'dist'), version, commit);
  if (built.commit !== commit || built.setupSha256 !== source.sha256)
    fail('The recorded installer did not come from this clean commit.');
  const compiledKey = execFileSync(join(root, 'dist/clipp-rs/clipp-engine.exe'), ['--update-public-key'],
    { encoding: 'utf8', windowsHide: true, timeout: 10000 }).trim();
  checkBuildRecord(built, source, compiledKey, readJson(join(root, 'target/installer-ci/report.json')));
  return source;
}

function stage(directory, commit) {
  const source = localSource(commit);
  const setup = source.setup;
  mkdirSync(directory);
  copyFileSync(join(root, 'dist', setup), join(directory, setup));
  if (digest(join(directory, setup)) !== source.sha256) fail('The installer changed during staging.');
  writeJson(join(directory, 'build.json'), source);
}

function combine(directory, linux, commit) {
  const version = workspaceVersion();
  verifyBuild(directory, version, commit, false);
  const packages = linuxRecord(linux, version);
  if (!isDeepStrictEqual(readdirSync(linux).sort(), Object.keys(packages).sort())) fail('Unexpected Linux files.');
  for (const name of Object.keys(packages)) copyFileSync(join(linux, name), join(directory, name));
  const file = join(directory, 'build.json');
  writeJson(file, { ...readJson(file), linux: packages });
  verifyBuild(directory, version, commit);
}

export function verifyBuild(directory, version, commit, desktop = true) {
  const expected = buildInfo(directory, version, commit);
  const names = [expected.setup, 'build.json'];
  if (desktop) {
    expected.linux = linuxRecord(directory, version);
    names.push(...Object.keys(expected.linux));
  }
  if (!isDeepStrictEqual(readdirSync(directory).sort(), names.sort())) fail('Unexpected files in the tested artifact.');
  if (!isDeepStrictEqual(expected, readJson(join(directory, 'build.json')))) fail('Build commit, version, key or installer hash mismatch.');
  return expected.sha256;
}

export function validateRun(runData, commit, expectedArtifact) {
  const r = runData;
  if (!r || r.repository?.full_name !== repo || r.head_repository?.full_name !== repo ||
      r.head_sha !== commit || r.head_branch !== 'main' || r.path !== '.github/workflows/validation.yml' ||
      !['push', 'workflow_dispatch'].includes(r.event) || r.status !== 'completed' || r.conclusion !== 'success' ||
      !Number.isSafeInteger(r.id) || !Number.isSafeInteger(r.run_attempt))
    fail('The latest validation on canonical main must have succeeded.');
  const name = `desktop-${commit}-${r.id}-${r.run_attempt}`;
  if (expectedArtifact && expectedArtifact !== name) fail('Validation was superseded.');
  return name;
}

export function validatePublication(version, releases, refs, commit, draftId, expectedBody, directory, requireTag = false) {
  packageVersion(version);
  const tag = 'v' + version;
  const matches = releases.filter(r => r.tag_name === tag);
  const exactRefs = refs.filter(ref => ref.ref === 'refs/tags/' + tag);
  for (const r of releases.filter(r => !r.draft && /^v\d/.test(r.tag_name))) {
    if (compareVersions(version, r.tag_name.slice(1)) <= 0) fail('Publication must advance the published version.');
  }
  if (!draftId) {
    if (matches.length || exactRefs.length) fail('The requested release or tag already exists.');
    return;
  }
  const [draft] = matches;
  if (matches.length !== 1 || String(draft.id) !== draftId || !draft.draft || draft.target_commitish !== commit ||
      draft.name !== `clipp-rs v${version}` || draft.body?.trimEnd() !== expectedBody.trimEnd() || draft.author?.login !== 'ohne-b' ||
      (requireTag && exactRefs.length !== 1) || exactRefs.some(ref => ref.object.type !== 'commit' || ref.object.sha !== commit))
    fail('Draft identity, notes, author, target or tag changed.');
  const hashes = [...assetNames(version, true), 'SHA256SUMS'].sort().map(name => [name, 'sha256:' + digest(join(directory, name))]);
  const remote = draft.assets.map(a => [a.name, a.state === 'uploaded' ? a.digest : null]).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
  if (!isDeepStrictEqual(remote, hashes)) fail('Draft assets differ from the verified release.');
}

function api(path, projection) {
  const args = ['api', '--hostname', 'github.com', `repos/${repo}/${path}`];
  if (projection) args.push('--jq', projection);
  return JSON.parse(run('gh', args));
}

function pages(path, projection) {
  const all = [];
  for (let page = 1; ; page++) {
    const records = api(`${path}${path.includes('?') ? '&' : '?'}per_page=100&page=${page}`, projection);
    all.push(...records);
    if (records.length < 100) return all;
  }
}

function releaseCandidate(version, expectedIdentity, draftId, directory, tagState) {
  if (workspaceVersion() !== version || run('git', ['status', '--porcelain']))
    fail('Select a clean checkout of the requested workspace version.');
  const body = notesFor(version, read(join(root, 'CHANGELOG.md')));
  const commit = run('git', ['rev-parse', 'HEAD']);
  if (api('git/ref/heads/main').object.sha !== commit) fail('Canonical main moved.');
  const runs = pages(`actions/workflows/validation.yml/runs?branch=main&head_sha=${commit}`,
    '[.workflow_runs[] | {id, run_number, run_attempt, head_branch, head_sha, event, status, conclusion, path, repository: {full_name: .repository.full_name}, head_repository: {full_name: .head_repository.full_name}}]');
  const latest = runs.filter(r => ['push', 'workflow_dispatch'].includes(r.event)).sort((a, b) => b.run_number - a.run_number)[0];
  const artifact = validateRun(latest, commit);
  const artifacts = pages(`actions/runs/${latest.id}/artifacts`, '[.artifacts[] | {id, name, expired, digest, size_in_bytes}]').filter(a => a.name === artifact && !a.expired);
  if (artifacts.length !== 1) fail('The exact tested artifact is unavailable.');
  const { id, digest: archiveDigest, size_in_bytes: size } = artifacts[0];
  if (!Number.isSafeInteger(id) || id <= 0 || !/^sha256:[a-f0-9]{64}$/.test(archiveDigest) ||
      !Number.isSafeInteger(size) || size <= 0 || size > 1537 * 1024 * 1024) fail('Invalid validation archive identity, digest or size.');
  const archiveHash = archiveDigest.slice(7);
  const identity = `${artifact}/${id}/${archiveHash}`;
  if (expectedIdentity && expectedIdentity !== identity) fail('The tested archive or validation attempt was superseded.');
  const releases = pages('releases', '[.[] | {tag_name, id, draft}]');
  if (draftId) {
    const index = releases.findIndex(r => r.tag_name === 'v' + version && String(r.id) === draftId);
    if (index >= 0) releases[index] = api('releases/' + draftId,
      '{id, tag_name, draft, name, body, target_commitish, author: {login: .author.login}, assets: [.assets[] | {name, state, digest}]}');
  }
  const refs = api('git/matching-refs/tags/v' + version, `[.[] | select(.ref == "refs/tags/v${version}") | {ref, object}]`);
  validatePublication(version, releases, refs, commit, draftId, body, directory, tagState === 'tagged');
  return { artifact, run: latest.id, commit, id, archiveHash, size, identity };
}

function gate(...args) {
  if (process.env.GITHUB_REPOSITORY !== repo || process.env.GITHUB_REF !== 'refs/heads/main' ||
      process.env.GITHUB_EVENT_NAME !== 'workflow_dispatch') fail('Use manual publication on canonical main.');
  const candidate = releaseCandidate(...args);
  if (candidate.commit !== process.env.GITHUB_SHA) fail('Dispatch commit differs from canonical main.');
  for (const [name, value] of Object.entries(candidate)) appendFileSync(process.env.GITHUB_OUTPUT, `${name}=${value}\n`);
}

function requireLocalPublicKey() {
  if (publicKey() !== read(join(root, 'assets/update-key.pub')).trim()) fail('Local signing requires the public key in this checkout.');
}

function localCandidate(version, identity) {
  requireLocalPublicKey();
  return releaseCandidate(version, identity);
}

function downloadValidation(version, zipPath) {
  const candidate = localCandidate(version);
  const fd = openSync(zipPath, 'wx');
  try {
    execFileSync('gh', ['api', '--hostname', 'github.com', `repos/${repo}/actions/artifacts/${candidate.id}/zip`],
      { cwd: root, stdio: ['ignore', fd, 'inherit'], windowsHide: true });
  } finally { closeSync(fd); }
  return candidate;
}

function validationComment(identity, commit, setupHash) {
  if (!/^[a-f0-9]{40}$/.test(commit) || !/^[a-f0-9]{64}$/.test(setupHash) ||
      !new RegExp(`^desktop-${commit}-[1-9]\\d*-[1-9]\\d*/[1-9]\\d*/[a-f0-9]{64}$`).test(identity))
    fail('Validation proof must identify the tested commit, run, attempt, archive ID and digest.');
  return `validation:${repo}:${identity}:${setupHash}`;
}

function verifySignature(minisign, file, signature) {
  run(minisign, ['-V', '-H', '-q', '-P', publicKey(), '-m', file, '-x', signature]);
}

function verifySigned(directory, version, hash, minisign) {
  const signature = verifyAssets(directory, version, hash);
  const scratch = mkdtempSync(join(dirname(resolve(directory)), '.clipp-verify-'));
  try {
    const file = join(scratch, 'setup.minisig');
    writeFileSync(file, signature);
    verifySignature(minisign, join(directory, setupName(version)), file);
    if (hasDesktopManifest(directory)) {
      const { platforms } = readJson(join(directory, 'latest-v2.json'));
      for (const { platform, name } of linuxPackages(version)) {
        writeFileSync(file, Buffer.from(platforms[platform].signature, 'base64'));
        verifySignature(minisign, join(directory, name), file);
      }
    }
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}

function makeProof(directory, receipt, output, version, commit, identity, hash, minisign) {
  verifySigned(directory, version, hash, minisign);
  const file = join(directory, 'latest-v2.json');
  const validation = signatureText(receipt, validationComment(identity, commit, hash));
  verifySignature(minisign, file, receipt);
  const proof = { manifest: readFileSync(file).toString('base64'), validation };
  writeFileSync(output, JSON.stringify(proof) + '\n', { flag: 'wx' });
}

function restoreProof(source, destination, version, commit, identity, minisign) {
  const hash = verifyBuild(source, version, commit);
  const comment = validationComment(identity, commit, hash);
  const input = process.env.CLIPP_RELEASE_PROOF;
  if (!input || input.length > 16384) fail('Expected a public validation proof of at most 16 KiB.');
  const proof = JSON.parse(input);
  if (!proof || !isDeepStrictEqual(Object.keys(proof).sort(), ['manifest', 'validation']) ||
      Object.values(proof).some(v => typeof v !== 'string')) fail('Malformed public validation proof.');
  const bytes = Buffer.from(proof.manifest, 'base64');
  if (!bytes.length || bytes.toString('base64') !== proof.manifest) fail('Invalid manifest encoding.');
  const scratch = mkdtempSync(join(dirname(resolve(destination)), '.clipp-proof-'));
  try {
    const assets = join(scratch, 'assets');
    mkdirSync(assets);
    const file = join(assets, 'latest-v2.json');
    const receipt = join(scratch, 'validation.minisig');
    writeFileSync(file, bytes);
    writeFileSync(receipt, proof.validation);
    signatureText(receipt, comment);
    verifySignature(minisign, file, receipt);
    const current = parseManifest(read(file));
    const signature = Buffer.from(current.platforms[platform].signature, 'base64').toString('utf8');
    writeJson(join(assets, 'latest.json'), manifest(signature, version, current.pub_date));
    for (const name of [setupName(version), ...linuxPackages(version).map(p => p.name)]) {
      copyFileSync(join(source, name), join(assets, name));
    }
    writeFileSync(join(assets, 'SHA256SUMS'), checksums(assets, version));
    verifySigned(assets, version, hash, minisign);
    renameSync(assets, destination);
  } finally { rmSync(scratch, { recursive: true, force: true }); }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command, ...args] = process.argv.slice(2);
  try {
    const [a, b, c] = args;
    switch (command) {
      case 'package-version': console.log(packageVersion(a)); break;
      case 'public-key': console.log(publicKey()); break;
      case 'version': console.log(workspaceVersion()); break;
      case 'bump': prepare(a); break;
      case 'publish-flags': console.log(JSON.stringify(publicationFlags(a))); break;
      case 'body': writeFileSync(b, notesFor(a, read(join(root, 'CHANGELOG.md')))); break;
      case 'combine': combine(a, b, c); break;
      case 'linux-packages': console.log(JSON.stringify(linuxPackages(a))); break;
      case 'desktop-manifest': {
        const signatures = {};
        for (const { platform } of linuxPackages(b)) signatures[platform] = signatureText(join(c, platform + '.minisig'), platform + ':' + b);
        writeJson(join(a, 'latest-v2.json'), desktopManifest(readJson(join(a, 'latest.json')), signatures));
        break;
      }
      case 'stage': stage(a, b); break;
      case 'verify-build': console.log(verifyBuild(a, b, c)); break;
      case 'verify-local-build': {
        requireLocalPublicKey();
        const source = localSource(c);
        if (source.version !== b || source.sha256 !== verifyBuild(a, b, c, false)) fail('Artifact differs from the local build of this checkout.');
        console.log(source.sha256);
        break;
      }
      case 'manifest': writeJson(join(a, 'latest.json'), manifest(read(c), b, new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'))); break;
      case 'checksums': writeFileSync(join(a, 'SHA256SUMS'), checksums(a, b)); break;
      case 'verify-assets': verifyAssets(a, b, c); break;
      case 'verify-signed': verifySigned(...args); break;
      case 'validation-comment': console.log(validationComment(...args)); break;
      case 'make-proof': makeProof(...args); break;
      case 'restore-proof': restoreProof(...args); break;
      case 'download-validation': console.log(JSON.stringify(downloadValidation(a, b))); break;
      case 'local-gate': localCandidate(a, b); break;
      case 'gate': gate(...args); break;
      default: fail('Unknown release command.');
    }
  } catch (error) { console.error(error.message); process.exitCode = 1; }
}
