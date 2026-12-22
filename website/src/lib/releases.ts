export const repository = 'https://github.com/ohne-b/clipp-rs';
export const releases = repository + '/releases';
const api = 'https://api.github.com/repos/ohne-b/clipp-rs/releases?per_page=100';

// Consider published prereleases, including before the first stable build.
export function selectInstaller(payload: unknown): string | null {
  if (!Array.isArray(payload)) return null;
  let latest = -Infinity;
  let installer = null;
  for (const release of payload) {
    if (
      release?.draft !== false ||
      typeof release.tag_name !== 'string' ||
      typeof release.published_at !== 'string' ||
      !Array.isArray(release.assets)
    )
      continue;

    const date = Date.parse(release.published_at);
    if (!Number.isFinite(date) || date <= latest) continue;
    const match = /^v(\d+\.\d+\.\d+(?:-(?:alpha|beta|rc)\.\d+)?)$/.exec(release.tag_name);
    if (!match) continue;

    // Build the expected URL ourselves. Never navigate to an arbitrary asset URL.
    const filename = `clipp-rs-${match[1]}-windows-x64-setup.exe`;
    const url = `${releases}/download/${release.tag_name}/${filename}`;
    for (const asset of release.assets) {
      if (
        asset?.state === 'uploaded' &&
        asset.name === filename &&
        asset.browser_download_url === url
      ) {
        latest = date;
        installer = url;
        break;
      }
    }
  }
  return installer;
}

export async function resolveDownload(request = fetch): Promise<string> {
  try {
    const signal = AbortSignal.timeout(6000);
    for (let page = 1; !signal.aborted; page++) {
      // Keep requests on the repository API even when the Link header points elsewhere.
      const response = await request(page === 1 ? api : `${api}&page=${page}`, {
        headers: { Accept: 'application/vnd.github+json' },
        credentials: 'omit',
        signal,
      });
      if (!response.ok) break;
      const entries: unknown = await response.json();
      if (!Array.isArray(entries) || !entries.length) break;
      const installer = selectInstaller(entries);
      if (installer) return installer;
      if (!/\brel="next"/i.test(response.headers.get('link') ?? '')) break;
    }
  } catch {
    // The static releases link remains usable when GitHub is offline or rate limited.
  }
  return releases;
}
