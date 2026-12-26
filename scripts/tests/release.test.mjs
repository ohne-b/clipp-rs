import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { checkBuildRecord, compareVersions, notesFor, packageVersion, prepare, publicationFlags, repo, resourceFor,
  validatePublication, validateRun, verifyAssets, workspaceVersion } from '../release.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const read = file => readFileSync(file, 'utf8');
const sha = file => createHash('sha256').update(readFileSync(file)).digest('hex');
const gitSha = 'abcd'.repeat(10);
const heading = version => `## [v${version}](https://github.com/${repo}/releases/tag/v${version}) 2026-12-01\n\n- A change.\n`;
const temp = () => mkdtempSync(join(tmpdir(), 'clipp-release-test-'));
const cleanup = directory => rmSync(directory, { recursive: true, force: true });
const cli = join(root, 'scripts/release.mjs');
const pwsh = join(process.env.SystemRoot ?? '', 'System32/WindowsPowerShell/v1.0/powershell.exe');
// Windows PowerShell must discover its own modules when Node runs under PowerShell 7.
delete process.env.PSModulePath;
const ps = (script, ...args) => ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', join(root, 'scripts', script), ...args];

test('Windows revisions increase in the same order as supported release tags', () => {
  const versions = ['0.1.0-alpha.0', '0.1.0-alpha.19999', '0.1.0-beta.0', '0.1.0-beta.19999', '0.1.0-rc.0', '0.1.0-rc.19999', '0.1.0', '0.1.1-alpha.0'];
  assert.deepEqual(versions.slice(0, -1).map(v => packageVersion(v).split('.').pop()), ['0', '19999', '20000', '39999', '40000', '59999', '65535']);
  for (const [i, version] of versions.entries()) {
    if (i) assert.ok(compareVersions(version, versions[i - 1]) > 0);
    const preview = version.includes('-');
    assert.deepEqual(publicationFlags(version), { draft: false, prerelease: preview, make_latest: String(!preview) });
  }
  for (const bad of ['v0.1.0', '01.1.0', '1.0', '1.0.0-rc.01', '1.0.0-alpha.20000', '1.0.0+build', '65536.0.0', '1.0.0\n'])
    assert.throws(() => packageVersion(bad));
});

test('release notes compare stable to stable and prerelease to its predecessor', () => {
  const entries = ['1.0.0', '1.0.0-rc.1', '0.9.0', '0.8.0'].map(heading);
  assert.match(notesFor('1.0.0', entries.join('\n')), /compare\/v0\.9\.0\.\.\.v1\.0\.0/);
  assert.match(notesFor('1.0.0-rc.1', entries.slice(1).join('\n')), /compare\/v0\.9\.0\.\.\.v1\.0\.0-rc\.1/);
  assert.match(notesFor('1.0.0', entries[0]), /commits\/v1\.0\.0/);
  for (const history of [entries[0] + entries[0], entries[2] + entries[0], entries[0].replace('- A change.', '# heading')])
    assert.throws(() => notesFor('1.0.0', history));
});

test('release notes allow normal Markdown and reserve the generated footers', () => {
  const entry = heading('1.0.0').replace('## ', '  ##\t').replace(' 2026-12-01', '\t- 2026-12-01  ');
  const withNotes = notes => entry.replace('- A change.', notes).replaceAll('\n', '\r\n');
  const markdown = '### Changes\n\nChangelog: you can open an issue from Help.\n\n* A fix\n  + More detail';
  const body = notesFor('1.0.0', withNotes(markdown));
  assert.ok(body.startsWith(markdown + '\n\nChangelog: '));
  for (const footer of body.slice(markdown.length).trim().split('\n\n'))
    assert.throws(() => notesFor('1.0.0', withNotes(markdown + '\n\n' + footer)), /footers/);
  for (const invalid of [' ', 'x'.repeat(16001)])
    assert.throws(() => notesFor('1.0.0', withNotes(invalid)), /content/);
  assert.throws(() => notesFor('1.0.0', entry.replace('/tag/v1', '/tag/v2')), /linked version/);
});

test('preparation synchronizes Cargo, lock, notes and all four RC fields in an isolated workspace', () => {
  const cwd = temp();
  try {
    mkdirSync(join(cwd, 'assets'));
    mkdirSync(join(cwd, 'app/src'), { recursive: true });
    writeFileSync(join(cwd, 'Cargo.toml'), '[workspace]\nmembers=["app"]\nresolver="3"\n[workspace.package]\nversion = "0.1.0"\n');
    writeFileSync(join(cwd, 'app/Cargo.toml'), '[package]\nname="test-app"\nversion.workspace=true\nedition="2024"\n');
    writeFileSync(join(cwd, 'app/src/main.rs'), 'fn main() {}');
    writeFileSync(join(cwd, 'assets/clipp.rc'), 'FILEVERSION 0,1,0,65535\nPRODUCTVERSION 0,1,0,65535\n VALUE "FileVersion", "0.1.0"\n VALUE "ProductVersion", "0.1.0"\n');
    writeFileSync(join(cwd, 'CHANGELOG.md'), '# Changelog\r\n\r\n##  Unreleased  \r\n\r\n- First release.\r\n');
    execFileSync('cargo', ['generate-lockfile', '--offline'], { cwd });
    prepare('0.1.0', cwd);
    assert.match(notesFor('0.1.0', read(join(cwd, 'CHANGELOG.md'))), /First release/);
    assert.throws(() => prepare('0.1.0', cwd));
    const log = read(join(cwd, 'CHANGELOG.md')).replace('## Unreleased', '## Unreleased\n\n- Improved setup.');
    writeFileSync(join(cwd, 'CHANGELOG.md'), log);
    prepare('0.2.0-beta.3', cwd);
    assert.equal(workspaceVersion(cwd), '0.2.0-beta.3');
    assert.match(read(join(cwd, 'Cargo.lock')), /version = "0\.2\.0-beta\.3"/);
    const resource = read(join(cwd, 'assets/clipp.rc'));
    assert.equal(resource.match(/0,2,0,20003/g).length, 2);
    assert.equal(resource.match(/"0.2.0-beta.3"/g).length, 2);
    writeFileSync(join(cwd, 'assets/clipp.rc'), resource.replace('20003', '0'));
    assert.throws(() => workspaceVersion(cwd), /Windows resources/);
  } finally { cleanup(cwd); }
});

test('the validated run, build-time commit and compiled key bind the staged installer', () => {
  const run = { repository: { full_name: repo }, head_repository: { full_name: repo }, head_branch: 'main', head_sha: gitSha,
    path: '.github/workflows/validation.yml', event: 'push', status: 'completed', conclusion: 'success', id: 44, run_number: 1, run_attempt: 2 };
  const expected = validateRun(run, gitSha);
  for (const change of [{ conclusion: 'failure' }, { status: 'in_progress' }, { head_sha: 'b'.repeat(40) }, { head_repository: { full_name: 'fork/clipp-rs' } },
    { event: 'pull_request' }, { path: '.github/workflows/publish-release.yml' }, { id: 45 }, { run_attempt: 3 }])
    assert.throws(() => validateRun({ ...run, ...change }, gitSha, expected));
  const source = { version: '0.1.0', commit: gitSha, setup: 'setup.exe', sha256: '1'.repeat(64), publicKey: 'key' };
  const built = { version: source.version, commit: gitSha, setup: 'setup.exe', setupSha256: source.sha256, updatePublicKey: 'key' };
  const tested = { passed: true, version: source.version, setup_sha256: source.sha256 };
  checkBuildRecord(built, source, 'key', tested);
  for (const patch of [{ commit: 'stale' }, { version: '0.1.1' }, { setup: 'previous.exe' }, { updatePublicKey: 'another' }, { setupSha256: 'changed' }])
    assert.throws(() => checkBuildRecord({ ...built, ...patch }, source, 'key', tested));
  assert.throws(() => checkBuildRecord(built, source, 'different compiled key', tested));
  for (const patch of [{ passed: false }, { version: '0.2.0' }, { setup_sha256: 'changed after testing' }])
    assert.throws(() => checkBuildRecord(built, source, 'key', { ...tested, ...patch }));
});

test('empty public-key overrides use the project key and invalid overrides fail closed', () => {
  const projectKey = read(join(root, 'assets/update-key.pub')).trim();
  for (const override of ['', '  ']) {
    assert.equal(execFileSync(process.execPath, [cli, 'public-key'], {
      env: { ...process.env, CLIPP_UPDATE_PUBLIC_KEY: override }, encoding: 'utf8' }).trim(), projectKey);
  }
  const invalid = spawnSync(process.execPath, [cli, 'public-key'], { env: { ...process.env, CLIPP_UPDATE_PUBLIC_KEY: 'invalid' } });
  assert.equal(invalid.status, 1);
});

test('Windows signing and hosted publication round trip rejects altered artifacts, proofs, commits and drafts', { skip: process.platform !== 'win32' }, () => {
  const dir = temp();
  try {
    const minisign = execFileSync(pwsh, ps('get-minisign.ps1', '-Offline'), { encoding: 'utf8' }).trim();
    const publicFile = join(dir, 'fixture.pub');
    const keyFile = join(dir, 'fixture.key');
    execFileSync(minisign, ['-G', '-W', '-p', publicFile, '-s', keyFile], { stdio: 'ignore' });
    const key = read(publicFile).trimEnd().split(/\r?\n/)[1];
    const version = '0.1.1-rc.2';
    const name = `clipp-rs-${version}-windows-x64-setup.exe`;
    const source = join(dir, 'validated');
    const signed = join(dir, 'signed');
    mkdirSync(source);
    copyFileSync(join(process.env.SystemRoot, 'System32/where.exe'), join(source, name));
    const hash = sha(join(source, name));
    const linux = JSON.parse(execFileSync(process.execPath, [cli, 'linux-packages', version])).map(p => p.name);
    for (const file of linux) writeFileSync(join(source, file), 'test package ' + file);
    const record = { version, commit: gitSha, packageVersion: packageVersion(version), sha256: hash, setup: name, publicKey: key,
      linux: Object.fromEntries(linux.map(file => [file, sha(join(source, file))])) };
    writeFileSync(join(source, 'build.json'), JSON.stringify(record));
    const env = { ...process.env, CLIPP_UPDATE_PUBLIC_KEY: key };
    const run = (binary, args, expected, override = env) => {
      const result = spawnSync(binary, args, { env: override, encoding: 'utf8', windowsHide: true });
      if (result.error) throw result.error;
      if (expected) assert.equal(result.status, 0, result.stderr);
      else assert.notEqual(result.status, 0, 'unexpected success');
    };
    const verify = ps('verify-release.ps1', '-Offline', '-Version', version, '-Directory', signed, '-ExpectedSetupHash', hash);
    const checksum = () => run(process.execPath, [cli, 'checksums', signed, version], true);
    // Exercise the real local signing command. The temporary checkout has its own signing helper and test key.
    const fixtureScripts = join(dir, 'scripts');
    mkdirSync(fixtureScripts);
    for (const script of ['release.mjs', 'sign-release.ps1', 'get-minisign.ps1'])
      copyFileSync(join(root, 'scripts', script), join(fixtureScripts, script));
    writeFileSync(join(fixtureScripts, 'local-signing-key.ps1'), [
      'param($Action, $Minisign, $Message, $Signature, $TrustedComment)',
      'Add-Content -LiteralPath $env:CLIPP_TEST_KEY_USES -Value $Action',
      '& $Minisign -S -W -s $env:CLIPP_TEST_KEY -m $Message -x $Signature -t $TrustedComment',
      "if ($LASTEXITCODE) { throw 'Fixture signing failed' }"
    ].join('\n'));
    mkdirSync(join(dir, 'target/release-deps'), { recursive: true });
    const archiveName = 'target/release-deps/minisign-0.12-win64.zip';
    copyFileSync(join(root, archiveName), join(dir, archiveName));
    mkdirSync(join(dir, 'assets'));
    writeFileSync(join(dir, 'assets/update-key.pub'), key);
    writeFileSync(join(dir, 'assets/clipp.rc'), resourceFor(read(join(root, 'assets/clipp.rc')), version));
    writeFileSync(join(dir, 'CHANGELOG.md'), heading(version));
    const zip = join(dir, 'validation.zip');
    execFileSync('tar.exe', ['-acf', zip, '-C', source, name, ...linux, 'build.json']);
    const validationRun = { repository: { full_name: repo }, head_repository: { full_name: repo }, head_sha: gitSha, head_branch: 'main',
      path: '.github/workflows/validation.yml', event: 'push', status: 'completed', conclusion: 'success', id: 33, run_number: 14, run_attempt: 2 };
    const artifact = validateRun(validationRun, gitSha);
    const archiveHash = sha(zip);
    const id = 997;
    const archive = { id, name: artifact, expired: false, size_in_bytes: readFileSync(zip).length, digest: 'sha256:' + archiveHash };
    const identity = artifact + '/' + id + '/' + archiveHash;
    const keyUses = join(dir, 'fixture-signing.log');
    const fixture = join(dir, 'github.json');
    const saveFixture = patch => writeFileSync(fixture, JSON.stringify({ commit: gitSha, version, zip, archive, run: validationRun, ...patch }));
    const signingEnv = { ...env, CLIPP_TEST_KEY: keyFile, CLIPP_TEST_KEY_USES: keyUses, CLIPP_TEST_VALIDATION: fixture,
      NODE_OPTIONS: '--require "' + join(root, 'scripts/tests/release-fixture.cjs').replaceAll('\\', '/') + '"' };
    const proofFile = join(dir, 'proof.json');
    const sign = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', join(fixtureScripts, 'sign-release.ps1'),
      '-Version', version, '-ProofFile', proofFile, '-Offline'];
    for (const patch of [{ dirty: 'M scripts/release.mjs' }, { archive: { ...archive, digest: 'sha256:' + 'b'.repeat(64) } }, { supersede: true }]) {
      saveFixture(patch);
      run(pwsh, sign, false, signingEnv);
      assert.equal(existsSync(keyUses), false);
      assert.equal(existsSync(proofFile), false);
    }
    saveFixture({});
    const differentKey = Buffer.from(key, 'base64');
    differentKey[41] ^= 1;
    run(pwsh, sign, false, { ...signingEnv, CLIPP_UPDATE_PUBLIC_KEY: differentKey.toString('base64') });
    assert.equal(existsSync(keyUses), false);
    run(pwsh, sign, true, signingEnv);
    assert.equal(read(keyUses).trim().split(/\r?\n/).length, 4);
    const proof = JSON.parse(read(proofFile));
    const restore = (proof, expected, commit = gitSha, validation = identity, out = join(dir, 'rejected')) => {
      run(process.execPath, [cli, 'restore-proof', source, out, version, commit, validation, minisign], expected,
        { ...env, CLIPP_RELEASE_PROOF: JSON.stringify(proof) });
      if (!expected) assert.equal(existsSync(out), false);
    };
    restore(proof, true, gitSha, identity, signed);
    const manifestBytes = Buffer.from(proof.manifest, 'base64');
    restore({ ...proof, manifest: Buffer.concat([manifestBytes, Buffer.from('\n')]).toString('base64') }, false);
    restore({ ...proof, signature: proof.validation }, false);
    restore(proof, false, gitSha, identity.replace('/997/', '/998/'));
    const otherCommit = 'e'.repeat(40);
    writeFileSync(join(source, 'build.json'), JSON.stringify({ ...record, commit: otherCommit }));
    restore({ ...proof, validation: proof.validation.replace(gitSha, otherCommit) }, false, otherCommit, identity.replace(gitSha, otherCommit));
    const pristineSetup = readFileSync(join(source, name));
    writeFileSync(join(source, name), Buffer.concat([pristineSetup, Buffer.from('changed')]));
    const changedHash = sha(join(source, name));
    writeFileSync(join(source, 'build.json'), JSON.stringify({ ...record, sha256: changedHash }));
    restore({ ...proof, validation: proof.validation.replace(hash, changedHash) }, false);
    writeFileSync(join(source, name), pristineSetup);
    writeFileSync(join(source, 'build.json'), JSON.stringify(record));
    run(pwsh, verify, true);
    assert.equal(readdirSync(dir).filter(v => /^clipp-.*\.key$/.test(v)).length, 0);
    assert.deepEqual(readdirSync(signed).sort(), [name, ...linux, 'latest.json', 'latest-v2.json', 'SHA256SUMS'].sort());
    assert.equal(sha(join(signed, name)), hash);
    run(pwsh, sign, false, signingEnv);
    for (const change of [{ sha256: 'f'.repeat(64) }, { publicKey: 'other' }, { commit: 'b'.repeat(40) }]) {
      writeFileSync(join(source, 'build.json'), JSON.stringify({ ...record, ...change }));
      run(process.execPath, [cli, 'verify-build', source, version, gitSha], false);
    }

    const tag = 'v' + version;
    const ref = { ref: 'refs/tags/' + tag, object: { type: 'commit', sha: gitSha } };
    const draft = { id: 17, name: 'clipp-rs ' + tag, tag_name: tag, draft: true, author: { login: 'ohne-b' }, body: '- Notes.', target_commitish: gitSha,
      assets: readdirSync(signed).map(name => ({ name, state: 'uploaded', digest: 'sha256:' + sha(join(signed, name)) })) };
    const gate = (release, refs = [ref], tagged = true) => validatePublication(version, [release], refs, gitSha, '17', '- Notes.', signed, tagged);
    gate(draft);
    gate(draft, [], false);
    assert.throws(() => gate(draft, []));
    for (const change of [{ id: 18 }, { author: { login: 'other' } }, { draft: false }, { name: 'old' }, { body: 'old' }, { target_commitish: 'main' },
      { assets: draft.assets.slice(1) }, { assets: [...draft.assets, draft.assets[0]] }, { assets: draft.assets.map(a => ({ ...a, digest: 'changed' })) }])
      assert.throws(() => gate({ ...draft, ...change }));
    assert.throws(() => gate(draft, [{ ...ref, object: { type: 'commit', sha: 'b'.repeat(40) } }]));
    validatePublication(version, [{ tag_name: 'v0.1.1-rc.1', draft: false }], [], gitSha);
    for (const other of [tag, 'v0.1.1', 'v0.1.2-alpha.1']) assert.throws(() => validatePublication(version, [{ tag_name: other, draft: false }], [], gitSha));
    assert.throws(() => validatePublication(version, [draft], [], gitSha));
    assert.throws(() => validatePublication(version, [], [ref], gitSha));

    const manifestFile = join(signed, 'latest.json');
    const original = readFileSync(manifestFile);
    const manifest = JSON.parse(original);
    const entry = manifest.platforms['windows-x86_64-nsis'];
    const setupSig = Buffer.from(entry.signature, 'base64').toString();
    assert.equal(entry.url, `https://github.com/${repo}/releases/download/${tag}/${name}`);
    assert.ok(setupSig.includes('trusted comment: desktop:' + version));
    const reordered = Object.fromEntries(Object.entries(manifest).reverse());
    writeFileSync(manifestFile, JSON.stringify(reordered, null, '\t'));
    checksum();
    assert.equal(verifyAssets(signed, version, hash), setupSig);
    for (const [field, duplicate] of [['"version"', '"vers\\u0069on"'], ['"url"', '"url"']]) {
      writeFileSync(manifestFile, original.toString().replace(field, duplicate + ': "ignored", ' + field));
      checksum();
      assert.throws(() => verifyAssets(signed, version, hash), /Duplicate/);
    }
    // A changed installer signature must fail even with matching checksums.
    const lines = setupSig.split('\n');
    lines[3] = (lines[3][0] === 'A' ? 'B' : 'A') + lines[3].slice(1);
    const forged = Buffer.from(lines.join('\n')).toString('base64');
    writeFileSync(manifestFile, original.toString().replace(entry.signature, forged));
    checksum();
    // The compatibility feed must agree with the signed desktop feed.
    assert.throws(() => verifyAssets(signed, version, hash));
    run(pwsh, verify, false);
    writeFileSync(manifestFile, original);
    checksum();

    const wrongPurpose = Buffer.from(setupSig.replace('desktop:', 'manifest:')).toString('base64');
    for (const [file, changed] of [[manifestFile, original.toString().replace('https://github.com/', 'https://other.invalid/')],
      [manifestFile, original.toString().replace(entry.signature, wrongPurpose)]]) {
      const saved = readFileSync(file);
      writeFileSync(file, changed);
      checksum();
      assert.throws(() => verifyAssets(signed, version, hash));
      writeFileSync(file, saved);
    }
    const setup = join(signed, name);
    const exe = readFileSync(setup);
    exe[exe.length - 1] ^= 0x01;
    writeFileSync(setup, exe);
    checksum();
    assert.throws(() => verifyAssets(signed, version, hash));
    const changedVerify = [...verify.slice(0, -1), sha(setup)];
    run(pwsh, changedVerify, false); // Even a new expected SHA and new SHA256SUMS cannot authenticate the modified EXE.
    copyFileSync(join(source, name), setup);
    checksum();
    writeFileSync(join(signed, 'extra.zip'), '');
    assert.throws(() => verifyAssets(signed, version, hash));
    rmSync(join(signed, 'extra.zip'));
    const wrongPub = join(dir, 'wrong.pub');
    execFileSync(minisign, ['-G', '-W', '-p', wrongPub, '-s', join(dir, 'wrong.key')], { stdio: 'ignore' });
    run(pwsh, verify, false, { ...env, CLIPP_UPDATE_PUBLIC_KEY: read(wrongPub).trimEnd().split(/\r?\n/)[1] });
    assert.ok(existsSync(manifestFile));
  } finally { cleanup(dir); }
});

test('desktop proof binds the tested packages and preserves the legacy Windows feed', { skip: process.platform !== 'linux' }, () => {
  const dir = temp();
  try {
    const key = join(dir, 'temporary.key');
    const pub = join(dir, 'temporary.pub');
    execFileSync('minisign', ['-G', '-W', '-p', pub, '-s', key], { stdio: 'ignore' });
    const publicKey = read(pub).trimEnd().split('\n')[1];
    const env = { ...process.env, CLIPP_UPDATE_PUBLIC_KEY: publicKey };
    const run = (...args) => execFileSync(process.execPath, [cli, ...args], { encoding: 'utf8', env, stdio: 'pipe' }).trim();
    const sign = (message, file, comment) => execFileSync('minisign', ['-S', '-W', '-s', key, '-m', message, '-x', file, '-t', comment]);
    const version = workspaceVersion();
    const source = join(dir, 'windows');
    const linux = join(dir, 'linux');
    const assets = join(dir, 'assets');
    for (const folder of [source, linux, assets]) mkdirSync(folder);
    const setup = 'clipp-rs-' + version + '-windows-x64-setup.exe';
    writeFileSync(join(source, setup), 'fixture installer');
    const hash = sha(join(source, setup));
    writeFileSync(join(source, 'build.json'), JSON.stringify({
      version, packageVersion: packageVersion(version), commit: gitSha, publicKey, setup, sha256: hash
    }));
    const packages = JSON.parse(run('linux-packages', version));
    for (const { name } of packages) writeFileSync(join(linux, name), 'fixture ' + name);
    run('combine', source, linux, gitSha);
    assert.equal(run('verify-build', source, version, gitSha), hash);
    copyFileSync(join(source, setup), join(assets, setup));
    const setupSig = join(dir, 'setup.minisig');
    sign(join(assets, setup), setupSig, 'desktop:' + version);
    run('manifest', assets, version, setupSig);
    for (const { name, platform } of packages) {
      copyFileSync(join(source, name), join(assets, name));
      sign(join(assets, name), join(dir, platform + '.minisig'), platform + ':' + version);
    }
    run('desktop-manifest', assets, version, dir);
    run('checksums', assets, version);
    const identity = 'desktop-' + gitSha + '-33-2/997/' + 'a'.repeat(64);
    const receipt = join(dir, 'receipt.minisig');
    sign(join(assets, 'latest-v2.json'), receipt, run('validation-comment', identity, gitSha, hash));
    const file = join(dir, 'proof.json');
    run('make-proof', assets, receipt, file, version, gitSha, identity, hash, 'minisign');
    env.CLIPP_RELEASE_PROOF = read(file);
    const restored = join(dir, 'restored');
    run('restore-proof', source, restored, version, gitSha, identity, 'minisign');
    assert.deepEqual(Object.keys(JSON.parse(read(join(restored, 'latest.json'))).platforms), ['windows-x86_64-nsis']);
    assert.equal(read(join(assets, 'SHA256SUMS')), read(join(restored, 'SHA256SUMS')));
    for (const { name } of packages) {
      writeFileSync(join(restored, name), 'changed');
      run('checksums', restored, version);
      assert.throws(() => run('verify-signed', restored, version, hash, 'minisign'));
      copyFileSync(join(source, name), join(restored, name));
      writeFileSync(join(source, name), 'changed');
      assert.throws(() => run('verify-build', source, version, gitSha));
      copyFileSync(join(restored, name), join(source, name));
    }
  } finally { cleanup(dir); }
});
